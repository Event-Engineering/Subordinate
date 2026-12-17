use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EngineKind {
    Nemotron,
    Moonshine,
}

impl EngineKind {
    pub const ALL: [EngineKind; 2] = [EngineKind::Nemotron, EngineKind::Moonshine];
    pub fn label(self) -> &'static str {
        match self {
            EngineKind::Nemotron => "Nemotron Speech Streaming 0.6B (int4)",
            EngineKind::Moonshine => "Moonshine Streaming Medium",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "nemotron" => Some(Self::Nemotron),
            "moonshine" => Some(Self::Moonshine),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    /// Input device name; empty = system default.
    pub device: String,
    /// 0 = mix all channels, otherwise 1-based channel number.
    pub channel: u16,
    /// Linear gain applied before VAD/engine.
    pub gain_db: f32,
    /// Seconds below `silence_floor_dbfs` before "NO AUDIO" warning.
    pub no_audio_warn_secs: f32,
    pub silence_floor_dbfs: f32,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self { device: String::new(), channel: 0, gain_db: 0.0, no_audio_warn_secs: 5.0, silence_floor_dbfs: -60.0 }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct EngineConfig {
    pub kind: EngineKind,
    /// Model folders, relative to the exe unless absolute.
    pub nemotron_dir: String,
    pub moonshine_dir: String,
    pub vad_model: String,
    /// ONNX Runtime intra-op threads; 0 = auto (physical cores, max 4).
    pub threads: usize,
    pub vad_threshold: f32,
    /// Silence after speech before an utterance is finalised.
    pub vad_hangover_ms: u32,
    /// Audio kept from before speech onset.
    pub vad_preroll_ms: u32,
    /// Minimum speech to open an utterance (filters clicks/coughs).
    pub vad_min_speech_ms: u32,
    /// Start captioning as soon as the app launches.
    pub autostart: bool,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            kind: EngineKind::Nemotron,
            nemotron_dir: "models/nemotron-speech-streaming-en-0.6b-int4".into(),
            moonshine_dir: "models/moonshine-medium-streaming-en".into(),
            vad_model: "models/silero_vad.onnx".into(),
            threads: 0,
            vad_threshold: 0.5,
            vad_hangover_ms: 500,
            vad_preroll_ms: 400,
            vad_min_speech_ms: 120,
            autostart: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptionConfig {
    /// Monitor index (winit/EnumDisplayMonitors order) and its device name for re-matching.
    pub display_index: usize,
    pub display_name: String,
    /// Font key (see fonts.rs) or a path to a .ttf/.otf file.
    pub font: String,
    /// Sizes are in output pixels.
    pub font_size_px: f32,
    pub outline_px: f32,
    pub line_spacing: f32,
    /// Bottom of the caption block, as a fraction of output height from the top.
    pub vertical_pos: f32,
    /// Safe-area margins as fractions of output width/height.
    pub safe_left: f32,
    pub safe_right: f32,
    pub safe_top: f32,
    pub safe_bottom: f32,
    pub max_lines: usize,
    pub silence_clear_secs: f32,
    /// Roll-up animation time.
    pub rollup_ms: u32,
    /// Hide the output window if its monitor disappears.
    pub hide_when_display_missing: bool,
}

impl Default for CaptionConfig {
    fn default() -> Self {
        Self {
            display_index: 1,
            display_name: String::new(),
            font: "Arial Bold".into(),
            font_size_px: 64.0,
            outline_px: 6.0,
            line_spacing: 1.15,
            vertical_pos: 0.90,
            safe_left: 0.10,
            safe_right: 0.10,
            safe_top: 0.10,
            safe_bottom: 0.10,
            max_lines: 2,
            silence_clear_secs: 6.0,
            rollup_ms: 220,
            hide_when_display_missing: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Config {
    pub audio: AudioConfig,
    pub engine: EngineConfig,
    pub captions: CaptionConfig,
}

pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Resolve a configured path relative to the exe folder.
pub fn resolve(p: &str) -> PathBuf {
    let pb = PathBuf::from(p);
    if pb.is_absolute() {
        pb
    } else {
        exe_dir().join(pb)
    }
}

pub fn config_path() -> PathBuf {
    exe_dir().join("subordinate.toml")
}

impl Config {
    pub fn load() -> Self {
        let path = config_path();
        match std::fs::read_to_string(&path) {
            Ok(s) => match toml::from_str::<Config>(&s) {
                Ok(c) => c.sanitized(),
                Err(e) => {
                    tracing::error!("config parse error in {}: {e}; using defaults", path.display());
                    let _ = std::fs::copy(&path, path.with_extension("toml.bad"));
                    Config::default()
                }
            },
            Err(_) => {
                let c = Config::default();
                let _ = c.save();
                c
            }
        }
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let path = config_path();
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, toml::to_string_pretty(self)?)?;
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }

    pub fn sanitized(mut self) -> Self {
        let c = &mut self.captions;
        c.font_size_px = c.font_size_px.clamp(12.0, 300.0);
        c.outline_px = c.outline_px.clamp(0.0, 30.0);
        c.line_spacing = c.line_spacing.clamp(0.8, 2.5);
        c.vertical_pos = c.vertical_pos.clamp(0.1, 1.0);
        for m in [&mut c.safe_left, &mut c.safe_right, &mut c.safe_top, &mut c.safe_bottom] {
            *m = m.clamp(0.0, 0.4);
        }
        c.max_lines = c.max_lines.clamp(1, 6);
        c.silence_clear_secs = c.silence_clear_secs.clamp(0.5, 120.0);
        let e = &mut self.engine;
        e.vad_threshold = e.vad_threshold.clamp(0.05, 0.95);
        e.vad_hangover_ms = e.vad_hangover_ms.clamp(100, 3000);
        e.vad_preroll_ms = e.vad_preroll_ms.clamp(0, 1500);
        e.threads = e.threads.min(32);
        self
    }
}
