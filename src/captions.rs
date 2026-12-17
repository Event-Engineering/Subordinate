//! Caption model (stable line layout with provisional tail) and the keyed-output renderer.

use crate::config::CaptionConfig;
use crate::pipeline::CaptionEvent;
use egui::{Color32, FontFamily, FontId, Painter, Pos2, Rect, Vec2};
use std::time::Instant;

pub const GREEN: Color32 = Color32::from_rgb(0, 255, 0);
pub const CAPTION_FAMILY: &str = "caption";
const KEEP_LINES: usize = 12;

/// Measures text width in output pixels.
pub type Measure<'a> = &'a dyn Fn(&str) -> f32;

#[derive(Default, Clone)]
pub struct CaptionModel {
    /// Locked words laid out into lines; the last line is open.
    lines: Vec<Vec<String>>,
    /// Absolute index of lines[0] (for roll-up tracking).
    first_line_index: u64,
    /// Provisional words after the locked text.
    tentative: Vec<String>,
    utt: Option<u64>,
    locked_in_utt: usize,
    prev_hyp: Vec<String>,
    pub last_change: Option<Instant>,
    width_px: f32,
    /// After a clear mid-utterance: (utt, words already shown) to suppress.
    skip: Option<(u64, usize)>,
}

pub struct DisplayLine {
    pub index: u64,
    pub text: String,
}

impl CaptionModel {
    pub fn is_empty(&self) -> bool {
        self.lines.iter().all(|l| l.is_empty()) && self.tentative.is_empty()
    }

    pub fn clear(&mut self) {
        let next = self.first_line_index + self.lines.len() as u64 + 1;
        let skip = match (self.utt, self.skip) {
            (Some(u), Some((su, n))) if su == u => Some((u, n + self.prev_hyp.len())),
            (Some(u), _) => Some((u, self.prev_hyp.len())),
            _ => None,
        };
        *self = CaptionModel { first_line_index: next, width_px: self.width_px, skip, ..Default::default() };
    }

    fn words_for(&self, utt: u64, text: &str) -> Vec<String> {
        let mut w: Vec<String> = text.split_whitespace().map(str::to_string).collect();
        if let Some((u, n)) = self.skip {
            if u == utt {
                w.drain(..n.min(w.len()));
            }
        }
        w
    }

    /// Apply an event. Words already locked on screen never change.
    pub fn apply(&mut self, ev: &CaptionEvent, measure: Measure, width_px: f32) {
        self.relayout_if_needed(measure, width_px);
        match ev {
            CaptionEvent::Clear => self.clear(),
            CaptionEvent::Partial { utt, text } => {
                self.switch_utt(*utt, measure);
                let hyp = self.words_for(*utt, text);
                // lock words agreed by two consecutive hypotheses, never the last word
                let mut agree = 0;
                while agree < hyp.len().saturating_sub(1) && agree < self.prev_hyp.len() && hyp[agree] == self.prev_hyp[agree] {
                    agree += 1;
                }
                while self.locked_in_utt < agree {
                    let w = hyp[self.locked_in_utt].clone();
                    self.push_locked(w, measure);
                    self.locked_in_utt += 1;
                }
                self.tentative = hyp.get(self.locked_in_utt..).map(|s| s.to_vec()).unwrap_or_default();
                self.prev_hyp = hyp;
                self.last_change = Some(Instant::now());
            }
            CaptionEvent::Final { utt, text } => {
                self.switch_utt(*utt, measure);
                let words = self.words_for(*utt, text);
                self.skip = None;
                for w in words.into_iter().skip(self.locked_in_utt) {
                    self.push_locked(w, measure);
                }
                self.tentative.clear();
                self.prev_hyp.clear();
                self.locked_in_utt = 0;
                self.utt = None;
                self.last_change = Some(Instant::now());
            }
        }
    }

    fn switch_utt(&mut self, utt: u64, measure: Measure) {
        if self.utt != Some(utt) {
            if self.skip.is_some_and(|(u, _)| u != utt) {
                self.skip = None;
            }
            // previous utterance never finalised: keep what was shown
            for w in std::mem::take(&mut self.tentative) {
                self.push_locked(w, measure);
            }
            self.utt = Some(utt);
            self.locked_in_utt = 0;
            self.prev_hyp.clear();
        }
    }

    fn push_locked(&mut self, w: String, measure: Measure) {
        if self.lines.is_empty() {
            self.lines.push(Vec::new());
        }
        let open = self.lines.last_mut().unwrap();
        if open.is_empty() {
            open.push(w);
            return;
        }
        let candidate = format!("{} {}", open.join(" "), w);
        if measure(&candidate) <= self.width_px {
            open.push(w);
        } else {
            self.lines.push(vec![w]);
            if self.lines.len() > KEEP_LINES {
                self.lines.remove(0);
                self.first_line_index += 1;
            }
        }
    }

    fn relayout_if_needed(&mut self, measure: Measure, width_px: f32) {
        if (width_px - self.width_px).abs() < 0.5 {
            return;
        }
        self.width_px = width_px;
        let words: Vec<String> = self.lines.drain(..).flatten().collect();
        for w in words {
            self.push_locked(w, measure);
        }
    }

    /// Re-wrap after a font/size/margin change.
    pub fn force_relayout(&mut self, measure: Measure, width_px: f32) {
        self.width_px = -1.0;
        self.relayout_if_needed(measure, width_px);
    }

    /// Lines to show: locked lines, with provisional words wrapped after them.
    pub fn display_lines(&self, measure: Measure, width_px: f32) -> Vec<DisplayLine> {
        let mut out: Vec<DisplayLine> = Vec::new();
        let mut idx = self.first_line_index;
        for l in &self.lines {
            out.push(DisplayLine { index: idx, text: l.join(" ") });
            idx += 1;
        }
        if out.is_empty() {
            out.push(DisplayLine { index: idx, text: String::new() });
        }
        for w in &self.tentative {
            let last = out.last_mut().unwrap();
            if last.text.is_empty() {
                last.text = w.clone();
                continue;
            }
            let cand = format!("{} {}", last.text, w);
            if measure(&cand) <= width_px {
                last.text = cand;
            } else {
                let i = last.index + 1;
                out.push(DisplayLine { index: i, text: w.clone() });
            }
        }
        while out.last().is_some_and(|l| l.text.is_empty()) {
            out.pop();
        }
        out
    }
}

/// Smooth roll-up state for one output surface.
#[derive(Default)]
pub struct Rollup {
    bottom: Option<u64>,
    offset_lines: f32,
    last: Option<Instant>,
}

impl Rollup {
    /// Returns the current offset in lines (positive = drawn lower, sliding up).
    pub fn update(&mut self, bottom: Option<u64>, rollup_ms: u32) -> f32 {
        let now = Instant::now();
        let dt = self.last.map(|t| now.duration_since(t).as_secs_f32()).unwrap_or(0.0);
        self.last = Some(now);
        match (self.bottom, bottom) {
            (Some(a), Some(b)) if b > a => self.offset_lines += (b - a).min(3) as f32,
            (Some(a), Some(b)) if b < a && a - b <= 1 => self.offset_lines -= (a - b) as f32,
            (_, None) => self.offset_lines = 0.0,
            _ => {}
        }
        self.bottom = bottom;
        let tau = (rollup_ms.max(1) as f32 / 1000.0) / 3.0;
        self.offset_lines *= (-dt / tau).exp();
        if self.offset_lines.abs() < 0.002 {
            self.offset_lines = 0.0;
        }
        self.offset_lines
    }
    pub fn animating(&self) -> bool {
        self.offset_lines != 0.0
    }
}

pub struct Style {
    pub font_px: f32,
    pub outline_px: f32,
    pub line_spacing: f32,
    pub max_lines: usize,
    pub vertical_pos: f32,
    pub safe: [f32; 4], // left, right, top, bottom
}

impl Style {
    pub fn from(c: &CaptionConfig) -> Self {
        Self {
            font_px: c.font_size_px,
            outline_px: c.outline_px,
            line_spacing: c.line_spacing,
            max_lines: c.max_lines,
            vertical_pos: c.vertical_pos,
            safe: [c.safe_left, c.safe_right, c.safe_top, c.safe_bottom],
        }
    }
    /// Usable text width in output pixels for an output of `w` pixels.
    pub fn text_width_px(&self, w: f32) -> f32 {
        (w * (1.0 - self.safe[0] - self.safe[1]) - 2.0 * self.outline_px).max(50.0)
    }
}

pub fn font_id(px_per_unit: f32, style: &Style) -> FontId {
    FontId::new(style.font_px / px_per_unit, FontFamily::Name(CAPTION_FAMILY.into()))
}

/// Draw captions into `rect` (screen units). `scale` = output pixels per screen unit.
pub fn draw(painter: &Painter, rect: Rect, lines: &[DisplayLine], offset_lines: f32, style: &Style, scale: f32, ppp: f32) {
    // overdraw past the edges so edge feathering never blends with anything but green
    painter.rect_filled(rect.expand(4.0), 0.0, GREEN);
    if lines.is_empty() {
        return;
    }
    let font = font_id(scale, style);
    let lh = style.font_px * style.line_spacing / scale;
    let w = rect.width();
    let h = rect.height();
    let left = rect.left() + w * style.safe[0];
    let right = rect.right() - w * style.safe[1];
    let top_limit = rect.top() + h * style.safe[2];
    let bottom_limit = rect.bottom() - h * style.safe[3];
    let bottom = (rect.top() + h * style.vertical_pos).min(bottom_limit);
    let ol = style.outline_px / scale;
    let block_top = (bottom - lh * style.max_lines as f32).max(top_limit - ol);
    // hard clip: top of the N-line block; below lets the new line rise in
    let clip = Rect::from_min_max(Pos2::new(rect.left(), block_top - ol), Pos2::new(rect.right(), (bottom + lh + ol).min(rect.bottom())));
    let p = painter.with_clip_rect(clip.intersect(rect));
    // the line scrolling out is only drawn while the roll-up runs
    let extra = usize::from(offset_lines > 0.001);
    let visible = lines.len().min(style.max_lines + extra);
    let shown = &lines[lines.len() - visible..];
    let center_x = (left + right) / 2.0;
    // ring offsets for a solid outline
    let mut offsets: Vec<Vec2> = Vec::new();
    if ol > 0.0 {
        let r_px = style.outline_px;
        for frac in [1.0f32, 0.7, 0.4] {
            let r = ol * frac;
            let n = ((2.0 * std::f32::consts::PI * r_px * frac / 1.5).ceil() as usize).clamp(8, 96);
            for k in 0..n {
                let a = k as f32 / n as f32 * std::f32::consts::TAU;
                offsets.push(Vec2::new(a.cos() * r, a.sin() * r));
            }
        }
    }
    for (i, line) in shown.iter().enumerate() {
        let from_bottom = (shown.len() - 1 - i) as f32;
        let y = bottom - (from_bottom + 1.0) * lh + offset_lines * lh;
        let galley = p.layout_no_wrap(line.text.clone(), font.clone(), Color32::WHITE);
        let gw = galley.size().x;
        let gh = galley.size().y;
        let x = center_x - gw / 2.0;
        let snap = |v: f32| (v * ppp).round() / ppp;
        let pos = Pos2::new(snap(x), snap(y + (lh - gh) / 2.0));
        for o in &offsets {
            p.galley_with_override_text_color(pos + *o, galley.clone(), Color32::BLACK);
        }
        p.galley(pos, galley, Color32::WHITE);
    }
}

// ---------- fonts ----------

pub const FONT_CHOICES: &[(&str, &[&str])] = &[
    ("Arial Bold", &["arialbd.ttf", "Arial Bold.ttf"]),
    ("Arial Black", &["ariblk.ttf", "Arial Black.ttf"]),
    ("Segoe UI Bold", &["segoeuib.ttf"]),
    ("Segoe UI Black", &["seguibl.ttf"]),
    ("Calibri Bold", &["calibrib.ttf"]),
    ("Verdana Bold", &["verdanab.ttf", "Verdana Bold.ttf"]),
    ("Tahoma Bold", &["tahomabd.ttf", "Tahoma Bold.ttf"]),
    ("Trebuchet MS Bold", &["trebucbd.ttf", "Trebuchet MS Bold.ttf"]),
];

fn font_dirs() -> Vec<std::path::PathBuf> {
    let mut v = Vec::new();
    if let Ok(w) = std::env::var("WINDIR") {
        v.push(std::path::PathBuf::from(w).join("Fonts"));
    }
    if let Ok(l) = std::env::var("LOCALAPPDATA") {
        v.push(std::path::PathBuf::from(l).join("Microsoft\\Windows\\Fonts"));
    }
    v.push(crate::config::exe_dir().join("fonts"));
    v.push("/System/Library/Fonts/Supplemental".into());
    v.push("/Library/Fonts".into());
    v
}

/// Load the caption font bytes for a configured key or file path.
pub fn load_font_bytes(key: &str) -> Option<(String, Vec<u8>)> {
    let p = std::path::Path::new(key);
    if p.extension().is_some() {
        let pb = if p.is_absolute() { p.to_path_buf() } else { crate::config::exe_dir().join(p) };
        if let Ok(b) = std::fs::read(&pb) {
            return Some((pb.display().to_string(), b));
        }
    }
    let files = FONT_CHOICES.iter().find(|(n, _)| n.eq_ignore_ascii_case(key)).map(|(_, f)| *f).unwrap_or(&["arialbd.ttf", "Arial Bold.ttf"]);
    for d in font_dirs() {
        for f in files {
            let pb = d.join(f);
            if let Ok(b) = std::fs::read(&pb) {
                return Some((pb.display().to_string(), b));
            }
        }
    }
    None
}

pub fn install_fonts(ctx: &egui::Context, key: &str) {
    let mut defs = egui::FontDefinitions::default();
    let mut family = Vec::new();
    match load_font_bytes(key) {
        Some((path, bytes)) => {
            tracing::info!("caption font: {path}");
            defs.font_data.insert("caption_font".into(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
            family.push("caption_font".to_string());
        }
        None => tracing::warn!("caption font '{key}' not found; using built-in font"),
    }
    if let Some(fallback) = defs.families.get(&FontFamily::Proportional).cloned() {
        family.extend(fallback);
    }
    defs.families.insert(FontFamily::Name(CAPTION_FAMILY.into()), family);
    ctx.set_fonts(defs);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::CaptionEvent::*;

    fn m(s: &str) -> f32 {
        s.chars().count() as f32 * 10.0
    }
    fn texts(c: &CaptionModel) -> Vec<String> {
        c.display_lines(&m, 200.0).into_iter().map(|l| l.text).collect()
    }

    #[test]
    fn locked_text_never_reflows() {
        let mut c = CaptionModel::default();
        let p = |t: &str| Partial { utt: 0, text: t.into() };
        c.apply(&p("good"), &m, 200.0);
        c.apply(&p("good after"), &m, 200.0);
        c.apply(&p("good afternoon everyone"), &m, 200.0);
        let before = texts(&c);
        // revision of an already-locked word must not change the screen
        c.apply(&p("could afternoon everyone and welcome"), &m, 200.0);
        let after = texts(&c);
        assert!(after[0].starts_with("good afternoon"), "{after:?} vs {before:?}");
        c.apply(&Final { utt: 0, text: "could afternoon everyone and welcome to this year's ceremony".into() }, &m, 200.0);
        let fin = texts(&c);
        assert_eq!(fin[0], "good afternoon");
        for l in &fin {
            assert!(m(l) <= 200.0, "line too wide: {l}");
        }
    }

    #[test]
    fn clear_mid_utterance_does_not_resurrect_words() {
        let mut c = CaptionModel::default();
        c.apply(&Partial { utt: 3, text: "one two three".into() }, &m, 200.0);
        c.clear();
        c.apply(&Partial { utt: 3, text: "one two three four".into() }, &m, 200.0);
        assert_eq!(texts(&c), vec!["four".to_string()]);
        c.apply(&Final { utt: 3, text: "one two three four five".into() }, &m, 200.0);
        assert_eq!(texts(&c), vec!["four five".to_string()]);
        c.apply(&Partial { utt: 4, text: "next".into() }, &m, 200.0);
        assert_eq!(texts(&c), vec!["four five next".to_string()]);
    }

    #[test]
    fn line_indices_increase_for_rollup() {
        let mut c = CaptionModel::default();
        let words = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu";
        c.apply(&Final { utt: 0, text: words.into() }, &m, 200.0);
        let l = c.display_lines(&m, 200.0);
        assert!(l.len() > 2);
        assert!(l.windows(2).all(|w| w[1].index == w[0].index + 1));
        let mut r = Rollup::default();
        r.update(Some(l[l.len() - 2].index), 200);
        assert!(r.update(Some(l.last().unwrap().index), 200) > 0.5);
    }
}
