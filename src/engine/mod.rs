//! Speech engines behind one trait, plus shared ONNX Runtime helpers.

pub mod mel;
pub mod moonshine;
pub mod nemotron;
pub mod parakeet;

use crate::config::{resolve, EngineConfig, EngineKind};
use anyhow::{anyhow, Context, Result};
use ort::session::builder::{AutoDevicePolicy, GraphOptimizationLevel};
use ort::session::{Session, SessionOutputs};
use std::path::Path;
use std::sync::OnceLock;

/// A streaming recogniser fed with 16 kHz mono f32 audio.
pub trait SpeechEngine: Send {
    fn name(&self) -> &'static str;
    /// Feed audio. Returns the current utterance hypothesis if it changed.
    fn accept(&mut self, samples: &[f32]) -> Result<Option<String>>;
    /// Flush, return the final text for the utterance, and reset.
    fn finalize(&mut self) -> Result<String>;
    /// Drop the utterance in progress.
    fn reset(&mut self);
    /// Force a segment cut after this much continuous speech.
    fn max_utterance_secs(&self) -> f32;
}

pub fn create(kind: EngineKind, cfg: &EngineConfig) -> Result<Box<dyn SpeechEngine>> {
    let threads = ort_threads(cfg.threads);
    Ok(match kind {
        EngineKind::Nemotron => Box::new(nemotron::Nemotron::load(&resolve(&cfg.nemotron_dir), threads)?),
        EngineKind::Moonshine => Box::new(moonshine::Moonshine::load(&resolve(&cfg.moonshine_dir), threads)?),
    })
}

pub fn ort_threads(configured: usize) -> usize {
    if configured > 0 {
        return configured;
    }
    let logical = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    (logical / 2).clamp(1, 4)
}

fn env() -> Result<&'static ort::environment::Environment> {
    static ENV: OnceLock<std::result::Result<ort::environment::Environment, String>> = OnceLock::new();
    ENV.get_or_init(|| {
        ort::init()
            .with_name("subordinate")
            .with_telemetry(false)
            .build()
            .map_err(|e| e.to_string())
    })
    .as_ref()
    .map_err(|e| anyhow!("ONNX Runtime init failed: {e}"))
}

pub fn load_session(path: &Path, threads: usize) -> Result<Session> {
    if !path.exists() {
        return Err(anyhow!("model file missing: {}", path.display()));
    }
    let e = |x: ort::Error<ort::session::builder::SessionBuilder>| anyhow!("{x}");
    // CPU only: never let ORT auto-register CoreML/DirectML/NPU providers
    let s = Session::builder(env()?)
        .map_err(|x| anyhow!("{x}"))?
        .with_auto_device(AutoDevicePolicy::PreferCPU)
        .map_err(e)?
        .with_execution_providers([ort::ep::CPU::default().build()])
        .map_err(e)?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(e)?
        .with_intra_threads(threads)
        .map_err(e)?
        .with_inter_threads(1)
        .map_err(e)?
        .with_intra_op_spinning(false)
        .map_err(e)?
        .with_inter_op_spinning(false)
        .map_err(e)?
        .commit_from_file(path)
        .map_err(|x| anyhow!("{x}"))
        .with_context(|| format!("loading {}", path.display()))?;
    tracing::info!(
        "loaded {} inputs={:?} outputs={:?}",
        path.display(),
        s.inputs().iter().map(|i| i.name().to_string()).collect::<Vec<_>>(),
        s.outputs().iter().map(|o| o.name().to_string()).collect::<Vec<_>>()
    );
    Ok(s)
}

pub fn f32_out(out: &SessionOutputs, name: &str) -> Result<(Vec<i64>, Vec<f32>)> {
    let v = out.get(name).ok_or_else(|| anyhow!("missing output {name}"))?;
    let (shape, data) = v.try_extract_tensor::<f32>().map_err(|e| anyhow!("{name}: {e}"))?;
    Ok((shape.to_vec(), data.to_vec()))
}

pub fn i64_out(out: &SessionOutputs, name: &str) -> Result<Vec<i64>> {
    let v = out.get(name).ok_or_else(|| anyhow!("missing output {name}"))?;
    let (_, data) = v.try_extract_tensor::<i64>().map_err(|e| anyhow!("{name}: {e}"))?;
    Ok(data.to_vec())
}

pub fn tensor_f32(shape: &[usize], data: Vec<f32>) -> Result<ort::value::Tensor<f32>> {
    ort::value::Tensor::from_array((shape.to_vec(), data)).map_err(|e| anyhow!("{e}"))
}

pub fn tensor_i64(shape: &[usize], data: Vec<i64>) -> Result<ort::value::Tensor<i64>> {
    ort::value::Tensor::from_array((shape.to_vec(), data)).map_err(|e| anyhow!("{e}"))
}

pub fn argmax(v: &[f32]) -> usize {
    let mut best = 0;
    let mut bv = f32::NEG_INFINITY;
    for (i, &x) in v.iter().enumerate() {
        if x > bv {
            bv = x;
            best = i;
        }
    }
    best
}

/// Tidy spacing and strip control tags from engine output.
pub fn clean_text(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
