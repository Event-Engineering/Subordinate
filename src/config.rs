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
    /// Re-transcribe each finished sentence with Parakeet for better words and punctuation.
    pub second_pass: bool,
    pub parakeet_dir: String,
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
            second_pass: true,
            parakeet_dir: "models/parakeet-tdt-0.6b-v2-int8".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptionConfig {
    /// Monitor index (winit/EnumDisplayMonitors order) and its device name for re-matching.
    pub display_index: usize,
    pub display_name: String,
    /// Font family (see captions::FAMILIES) or a path to a .ttf/.otf file.
    pub font: String,
    /// 100 (thin) to 900 (black). Any value on a variable font; nearest installed weight otherwise.
    pub font_weight: u16,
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
    /// Fade time when captions are shown or hidden.
    pub fade_ms: u32,
    /// Hide the output window if its monitor disappears.
    pub hide_when_display_missing: bool,
    /// Output background (key) colour, sRGB.
    pub key_color: [u8; 3],
    /// Line alignment within the caption area. Left keeps each line's start still as words arrive.
    pub align: Align,
    /// Background box behind the text.
    pub box_enabled: bool,
    pub box_style: BoxStyle,
    /// sRGB; never green-dominant (see sanitized).
    pub box_color: [u8; 3],
    /// 0 = invisible, 1 = solid. Below 1 it is mixed with the key green.
    pub box_opacity: f32,
    pub box_pad_x_px: f32,
    pub box_pad_y_px: f32,
    pub box_radius_px: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    Left,
    Centre,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BoxStyle {
    /// One box per line, hugging the text.
    Line,
    /// One box around the whole caption block.
    Block,
}

/// The colour channel a chroma key removes (1 = green, 2 = blue, 0 = red), if the key is a strong primary.
pub fn key_channel(key: [u8; 3]) -> Option<usize> {
    let (i, &m) = key.iter().enumerate().max_by_key(|(_, v)| **v)?;
    let rest = key.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, v)| *v).max().unwrap_or(0);
    (m >= 128 && rest <= m / 3).then_some(i)
}

/// Output background presets (name, sRGB).
pub const KEY_COLORS: &[(&str, [u8; 3])] = &[("Green", [0, 255, 0]), ("Blue", [0, 0, 255]), ("Black", [0, 0, 0]), ("Magenta", [255, 0, 255])];

/// Box colour presets (name, sRGB).
pub const BOX_COLORS: &[(&str, [u8; 3])] = &[
    ("Black", [0, 0, 0]),
    ("Charcoal", [40, 40, 40]),
    ("Grey", [90, 90, 90]),
    ("Navy", [10, 20, 70]),
    ("Royal blue", [20, 50, 150]),
    ("Purple", [70, 20, 100]),
    ("Maroon", [100, 10, 30]),
    ("Red", [170, 20, 30]),
];

impl Default for CaptionConfig {
    fn default() -> Self {
        Self {
            display_index: 1,
            display_name: String::new(),
            font: "Inter (built in)".into(),
            font_weight: 700,
            font_size_px: 64.0,
            outline_px: 6.0,
            line_spacing: 1.15,
            vertical_pos: 0.90,
            safe_left: 0.10,
            safe_right: 0.10,
            safe_top: 0.0,
            safe_bottom: 0.0,
            max_lines: 2,
            silence_clear_secs: 6.0,
            rollup_ms: 220,
            fade_ms: 500,
            hide_when_display_missing: true,
            key_color: [0, 255, 0],
            box_enabled: false,
            box_style: BoxStyle::Line,
            align: Align::Centre,
            box_color: [0, 0, 0],
            box_opacity: 0.6,
            box_pad_x_px: 18.0,
            box_pad_y_px: 4.0,
            box_radius_px: 6.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Config {
    pub audio: AudioConfig,
    pub engine: EngineConfig,
    pub captions: CaptionConfig,
    pub ui: UiConfig,
    pub osc: OscConfig,
    pub updates: UpdatesConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdatesConfig {
    /// Look for a newer release in the background (it is only ever offered, never installed by itself).
    pub check: bool,
    /// Release feed: a latest.json written by CI.
    pub url: String,
}

impl Default for UpdatesConfig {
    fn default() -> Self {
        Self { check: true, url: crate::update::DEFAULT_FEED.into() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    /// Control window theme; follows the OS by default.
    pub theme: ThemeChoice,
    /// Settings panel open; hide it once configured for a bigger preview.
    pub settings_open: bool,
    /// Interface size as a zoom factor; 0 = auto (grows with the window).
    pub scale: f32,
    /// Settings panel width in points; only changes when dragged.
    pub settings_width: f32,
    /// Transcript text size in points (control window only).
    pub transcript_size: f32,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self { theme: ThemeChoice::System, settings_open: true, scale: 0.0, settings_width: 440.0, transcript_size: 16.0 }
    }
}

/// OSC remote control (e.g. Bitfocus Companion's Generic OSC module).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OscConfig {
    pub enabled: bool,
    /// UDP port to listen on (all interfaces).
    pub port: u16,
    /// Optional "host:port" that receives state feedback once a second and after each change.
    pub feedback: String,
}

impl Default for OscConfig {
    fn default() -> Self {
        Self { enabled: true, port: 9000, feedback: String::new() }
    }
}

/// Folder holding the exe, or on macOS the folder holding Subordinate.app.
pub fn exe_dir() -> PathBuf {
    let dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    if dir.ends_with("Contents/MacOS") {
        if let Some(app_parent) = dir.parent().and_then(Path::parent).and_then(Path::parent) {
            return app_parent.to_path_buf();
        }
    }
    dir
}

/// Where settings, logs, models and extra fonts live.
///
/// - `SUBORDINATE_HOME` if set.
/// - Portable: the folder beside the app, if it already holds `subordinate.toml`, `models/` or a
///   `portable` marker file (how earlier versions, and copied show folders, are laid out).
/// - Otherwise the per-user data folder, so the app itself can be a single file anywhere
///   (even read-only, like a Mac app opened from Downloads or a Windows install folder):
///   macOS `~/Library/Application Support/Subordinate`, Windows `%LOCALAPPDATA%\Subordinate`,
///   elsewhere `$XDG_DATA_HOME/subordinate` or `~/.local/share/subordinate`.
pub fn data_dir() -> PathBuf {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        if let Some(h) = std::env::var_os("SUBORDINATE_HOME").filter(|h| !h.is_empty()) {
            return PathBuf::from(h);
        }
        let beside = exe_dir();
        if ["subordinate.toml", "models", "portable"].iter().any(|f| beside.join(f).exists()) {
            return beside;
        }
        user_data_dir().unwrap_or(beside)
    })
    .clone()
}

pub fn is_portable() -> bool {
    data_dir() == exe_dir()
}

fn user_data_dir() -> Option<PathBuf> {
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(target_os = "macos") {
        env("HOME").map(|h| h.join("Library/Application Support/Subordinate"))
    } else if cfg!(windows) {
        env("LOCALAPPDATA").map(|d| d.join("Subordinate"))
    } else {
        env("XDG_DATA_HOME").map(|d| d.join("subordinate")).or_else(|| env("HOME").map(|h| h.join(".local/share/subordinate")))
    }
}

/// Resolve a configured path relative to the data folder.
pub fn resolve(p: &str) -> PathBuf {
    let pb = PathBuf::from(p);
    if pb.is_absolute() {
        pb
    } else {
        data_dir().join(pb)
    }
}

pub fn config_path() -> PathBuf {
    data_dir().join("subordinate.toml")
}

impl Config {
    pub fn load() -> Self {
        let path = config_path();
        let _ = std::fs::create_dir_all(data_dir());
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
        // older configs named the weight in the font ("Arial Bold")
        for (suffix, w) in [(" Black", 900), (" Bold", 700), (" SemiBold", 600)] {
            if let Some(f) = c.font.strip_suffix(suffix).map(str::to_string) {
                c.font = if f == "Inter" { "Inter (built in)".into() } else { f };
                c.font_weight = w;
            }
        }
        if c.font.starts_with("Inter SemiBold") {
            c.font = "Inter (built in)".into();
            c.font_weight = 600;
        }
        c.font_weight = c.font_weight.clamp(100, 950);
        c.font_size_px = c.font_size_px.clamp(12.0, 300.0);
        c.outline_px = c.outline_px.clamp(0.0, 30.0);
        c.line_spacing = c.line_spacing.clamp(0.8, 2.5);
        c.vertical_pos = c.vertical_pos.clamp(0.1, 1.0);
        // placement is just position (bottom of the block) and width, centred: the old separate
        // top/bottom margins only fought the position setting, so they're retired
        c.safe_top = 0.0;
        c.safe_bottom = 0.0;
        let side = ((c.safe_left + c.safe_right) / 2.0).clamp(0.0, 0.3);
        c.safe_left = side;
        c.safe_right = side;
        c.max_lines = c.max_lines.clamp(1, 6);
        c.silence_clear_secs = c.silence_clear_secs.clamp(0.5, 120.0);
        c.fade_ms = c.fade_ms.min(2000);
        c.box_opacity = c.box_opacity.clamp(0.0, 1.0);
        c.box_pad_x_px = c.box_pad_x_px.clamp(0.0, 100.0);
        c.box_pad_y_px = c.box_pad_y_px.clamp(0.0, 60.0);
        c.box_radius_px = c.box_radius_px.clamp(0.0, 60.0);
        // a box dominated by the key's colour channel would key out
        if let Some(k) = key_channel(c.key_color) {
            let others = (0..3).filter(|&i| i != k).map(|i| c.box_color[i]).max().unwrap_or(0);
            c.box_color[k] = c.box_color[k].min(others);
        }
        let e = &mut self.engine;
        e.vad_threshold = e.vad_threshold.clamp(0.05, 0.95);
        e.vad_hangover_ms = e.vad_hangover_ms.clamp(100, 3000);
        e.vad_preroll_ms = e.vad_preroll_ms.clamp(0, 1500);
        e.threads = e.threads.min(32);
        self
    }
}
