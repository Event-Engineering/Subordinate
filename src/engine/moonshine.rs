//! Moonshine Streaming (frontend/encoder/adapter/cross_kv/decoder_kv), ONNX or ORT format.
//! Encoder side is incremental; the decoder re-runs over accumulated memory for partials.

use super::{argmax, clean_text, f32_out, i64_out, load_session, tensor_f32, tensor_i64, SpeechEngine};
use anyhow::{anyhow, Result};
use ort::session::Session;
use ort::value::DynValue;
use serde_json::Value;
use std::path::Path;

const FRONTEND_CHUNK: usize = 1280;
const PARTIAL_MIN: usize = 4800; // re-decode at most every 300 ms of new audio
const DECODE_BUDGET: f32 = 0.35; // max share of real time spent on partial decodes
const SR: f32 = 16000.0;

struct Cfg {
    encoder_dim: usize,
    decoder_dim: usize,
    depth: usize,
    nheads: usize,
    head_dim: usize,
    vocab_size: usize,
    bos: i64,
    eos: i64,
    total_lookahead: usize,
    d_model_frontend: usize,
    c1: usize,
    max_seq_len: usize,
}

pub struct Moonshine {
    frontend: Session,
    encoder: Session,
    adapter: Session,
    cross_kv: Session,
    decoder: Session,
    tokens_to_bytes: Vec<Vec<u8>>,
    cfg: Cfg,
    // frontend state
    in_buf: Vec<f32>,
    sample_buffer: Vec<f32>,
    sample_len: i64,
    conv1: Vec<f32>,
    conv2: Vec<f32>,
    frame_count: i64,
    features: Vec<f32>,
    feature_count: usize,
    enc_emitted: usize,
    pos_offset: i64,
    memory: Vec<f32>,
    memory_len: usize,
    audio_samples: usize,
    since_decode: usize,
    partial_every: usize,
    last_text: String,
}

fn load_one(dir: &Path, name: &str, threads: usize) -> Result<Session> {
    for cand in [format!("{name}.ort"), format!("{name}.onnx"), format!("{name}.int8.ort"), format!("{name}.int8.onnx")] {
        let p = dir.join(&cand);
        if p.exists() {
            return load_session(&p, threads);
        }
    }
    Err(anyhow!("moonshine component {name} not found in {}", dir.display()))
}

fn load_tokenizer(path: &Path) -> Result<Vec<Vec<u8>>> {
    let data = std::fs::read(path).map_err(|e| anyhow!("{}: {e}", path.display()))?;
    let mut out = Vec::new();
    let mut i = 0;
    while i < data.len() {
        let b0 = data[i] as usize;
        i += 1;
        if b0 == 0 {
            out.push(Vec::new());
            continue;
        }
        let n = if b0 < 128 {
            b0
        } else {
            if i >= data.len() {
                break;
            }
            let b1 = data[i] as usize;
            i += 1;
            b1 * 128 + b0 - 128
        };
        if i + n > data.len() {
            break;
        }
        out.push(data[i..i + n].to_vec());
        i += n;
    }
    if out.is_empty() {
        return Err(anyhow!("empty tokenizer.bin"));
    }
    Ok(out)
}

impl Moonshine {
    pub fn load(dir: &Path, threads: usize) -> Result<Self> {
        let j: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("streaming_config.json")).map_err(|e| anyhow!("streaming_config.json: {e}"))?)?;
        let u = |k: &str| j.get(k).and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let i = |k: &str| j.get(k).and_then(|v| v.as_i64()).unwrap_or(0);
        let cfg = Cfg {
            encoder_dim: u("encoder_dim"),
            decoder_dim: u("decoder_dim"),
            depth: u("depth"),
            nheads: u("nheads"),
            head_dim: u("head_dim"),
            vocab_size: u("vocab_size"),
            bos: i("bos_id"),
            eos: i("eos_id"),
            total_lookahead: u("total_lookahead"),
            d_model_frontend: u("d_model_frontend"),
            c1: u("c1"),
            max_seq_len: if u("max_seq_len") > 0 { u("max_seq_len") } else { 448 },
        };
        if cfg.depth == 0 || cfg.decoder_dim == 0 || cfg.vocab_size == 0 || cfg.encoder_dim == 0 {
            return Err(anyhow!("invalid streaming_config.json"));
        }
        let mut me = Self {
            frontend: load_one(dir, "frontend", threads)?,
            encoder: load_one(dir, "encoder", threads)?,
            adapter: load_one(dir, "adapter", threads)?,
            cross_kv: load_one(dir, "cross_kv", threads)?,
            decoder: load_one(dir, "decoder_kv", threads)?,
            tokens_to_bytes: load_tokenizer(&dir.join("tokenizer.bin"))?,
            cfg,
            in_buf: Vec::new(),
            sample_buffer: Vec::new(),
            sample_len: 0,
            conv1: Vec::new(),
            conv2: Vec::new(),
            frame_count: 0,
            features: Vec::new(),
            feature_count: 0,
            enc_emitted: 0,
            pos_offset: 0,
            memory: Vec::new(),
            memory_len: 0,
            audio_samples: 0,
            since_decode: 0,
            partial_every: PARTIAL_MIN,
            last_text: String::new(),
        };
        me.reset_state();
        Ok(me)
    }

    fn reset_state(&mut self) {
        self.in_buf.clear();
        self.sample_buffer = vec![0.0; 79];
        self.sample_len = 0;
        self.conv1 = vec![0.0; self.cfg.d_model_frontend * 4];
        self.conv2 = vec![0.0; self.cfg.c1 * 4];
        self.frame_count = 0;
        self.features.clear();
        self.feature_count = 0;
        self.enc_emitted = 0;
        self.pos_offset = 0;
        self.memory.clear();
        self.memory_len = 0;
        self.audio_samples = 0;
        self.since_decode = 0;
        self.partial_every = PARTIAL_MIN;
        self.last_text.clear();
    }

    fn frontend_chunk(&mut self, chunk: &[f32]) -> Result<()> {
        let c = &self.cfg;
        let out = self.frontend.run(ort::inputs![
            "audio_chunk" => tensor_f32(&[1, chunk.len()], chunk.to_vec())?,
            "sample_buffer" => tensor_f32(&[1, 79], self.sample_buffer.clone())?,
            "sample_len" => tensor_i64(&[1], vec![self.sample_len])?,
            "conv1_buffer" => tensor_f32(&[1, c.d_model_frontend, 4], self.conv1.clone())?,
            "conv2_buffer" => tensor_f32(&[1, c.c1, 4], self.conv2.clone())?,
            "frame_count" => tensor_i64(&[1], vec![self.frame_count])?,
        ])?;
        let (fs, fd) = f32_out(&out, "features")?;
        let n = fs.get(1).copied().unwrap_or(0).max(0) as usize;
        if n > 0 {
            self.features.extend_from_slice(&fd[..n * self.cfg.encoder_dim]);
            self.feature_count += n;
        }
        let sb = f32_out(&out, "sample_buffer_out")?.1;
        self.sample_buffer.copy_from_slice(&sb[..79]);
        self.sample_len = i64_out(&out, "sample_len_out")?[0];
        let fit = |v: Vec<f32>, n: usize| {
            let mut o = vec![0.0; n];
            let k = v.len().min(n);
            o[..k].copy_from_slice(&v[..k]);
            o
        };
        let n1 = self.cfg.d_model_frontend * 4;
        let n2 = self.cfg.c1 * 4;
        self.conv1 = fit(f32_out(&out, "conv1_buffer_out")?.1, n1);
        self.conv2 = fit(f32_out(&out, "conv2_buffer_out")?.1, n2);
        self.frame_count = i64_out(&out, "frame_count_out")?[0];
        Ok(())
    }

    fn encode(&mut self, is_final: bool) -> Result<()> {
        let total = self.feature_count;
        let stable = if is_final { total } else { total.saturating_sub(self.cfg.total_lookahead) };
        if stable <= self.enc_emitted {
            return Ok(());
        }
        let new_frames = stable - self.enc_emitted;
        let left = 16 * self.cfg.depth;
        let win_start = self.enc_emitted.saturating_sub(left);
        let win = total - win_start;
        let d = self.cfg.encoder_dim;
        let feats = self.features[win_start * d..(win_start + win) * d].to_vec();
        let out = self.encoder.run(ort::inputs!["features" => tensor_f32(&[1, win, d], feats)?])?;
        let (es, ed) = f32_out(&out, "encoded")?;
        drop(out);
        let total_enc = es.get(1).copied().unwrap_or(0) as usize;
        let s0 = self.enc_emitted - win_start;
        if s0 + new_frames > total_enc {
            return Err(anyhow!("moonshine encoder window misaligned"));
        }
        let slice = ed[s0 * d..(s0 + new_frames) * d].to_vec();
        let out = self.adapter.run(ort::inputs![
            "encoded" => tensor_f32(&[1, new_frames, d], slice)?,
            "pos_offset" => tensor_i64(&[1], vec![self.pos_offset])?,
        ])?;
        let (_, mem) = f32_out(&out, "memory")?;
        self.memory.extend_from_slice(&mem[..new_frames * self.cfg.decoder_dim]);
        self.memory_len += new_frames;
        self.enc_emitted = stable;
        self.pos_offset += new_frames as i64;
        // feature/memory growth is bounded by max_utterance_secs (reset on finalize)
        Ok(())
    }

    fn decode(&mut self) -> Result<String> {
        if self.memory_len == 0 {
            return Ok(String::new());
        }
        let c = &self.cfg;
        let out = self.cross_kv.run(ort::inputs![
            "memory" => tensor_f32(&[1, self.memory_len, c.decoder_dim], self.memory.clone())?
        ])?;
        let (ks, kc) = f32_out(&out, "k_cross")?;
        let (_, vc) = f32_out(&out, "v_cross")?;
        drop(out);
        let cross_len = ks.get(3).copied().unwrap_or(0) as usize;
        let cross_shape = [c.depth, 1, c.nheads, cross_len, c.head_dim];
        let max_tokens = (((self.audio_samples as f32 / SR) * 6.5).ceil() as usize + 4).min(c.max_seq_len);
        let (vocab, eos) = (c.vocab_size, c.eos);
        let kt = tensor_f32(&cross_shape, kc)?;
        let vt = tensor_f32(&cross_shape, vc)?;
        let empty = [c.depth, 1, c.nheads, 0, c.head_dim];
        // self-attention KV flows output -> input without copies
        let mut k_self: DynValue = tensor_f32(&empty, Vec::new())?.into_dyn();
        let mut v_self: DynValue = tensor_f32(&empty, Vec::new())?.into_dyn();
        let mut tok = c.bos;
        let mut tokens: Vec<i64> = Vec::new();
        for _ in 0..max_tokens {
            let mut out = self.decoder.run(ort::inputs![
                "token" => tensor_i64(&[1, 1], vec![tok])?,
                "k_self" => &k_self,
                "v_self" => &v_self,
                "out_k_cross" => &kt,
                "out_v_cross" => &vt,
            ])?;
            let next = {
                let (_, logits) = out.get("logits").ok_or_else(|| anyhow!("missing logits"))?.try_extract_tensor::<f32>()?;
                argmax(&logits[..vocab.min(logits.len())]) as i64
            };
            k_self = out.remove("out_k_self").ok_or_else(|| anyhow!("missing out_k_self"))?;
            v_self = out.remove("out_v_self").ok_or_else(|| anyhow!("missing out_v_self"))?;
            drop(out);
            let eos_hit = next == eos;
            if eos_hit {
                break;
            }
            tokens.push(next);
            tok = next;
            // guard against degenerate repetition
            let n = tokens.len();
            if n >= 8 && tokens[n - 8..].iter().all(|&t| t == next) {
                tokens.truncate(n - 7);
                break;
            }
        }
        Ok(self.detok(&tokens))
    }

    fn detok(&self, tokens: &[i64]) -> String {
        let mut bytes = Vec::new();
        for &t in tokens {
            if let Some(b) = self.tokens_to_bytes.get(t as usize) {
                if b.is_empty() || (b.len() > 2 && b[0] == b'<' && b[b.len() - 1] == b'>') {
                    continue;
                }
                bytes.extend_from_slice(b);
            }
        }
        clean_text(&String::from_utf8_lossy(&bytes).replace('\u{2581}', " "))
    }
}

impl SpeechEngine for Moonshine {
    fn name(&self) -> &'static str {
        "moonshine"
    }

    fn accept(&mut self, samples: &[f32]) -> Result<Option<String>> {
        self.in_buf.extend_from_slice(samples);
        self.audio_samples += samples.len();
        self.since_decode += samples.len();
        while self.in_buf.len() >= FRONTEND_CHUNK {
            let chunk: Vec<f32> = self.in_buf.drain(..FRONTEND_CHUNK).collect();
            self.frontend_chunk(&chunk)?;
        }
        if self.since_decode < self.partial_every {
            return Ok(None);
        }
        self.since_decode = 0;
        self.encode(false)?;
        let t = std::time::Instant::now();
        let text = self.decode()?;
        // back off partials so decoding stays within budget as utterances grow
        let cost = t.elapsed().as_secs_f32();
        self.partial_every = ((cost / DECODE_BUDGET * SR) as usize).max(PARTIAL_MIN);
        if text != self.last_text {
            self.last_text = text.clone();
            Ok(Some(text))
        } else {
            Ok(None)
        }
    }

    fn finalize(&mut self) -> Result<String> {
        if !self.in_buf.is_empty() {
            let rest = std::mem::take(&mut self.in_buf);
            self.frontend_chunk(&rest)?;
        }
        self.encode(true)?;
        let t = self.decode()?;
        self.reset_state();
        Ok(t)
    }

    fn reset(&mut self) {
        self.reset_state();
    }

    fn max_utterance_secs(&self) -> f32 {
        10.0
    }
}
