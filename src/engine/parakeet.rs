//! Parakeet TDT 0.6B v2 (offline): re-transcribes a finished utterance for better words and punctuation.

use super::{argmax, clean_text, f32_out, load_session, tensor_f32, tensor_i64};
use anyhow::{anyhow, Result};
use ort::session::Session;
use ort::value::DynValue;
use std::path::Path;

const MAX_SYMBOLS_PER_STEP: usize = 10;

pub struct Parakeet {
    pre: Session,
    enc: Session,
    dec: Session,
    vocab: Vec<String>,
    blank: usize,
    hidden: usize,
    dec_layers: usize,
    dec_hidden: usize,
}

impl Parakeet {
    pub fn load(dir: &Path, threads: usize) -> Result<Self> {
        let pre = load_session(&dir.join("nemo128.onnx"), 1)?;
        let enc = load_session(&pick(dir, "encoder-model")?, threads)?;
        let dec = load_session(&pick(dir, "decoder_joint-model")?, 1)?;
        let mut vocab: Vec<String> = Vec::new();
        for line in std::fs::read_to_string(dir.join("vocab.txt")).map_err(|e| anyhow!("vocab.txt: {e}"))?.lines() {
            if let Some((tok, id)) = line.rsplit_once(' ') {
                let id: usize = id.trim().parse().map_err(|_| anyhow!("bad vocab line: {line}"))?;
                if vocab.len() <= id {
                    vocab.resize(id + 1, String::new());
                }
                vocab[id] = tok.to_string();
            }
        }
        let blank = vocab.iter().position(|t| t == "<blk>").unwrap_or(vocab.len().saturating_sub(1));
        let cfg: serde_json::Value = std::fs::read_to_string(dir.join("config.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        let n = |k: &str, d: u64| cfg.get(k).and_then(|v| v.as_u64()).unwrap_or(d) as usize;
        Ok(Self { pre, enc, dec, vocab, blank, hidden: n("encoder_hidden_size", 1024), dec_layers: n("decoder_layers", 2), dec_hidden: n("decoder_hidden_size", 640) })
    }

    /// Transcribe 16 kHz mono audio.
    pub fn transcribe(&mut self, audio: &[f32]) -> Result<String> {
        if audio.len() < 1600 {
            return Ok(String::new());
        }
        let out = self.pre.run(ort::inputs![
            "waveforms" => tensor_f32(&[1, audio.len()], audio.to_vec())?,
            "waveforms_lens" => tensor_i64(&[1], vec![audio.len() as i64])?,
        ])?;
        let (fshape, feats) = f32_out(&out, "features")?;
        let flen = super::i64_out(&out, "features_lens")?.first().copied().unwrap_or(0);
        drop(out);
        let out = self.enc.run(ort::inputs![
            "audio_signal" => tensor_f32(&fshape.iter().map(|&d| d as usize).collect::<Vec<_>>(), feats)?,
            "length" => tensor_i64(&[1], vec![flen])?,
        ])?;
        let (eshape, enc) = f32_out(&out, "outputs")?;
        let valid = super::i64_out(&out, "encoded_lengths")?.first().copied().unwrap_or(0).max(0) as usize;
        drop(out);
        // [1, D, T]
        let d = self.hidden;
        let t_all = eshape.get(2).copied().unwrap_or(0) as usize;
        let t_n = valid.min(t_all);
        let mut frame = vec![0f32; d];

        let zeros = || tensor_f32(&[self.dec_layers, 1, self.dec_hidden], vec![0.0; self.dec_layers * self.dec_hidden]).map(|t| t.into_dyn());
        let (mut s1, mut s2): (DynValue, DynValue) = (zeros()?, zeros()?);
        let mut tokens: Vec<usize> = Vec::new();
        let (mut t, mut emitted) = (0usize, 0usize);
        while t < t_n {
            for k in 0..d {
                frame[k] = enc[k * t_all + t];
            }
            let last = tokens.last().copied().unwrap_or(self.blank) as i32;
            let mut out = self.dec.run(ort::inputs![
                "encoder_outputs" => tensor_f32(&[1, d, 1], frame.clone())?,
                "targets" => ort::value::Tensor::from_array((vec![1usize, 1], vec![last])).map_err(|e| anyhow!("{e}"))?,
                "target_length" => ort::value::Tensor::from_array((vec![1usize], vec![1i32])).map_err(|e| anyhow!("{e}"))?,
                "input_states_1" => &s1,
                "input_states_2" => &s2,
            ])?;
            let (_, logits) = f32_out(&out, "outputs")?;
            let nv = self.vocab.len();
            let tok = argmax(&logits[..nv]);
            let step = argmax(&logits[nv..]);
            if tok != self.blank {
                s1 = out.remove("output_states_1").ok_or_else(|| anyhow!("missing output_states_1"))?;
                s2 = out.remove("output_states_2").ok_or_else(|| anyhow!("missing output_states_2"))?;
                tokens.push(tok);
                emitted += 1;
            }
            if step > 0 {
                t += step;
                emitted = 0;
            } else if tok == self.blank || emitted >= MAX_SYMBOLS_PER_STEP {
                t += 1;
                emitted = 0;
            }
        }
        let mut s = String::new();
        for &k in &tokens {
            let p = &self.vocab[k];
            if p.starts_with('<') && p.ends_with('>') {
                continue;
            }
            s.push_str(&p.replace('\u{2581}', " "));
        }
        Ok(clean_text(&s))
    }
}

/// Prefer the int8 model, then fp32.
fn pick(dir: &Path, stem: &str) -> Result<std::path::PathBuf> {
    for name in [format!("{stem}.int8.onnx"), format!("{stem}.onnx")] {
        let p = dir.join(name);
        if p.exists() {
            return Ok(p);
        }
    }
    Err(anyhow!("model file missing: {}/{stem}.int8.onnx", dir.display()))
}
