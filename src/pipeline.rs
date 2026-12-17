//! VAD-gated recognition pipeline and the supervised engine thread.

use crate::audio::AudioChunk;
use crate::config::{resolve, EngineConfig, EngineKind};
use crate::engine::{self, parakeet::Parakeet, SpeechEngine};
use crate::resample::Resampler;
use crate::vad::{SileroVad, FRAME};
use anyhow::Result;
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use parking_lot::Mutex;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const SR: f32 = 16000.0;
const MAX_QUEUE_LAG: Duration = Duration::from_millis(2500);

#[derive(Debug, Clone)]
pub enum CaptionEvent {
    Partial { utt: u64, text: String },
    Final { utt: u64, text: String },
    /// Engine failure or stop: blank the output.
    Clear,
}

#[derive(Default, Clone)]
pub struct Stats {
    pub engine_status: String,
    pub engine_name: String,
    pub rtf: f32,
    pub vad_speech: bool,
    pub vad_prob: f32,
    pub latencies_ms: VecDeque<f32>,
    pub finalize_ms: VecDeque<f32>,
    pub last_latency_ms: f32,
    pub restarts: u64,
    pub overruns: u64,
    pub utterances: u64,
    pub queue_lag_ms: f32,
}

impl Stats {
    pub fn latency_summary(&self) -> (f32, f32, f32) {
        summary(&self.latencies_ms)
    }
}

/// (mean, p95, max)
pub fn summary(v: &VecDeque<f32>) -> (f32, f32, f32) {
    if v.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let mut s: Vec<f32> = v.iter().copied().collect();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mean = s.iter().sum::<f32>() / s.len() as f32;
    let p95 = s[((s.len() as f32 * 0.95).ceil() as usize).saturating_sub(1).min(s.len() - 1)];
    (mean, p95, *s.last().unwrap())
}

fn push_bounded(q: &mut VecDeque<f32>, v: f32, n: usize) {
    if q.len() >= n {
        q.pop_front();
    }
    q.push_back(v);
}

#[derive(Clone, Copy)]
pub struct VadParams {
    pub threshold: f32,
    pub hangover: usize,
    pub preroll: usize,
    pub min_speech: usize,
}

impl VadParams {
    pub fn from(cfg: &EngineConfig) -> Self {
        let ms = |m: u32| (m as f32 * SR / 1000.0) as usize;
        Self { threshold: cfg.vad_threshold, hangover: ms(cfg.vad_hangover_ms), preroll: ms(cfg.vad_preroll_ms), min_speech: ms(cfg.vad_min_speech_ms) }
    }
}

/// Feeds 16 kHz audio through VAD and the engine, emitting caption events.
pub struct Pipeline {
    pub engine: Box<dyn SpeechEngine>,
    /// Optional offline second pass over each finished utterance.
    refiner: Option<Parakeet>,
    utt_audio: Vec<f32>,
    vad: SileroVad,
    p: VadParams,
    frame_buf: Vec<f32>,
    preroll: VecDeque<f32>,
    pending: Vec<f32>,
    active: bool,
    speech_run: usize,
    silence_run: usize,
    utt_samples: usize,
    utt: u64,
    last_partial: String,
    proc_time: f64,
    proc_audio: f64,
}

impl Pipeline {
    pub fn new(engine: Box<dyn SpeechEngine>, refiner: Option<Parakeet>, vad: SileroVad, p: VadParams) -> Self {
        Self {
            engine,
            refiner,
            utt_audio: Vec::new(),
            vad,
            p,
            frame_buf: Vec::with_capacity(FRAME * 4),
            preroll: VecDeque::new(),
            pending: Vec::new(),
            active: false,
            speech_run: 0,
            silence_run: 0,
            utt_samples: 0,
            utt: 0,
            last_partial: String::new(),
            proc_time: 0.0,
            proc_audio: 0.0,
        }
    }

    pub fn set_params(&mut self, p: VadParams) {
        self.p = p;
    }

    pub fn reset(&mut self) {
        self.engine.reset();
        self.vad.reset();
        self.frame_buf.clear();
        self.preroll.clear();
        self.pending.clear();
        self.active = false;
        self.speech_run = 0;
        self.silence_run = 0;
        self.utt_samples = 0;
        self.utt_audio.clear();
        self.last_partial.clear();
    }

    pub fn has_refiner(&self) -> bool {
        self.refiner.is_some()
    }

    pub fn set_refiner(&mut self, r: Option<Parakeet>) {
        self.refiner = r;
    }

    fn max_utt_secs(&self) -> f32 {
        let m = self.engine.max_utterance_secs();
        if self.refiner.is_some() { m.min(REFINE_MAX_SECS) } else { m }
    }

    fn feed(&mut self, s: &[f32], out: &mut Vec<CaptionEvent>) -> Result<()> {
        let t = Instant::now();
        if self.refiner.is_some() {
            self.utt_audio.extend_from_slice(s);
        }
        if let Some(text) = self.engine.accept(s)? {
            if !text.is_empty() && text != self.last_partial {
                self.last_partial = text.clone();
                out.push(CaptionEvent::Partial { utt: self.utt, text });
            }
        }
        self.proc_time += t.elapsed().as_secs_f64();
        self.proc_audio += s.len() as f64 / SR as f64;
        Ok(())
    }

    /// Returns (event, finalize compute ms).
    fn finish(&mut self, out: &mut Vec<CaptionEvent>) -> Result<f32> {
        let t = Instant::now();
        let mut text = self.engine.finalize()?;
        let audio = std::mem::take(&mut self.utt_audio);
        if let Some(r) = self.refiner.as_mut() {
            if !text.is_empty() {
                match r.transcribe(&audio) {
                    Ok(better) if !better.is_empty() => text = better,
                    Ok(_) => {}
                    Err(e) => tracing::warn!("second pass failed, keeping first-pass text: {e:#}"),
                }
            }
        }
        let ms = t.elapsed().as_secs_f32() * 1000.0;
        self.proc_time += t.elapsed().as_secs_f64();
        if !text.is_empty() || !self.last_partial.is_empty() {
            out.push(CaptionEvent::Final { utt: self.utt, text });
        }
        self.utt += 1;
        self.last_partial.clear();
        self.utt_samples = 0;
        Ok(ms)
    }

    /// Process 16 kHz audio. `lag` is how stale this audio already is.
    pub fn process(&mut self, samples: &[f32], lag: Duration, stats: &Mutex<Stats>, out: &mut Vec<CaptionEvent>) -> Result<()> {
        self.frame_buf.extend_from_slice(samples);
        let mut off = 0;
        while self.frame_buf.len() - off >= FRAME {
            let frame: Vec<f32> = self.frame_buf[off..off + FRAME].to_vec();
            off += FRAME;
            let prob = self.vad.prob(&frame)?;
            let speech = if self.active { prob > (self.p.threshold - 0.15).max(0.05) } else { prob > self.p.threshold };
            {
                let mut st = stats.lock();
                st.vad_prob = prob;
                st.vad_speech = self.active;
            }
            if !self.active {
                self.preroll.extend(frame.iter().copied());
                let cap = self.p.preroll + self.p.min_speech + FRAME;
                while self.preroll.len() > cap {
                    self.preroll.pop_front();
                }
                self.speech_run = if speech { self.speech_run + FRAME } else { 0 };
                if self.speech_run >= self.p.min_speech.max(FRAME) {
                    self.active = true;
                    self.silence_run = 0;
                    self.pending = self.preroll.drain(..).collect();
                    self.utt_samples = self.pending.len();
                    let p = std::mem::take(&mut self.pending);
                    self.feed(&p, out)?;
                }
                continue;
            }
            self.utt_samples += FRAME;
            self.feed(&frame, out)?;
            if speech {
                self.silence_run = 0;
            } else {
                self.silence_run += FRAME;
            }
            if self.silence_run >= self.p.hangover {
                let after_voice = self.silence_run as f32 / SR * 1000.0;
                let fin = self.finish(out)?;
                self.active = false;
                self.speech_run = 0;
                let lat = after_voice + fin + lag.as_secs_f32() * 1000.0;
                let mut st = stats.lock();
                st.last_latency_ms = lat;
                push_bounded(&mut st.latencies_ms, lat, 200);
                push_bounded(&mut st.finalize_ms, fin, 200);
                st.utterances += 1;
            } else if self.utt_samples as f32 / SR > self.max_utt_secs() && !speech {
                // cut long utterances at a quiet frame
                let fin = self.finish(out)?;
                push_bounded(&mut stats.lock().finalize_ms, fin, 200);
            } else if self.utt_samples as f32 / SR > self.max_utt_secs() + 5.0 {
                let fin = self.finish(out)?;
                push_bounded(&mut stats.lock().finalize_ms, fin, 200);
            }
        }
        self.frame_buf.drain(..off);
        if self.proc_audio > 5.0 {
            let rtf = (self.proc_time / self.proc_audio) as f32;
            let mut st = stats.lock();
            st.rtf = if st.rtf == 0.0 { rtf } else { st.rtf * 0.7 + rtf * 0.3 };
            self.proc_time = 0.0;
            self.proc_audio = 0.0;
        }
        Ok(())
    }

    /// Flush an open utterance (end of file / stop).
    pub fn flush(&mut self, stats: &Mutex<Stats>, out: &mut Vec<CaptionEvent>) -> Result<()> {
        if self.active {
            let fin = self.finish(out)?;
            push_bounded(&mut stats.lock().finalize_ms, fin, 200);
            self.active = false;
        }
        Ok(())
    }
}

pub enum Cmd {
    SetRunning(bool),
    SwitchEngine(EngineKind),
    UpdateConfig(EngineConfig),
    /// Model files were downloaded: load whatever was missing (engine now, second pass if absent).
    ModelsChanged,
}

/// Longest utterance re-transcribed by the second pass (longer ones are cut first).
const REFINE_MAX_SECS: f32 = 20.0;

pub fn load_refiner(cfg: &EngineConfig) -> Option<Parakeet> {
    if !cfg.second_pass {
        return None;
    }
    let t = Instant::now();
    match Parakeet::load(&resolve(&cfg.parakeet_dir), engine::ort_threads(cfg.threads)) {
        Ok(p) => {
            tracing::info!("second pass (Parakeet) ready in {:.1}s", t.elapsed().as_secs_f32());
            Some(p)
        }
        Err(e) => {
            tracing::warn!("second pass unavailable, using first-pass text: {e:#}");
            None
        }
    }
}

fn engine_label(p: &Pipeline) -> String {
    if p.has_refiner() { format!("{} + parakeet", p.engine.name()) } else { p.engine.name().to_string() }
}

/// Engine thread: resample, gain, VAD, recognise; rebuilds the engine on any failure.
pub fn spawn_engine_thread(
    mut cfg: EngineConfig,
    gain_db: Arc<Mutex<f32>>,
    audio_rx: Receiver<AudioChunk>,
    cmd_rx: Receiver<Cmd>,
    ev_tx: Sender<CaptionEvent>,
    stats: Arc<Mutex<Stats>>,
    stop: Arc<AtomicBool>,
    on_event: Arc<dyn Fn() + Send + Sync>,
) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("engine".into())
        .spawn(move || {
            let mut running = true;
            let mut pipeline: Option<Pipeline> = None;
            let mut next_attempt = Instant::now();
            let mut backoff = Duration::from_secs(1);
            let mut resampler: Option<(u32, Resampler)> = None;
            let mut buf16 = Vec::with_capacity(4096);
            let mut events = Vec::new();
            let send = |evs: &mut Vec<CaptionEvent>| {
                let any = !evs.is_empty();
                for e in evs.drain(..) {
                    let _ = ev_tx.send(e);
                }
                if any {
                    on_event();
                }
            };
            while !stop.load(Ordering::Relaxed) {
                for cmd in cmd_rx.try_iter() {
                    match cmd {
                        Cmd::SetRunning(r) => {
                            running = r;
                            if let Some(p) = pipeline.as_mut() {
                                p.reset();
                            }
                            events.push(CaptionEvent::Clear);
                            stats.lock().engine_status = if r { "running".into() } else { "stopped".into() };
                        }
                        Cmd::SwitchEngine(k) => {
                            if cfg.kind != k || pipeline.is_none() {
                                cfg.kind = k;
                                pipeline = None;
                                next_attempt = Instant::now();
                                events.push(CaptionEvent::Clear);
                            }
                        }
                        Cmd::ModelsChanged => match pipeline.as_mut() {
                            None => {
                                next_attempt = Instant::now();
                                backoff = Duration::from_secs(1);
                            }
                            Some(p) if cfg.second_pass && !p.has_refiner() => {
                                stats.lock().engine_status = "loading second pass".into();
                                p.set_refiner(load_refiner(&cfg));
                                let mut st = stats.lock();
                                st.engine_name = engine_label(p);
                                st.engine_status = if running { "running".into() } else { "stopped".into() };
                                drop(st);
                                while audio_rx.try_recv().is_ok() {}
                            }
                            Some(_) => {}
                        },
                        Cmd::UpdateConfig(c) => {
                            let kind_changed = c.kind != cfg.kind || c.threads != cfg.threads || c.nemotron_dir != cfg.nemotron_dir || c.moonshine_dir != cfg.moonshine_dir || c.vad_model != cfg.vad_model;
                            let refine_changed = c.second_pass != cfg.second_pass || c.parakeet_dir != cfg.parakeet_dir;
                            cfg = c;
                            if refine_changed && !kind_changed {
                                if let Some(p) = pipeline.as_mut() {
                                    stats.lock().engine_status = "loading second pass".into();
                                    p.set_refiner(None);
                                    p.set_refiner(load_refiner(&cfg));
                                    let mut st = stats.lock();
                                    st.engine_name = engine_label(p);
                                    st.engine_status = if running { "running".into() } else { "stopped".into() };
                                    drop(st);
                                    while audio_rx.try_recv().is_ok() {}
                                }
                            }
                            if kind_changed {
                                pipeline = None;
                                next_attempt = Instant::now();
                                events.push(CaptionEvent::Clear);
                            } else if let Some(p) = pipeline.as_mut() {
                                p.set_params(VadParams::from(&cfg));
                            }
                        }
                    }
                }
                send(&mut events);

                if pipeline.is_none() && Instant::now() >= next_attempt {
                    stats.lock().engine_status = format!("loading {:?}", cfg.kind);
                    let t = Instant::now();
                    let built = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<Pipeline> {
                        let vad = SileroVad::load(&resolve(&cfg.vad_model))?;
                        let eng = engine::create(cfg.kind, &cfg)?;
                        Ok(Pipeline::new(eng, load_refiner(&cfg), vad, VadParams::from(&cfg)))
                    }));
                    match built {
                        Ok(Ok(p)) => {
                            tracing::info!("engine {} ready in {:.1}s (second pass {})", p.engine.name(), t.elapsed().as_secs_f32(), if p.has_refiner() { "on" } else { "off" });
                            let mut st = stats.lock();
                            st.engine_name = engine_label(&p);
                            st.engine_status = if running { "running".into() } else { "stopped".into() };
                            pipeline = Some(p);
                            backoff = Duration::from_secs(1);
                            // discard audio queued during load
                            while audio_rx.try_recv().is_ok() {}
                        }
                        Ok(Err(e)) => {
                            tracing::error!("engine load failed: {e:#}");
                            stats.lock().engine_status = format!("load failed: {e}");
                            next_attempt = Instant::now() + backoff;
                            backoff = (backoff * 2).min(Duration::from_secs(15));
                        }
                        Err(_) => {
                            tracing::error!("engine load panicked");
                            stats.lock().engine_status = "load panicked".into();
                            next_attempt = Instant::now() + backoff;
                            backoff = (backoff * 2).min(Duration::from_secs(15));
                        }
                    }
                }

                let chunk = match audio_rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(c) => c,
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => break,
                };
                let Some(p) = pipeline.as_mut() else { continue };
                if !running {
                    continue;
                }
                let lag = chunk.t.elapsed();
                stats.lock().queue_lag_ms = lag.as_secs_f32() * 1000.0;
                if lag > MAX_QUEUE_LAG {
                    // engine can't keep up: drop backlog rather than drift
                    let mut n = 0;
                    while audio_rx.try_recv().is_ok() {
                        n += 1;
                    }
                    tracing::warn!("engine behind real time by {:?}; dropped {n} chunks", lag);
                    stats.lock().overruns += 1;
                    p.reset();
                    events.push(CaptionEvent::Clear);
                    send(&mut events);
                    continue;
                }
                if resampler.as_ref().map(|r| r.0) != Some(chunk.rate) {
                    resampler = Some((chunk.rate, Resampler::new(chunk.rate, 16000)));
                }
                buf16.clear();
                resampler.as_mut().unwrap().1.process(&chunk.samples, &mut buf16);
                let g = 10f32.powf(*gain_db.lock() / 20.0);
                if (g - 1.0).abs() > 1e-4 {
                    for s in buf16.iter_mut() {
                        *s = (*s * g).clamp(-1.0, 1.0);
                    }
                }
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| p.process(&buf16, lag, &stats, &mut events)));
                let failed = match r {
                    Ok(Ok(())) => None,
                    Ok(Err(e)) => Some(format!("{e:#}")),
                    Err(_) => Some("panic".to_string()),
                };
                if let Some(msg) = failed {
                    tracing::error!("engine failure: {msg}; restarting");
                    events.clear();
                    events.push(CaptionEvent::Clear);
                    pipeline = None;
                    next_attempt = Instant::now() + Duration::from_millis(500);
                    let mut st = stats.lock();
                    st.restarts += 1;
                    st.engine_status = format!("restarting after error: {msg}");
                }
                send(&mut events);
            }
        })
        .expect("spawn engine thread")
}
