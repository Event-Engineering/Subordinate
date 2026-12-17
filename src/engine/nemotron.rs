//! NVIDIA Nemotron Speech Streaming 0.6B (cache-aware FastConformer + RNN-T), ONNX.
//! Expects encoder.onnx, decoder.onnx, joint.onnx (+ .data), vocab.txt, genai_config.json.

use super::mel::{MelParams, StreamingMel};
use super::{argmax, clean_text, f32_out, i64_out, load_session, tensor_f32, tensor_i64, SpeechEngine};
use anyhow::{anyhow, Result};
use ort::session::Session;
use ort::value::DynValue;
use serde_json::Value;
use std::path::Path;

struct Names {
    audio: String,
    length: String,
    c_ch: String,
    c_t: String,
    c_len: String,
    out: String,
    out_len: String,
    c_ch_n: String,
    c_t_n: String,
    c_len_n: String,
    targets: String,
    h_in: String,
    c_in: String,
    dec_out: String,
    h_out: String,
    c_out: String,
    j_enc: String,
    j_dec: String,
    j_out: String,
}

pub struct Nemotron {
    enc: Session,
    dec: Session,
    joint: Session,
    n: Names,
    vocab: Vec<String>,
    blank: usize,
    vocab_size: usize,
    max_symbols: usize,
    n_mels: usize,
    hidden: usize,
    dec_hidden: usize,
    dec_layers: usize,
    pre_cache: usize,
    chunk_new: usize,
    mel_last: bool, // audio_signal is [1, T, mels]
    silence: f32,
    cch_shape: Vec<usize>,
    ct_shape: Vec<usize>,
    // streaming state
    mel: StreamingMel,
    pending: Vec<f32>,
    prev: Vec<f32>,
    // ORT values are fed back as the next inputs without copying
    cch: DynValue,
    ct: DynValue,
    clen: DynValue,
    h: DynValue,
    c: DynValue,
    dec_out: Vec<f32>,
    tokens: Vec<usize>,
}

fn s(v: &Value, path: &[&str], def: &str) -> String {
    let mut cur = v;
    for p in path {
        match cur.get(*p) {
            Some(x) => cur = x,
            None => return def.to_string(),
        }
    }
    cur.as_str().unwrap_or(def).to_string()
}

fn num(v: &Value, key: &str, def: f64) -> f64 {
    v.get("model").and_then(|m| m.get(key)).and_then(|x| x.as_f64()).unwrap_or(def)
}

fn take(out: &mut ort::session::SessionOutputs, name: &str) -> Result<DynValue> {
    out.remove(name).ok_or_else(|| anyhow!("missing output {name}"))
}

fn input_shape(sess: &Session, name: &str) -> Result<Vec<usize>> {
    let o = sess.inputs().iter().find(|i| i.name() == name).ok_or_else(|| anyhow!("encoder has no input {name}"))?;
    match o.dtype() {
        ort::value::ValueType::Tensor { shape, .. } => Ok(shape.iter().map(|&d| if d < 0 { 1 } else { d as usize }).collect()),
        _ => Err(anyhow!("{name} is not a tensor")),
    }
}

impl Nemotron {
    pub fn load(dir: &Path, threads: usize) -> Result<Self> {
        let cfg: Value = std::fs::read_to_string(dir.join("genai_config.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or(Value::Null);
        let e = |k: &str, d: &str| s(&cfg, &["model", "encoder", "inputs", k], d);
        let eo = |k: &str, d: &str| s(&cfg, &["model", "encoder", "outputs", k], d);
        let n = Names {
            audio: e("audio_features", "audio_signal"),
            length: e("input_lengths", "length"),
            c_ch: e("cache_last_channel", "cache_last_channel"),
            c_t: e("cache_last_time", "cache_last_time"),
            c_len: e("cache_last_channel_len", "cache_last_channel_len"),
            out: eo("encoder_outputs", "outputs"),
            out_len: eo("output_lengths", "encoded_lengths"),
            c_ch_n: eo("cache_last_channel_next", "cache_last_channel_next"),
            c_t_n: eo("cache_last_time_next", "cache_last_time_next"),
            c_len_n: eo("cache_last_channel_len_next", "cache_last_channel_len_next"),
            targets: s(&cfg, &["model", "decoder", "inputs", "targets"], "targets"),
            h_in: s(&cfg, &["model", "decoder", "inputs", "lstm_hidden_state"], "h_in"),
            c_in: s(&cfg, &["model", "decoder", "inputs", "lstm_cell_state"], "c_in"),
            dec_out: s(&cfg, &["model", "decoder", "outputs", "outputs"], "decoder_output"),
            h_out: s(&cfg, &["model", "decoder", "outputs", "lstm_hidden_state"], "h_out"),
            c_out: s(&cfg, &["model", "decoder", "outputs", "lstm_cell_state"], "c_out"),
            j_enc: s(&cfg, &["model", "joiner", "inputs", "encoder_outputs"], "encoder_output"),
            j_dec: s(&cfg, &["model", "joiner", "inputs", "decoder_outputs"], "decoder_output"),
            j_out: s(&cfg, &["model", "joiner", "outputs", "logits"], "joint_output"),
        };
        let vocab: Vec<String> = std::fs::read_to_string(dir.join("vocab.txt"))
            .map_err(|e| anyhow!("vocab.txt: {e}"))?
            .lines()
            .map(|l| l.to_string())
            .collect();
        let vocab_size = num(&cfg, "vocab_size", vocab.len() as f64) as usize;
        let blank = num(&cfg, "blank_id", (vocab_size - 1) as f64) as usize;
        let n_mels = num(&cfg, "num_mels", 128.0) as usize;
        let hop = num(&cfg, "hop_length", 160.0) as usize;
        let log_eps = num(&cfg, "log_eps", 5.960_464_5e-8) as f32;
        let chunk_new = num(&cfg, "chunk_samples", 8960.0) as usize / hop;
        let pre_cache = num(&cfg, "pre_encode_cache_size", 9.0) as usize;
        let hidden = cfg
            .pointer("/model/encoder/hidden_size")
            .and_then(|x| x.as_u64())
            .unwrap_or(1024) as usize;
        let dec_hidden = cfg.pointer("/model/decoder/hidden_size").and_then(|x| x.as_u64()).unwrap_or(640) as usize;
        let dec_layers = cfg.pointer("/model/decoder/num_hidden_layers").and_then(|x| x.as_u64()).unwrap_or(2) as usize;

        let enc = load_session(&dir.join("encoder.onnx"), threads)?;
        let dec = load_session(&dir.join("decoder.onnx"), 1)?;
        let joint = load_session(&dir.join("joint.onnx"), 1)?;

        let audio_shape = input_shape(&enc, &n.audio)?;
        let mel_last = audio_shape.last().copied() == Some(n_mels);
        let cch_shape = input_shape(&enc, &n.c_ch)?;
        let ct_shape = input_shape(&enc, &n.c_t)?;
        tracing::info!("nemotron: audio {:?} cache_ch {:?} cache_t {:?} chunk {}+{} blank {}", audio_shape, cch_shape, ct_shape, pre_cache, chunk_new, blank);

        let mel = StreamingMel::new(MelParams {
            sample_rate: num(&cfg, "sample_rate", 16000.0) as f32,
            n_fft: num(&cfg, "fft_size", 512.0) as usize,
            win: num(&cfg, "win_length", 400.0) as usize,
            hop,
            n_mels,
            preemph: num(&cfg, "preemph", 0.97) as f32,
            log_eps,
            dither: 1e-5,
        });

        let zero = || -> Result<DynValue> { Ok(tensor_f32(&[1], vec![0.0])?.into_dyn()) };
        let mut me = Self {
            enc,
            dec,
            joint,
            n,
            vocab,
            blank,
            vocab_size,
            max_symbols: num(&cfg, "max_symbols_per_step", 10.0) as usize,
            n_mels,
            hidden,
            dec_hidden,
            dec_layers,
            pre_cache,
            chunk_new,
            mel_last,
            silence: log_eps.ln(),
            cch_shape,
            ct_shape,
            mel,
            pending: Vec::new(),
            prev: Vec::new(),
            cch: zero()?,
            ct: zero()?,
            clen: zero()?,
            h: zero()?,
            c: zero()?,
            dec_out: Vec::new(),
            tokens: Vec::new(),
        };
        me.reset_state()?;
        Ok(me)
    }

    fn reset_state(&mut self) -> Result<()> {
        self.mel.reset();
        self.pending.clear();
        self.prev = vec![self.silence; self.pre_cache * self.n_mels];
        self.cch = tensor_f32(&self.cch_shape, vec![0.0; self.cch_shape.iter().product()])?.into_dyn();
        self.ct = tensor_f32(&self.ct_shape, vec![0.0; self.ct_shape.iter().product()])?.into_dyn();
        self.clen = tensor_i64(&[1], vec![0])?.into_dyn();
        let hs = [self.dec_layers, 1, self.dec_hidden];
        self.h = tensor_f32(&hs, vec![0.0; self.dec_layers * self.dec_hidden])?.into_dyn();
        self.c = tensor_f32(&hs, vec![0.0; self.dec_layers * self.dec_hidden])?.into_dyn();
        self.tokens.clear();
        self.run_decoder(self.blank)?;
        Ok(())
    }

    fn run_decoder(&mut self, token: usize) -> Result<()> {
        let mut out = self.dec.run(ort::inputs![
            self.n.targets.as_str() => tensor_i64(&[1, 1], vec![token as i64])?,
            self.n.h_in.as_str() => &self.h,
            self.n.c_in.as_str() => &self.c,
        ])?;
        self.dec_out = f32_out(&out, &self.n.dec_out)?.1;
        self.h = take(&mut out, &self.n.h_out)?;
        self.c = take(&mut out, &self.n.c_out)?;
        Ok(())
    }

    fn joint_logits(&mut self, frame: &[f32]) -> Result<usize> {
        let out = self.joint.run(ort::inputs![
            self.n.j_enc.as_str() => tensor_f32(&[1, 1, self.hidden], frame.to_vec())?,
            self.n.j_dec.as_str() => tensor_f32(&[1, 1, self.dec_hidden], self.dec_out.clone())?,
        ])?;
        let (_, logits) = f32_out(&out, &self.n.j_out)?;
        Ok(argmax(&logits[..self.vocab_size.min(logits.len())]))
    }

    /// Encode one chunk of `chunk_new` new mel frames (already padded).
    fn encode_chunk(&mut self, new_frames: &[f32]) -> Result<()> {
        let nm = self.n_mels;
        let t_in = self.pre_cache + self.chunk_new;
        let mut feats = Vec::with_capacity(t_in * nm);
        feats.extend_from_slice(&self.prev);
        feats.extend_from_slice(new_frames);
        // carry the last pre_cache frames forward
        self.prev.clear();
        self.prev.extend_from_slice(&feats[(t_in - self.pre_cache) * nm..]);
        let (audio, shape) = if self.mel_last {
            (feats, vec![1, t_in, nm])
        } else {
            let mut tr = vec![0f32; t_in * nm];
            for t in 0..t_in {
                for m in 0..nm {
                    tr[m * t_in + t] = feats[t * nm + m];
                }
            }
            (tr, vec![1, nm, t_in])
        };
        let mut out = self.enc.run(ort::inputs![
            self.n.audio.as_str() => tensor_f32(&shape, audio)?,
            self.n.length.as_str() => tensor_i64(&[1], vec![t_in as i64])?,
            self.n.c_ch.as_str() => &self.cch,
            self.n.c_t.as_str() => &self.ct,
            self.n.c_len.as_str() => &self.clen,
        ])?;
        let (oshape, enc) = f32_out(&out, &self.n.out)?;
        let valid = i64_out(&out, &self.n.out_len)?.first().copied().unwrap_or(0).max(0) as usize;
        self.cch = take(&mut out, &self.n.c_ch_n)?;
        self.ct = take(&mut out, &self.n.c_t_n)?;
        self.clen = take(&mut out, &self.n.c_len_n)?;
        drop(out);

        // [1, T, D] or [1, D, T]
        let d = self.hidden;
        let time_major = oshape.len() == 3 && oshape[2] as usize == d;
        let t_out = if time_major { oshape[1] as usize } else { oshape[2] as usize };
        let mut frame = vec![0f32; d];
        for t in 0..valid.min(t_out) {
            if time_major {
                frame.copy_from_slice(&enc[t * d..(t + 1) * d]);
            } else {
                for k in 0..d {
                    frame[k] = enc[k * t_out + t];
                }
            }
            for _ in 0..self.max_symbols {
                let k = self.joint_logits(&frame)?;
                if k == self.blank {
                    break;
                }
                self.tokens.push(k);
                self.run_decoder(k)?;
            }
        }
        Ok(())
    }

    fn text(&self) -> String {
        let mut s = String::new();
        for &t in &self.tokens {
            if let Some(p) = self.vocab.get(t) {
                if p.starts_with('<') && p.ends_with('>') {
                    continue;
                }
                s.push_str(&p.replace('\u{2581}', " "));
            }
        }
        clean_text(&s)
    }

    fn drain_chunks(&mut self) -> Result<bool> {
        let per = self.chunk_new * self.n_mels;
        let before = self.tokens.len();
        while self.pending.len() >= per {
            let chunk: Vec<f32> = self.pending.drain(..per).collect();
            self.encode_chunk(&chunk)?;
        }
        Ok(self.tokens.len() != before)
    }
}

impl SpeechEngine for Nemotron {
    fn name(&self) -> &'static str {
        "nemotron"
    }

    fn accept(&mut self, samples: &[f32]) -> Result<Option<String>> {
        self.mel.push(samples, &mut self.pending);
        Ok(if self.drain_chunks()? { Some(self.text()) } else { None })
    }

    fn finalize(&mut self) -> Result<String> {
        self.mel.finish(&mut self.pending);
        if !self.pending.is_empty() {
            let per = self.chunk_new * self.n_mels;
            let rem = self.pending.len() % per;
            if rem != 0 {
                self.pending.resize(self.pending.len() + per - rem, self.silence);
            }
        }
        self.drain_chunks()?;
        let t = self.text();
        // Keep encoder/decoder state: the model emits a sentence's closing punctuation only once
        // the next one starts, and it arrives at the head of the next utterance.
        self.tokens.clear();
        self.mel.reset();
        self.pending.clear();
        Ok(t)
    }

    fn reset(&mut self) {
        if let Err(e) = self.reset_state() {
            tracing::error!("nemotron reset: {e}");
        }
    }

    fn max_utterance_secs(&self) -> f32 {
        45.0
    }
}
