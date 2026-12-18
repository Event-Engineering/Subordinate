//! Caption model (stable line layout with provisional tail) and the keyed-output renderer.

use crate::config::CaptionConfig;
use crate::pipeline::CaptionEvent;
use egui::{Color32, FontFamily, FontId, Painter, Pos2, Rect, Vec2};
use std::time::Instant;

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
    /// Words this utterance added to `lines` (punctuation glued to earlier words not counted).
    shown_in_utt: usize,
}

/// Append late punctuation unless the text already ends in some (e.g. from a second pass).
pub fn glue_punct(prev: &mut String, p: &str) {
    if !prev.ends_with(|c: char| is_punct_only(&c.to_string())) {
        prev.push_str(p);
    }
}

/// A "word" that is only punctuation, which the engine can emit late (start of next utterance).
pub fn is_punct_only(w: &str) -> bool {
    !w.is_empty() && w.chars().all(|c| matches!(c, '.' | ',' | '?' | '!' | ';' | ':' | '…'))
}

/// Whether a word closes a sentence: ends in . ? or ! (allowing a closing quote or bracket),
/// but not an abbreviation with dots inside it such as "e.g.".
pub fn ends_sentence(w: &str) -> bool {
    let w = w.trim_end_matches(|c: char| matches!(c, '"' | '\'' | '”' | '’' | ')' | ']'));
    if w.ends_with(['?', '!']) {
        return true;
    }
    w.strip_suffix('.').is_some_and(|stem| !stem.is_empty() && !stem.ends_with('.') && !stem.contains('.'))
}

/// The word with its first letter capitalised, if it starts with a lower-case letter. Words
/// with a capital inside already (iPhone, eBay) are left as they are.
pub fn capitalise(w: &str) -> String {
    if w.chars().skip(1).any(char::is_uppercase) {
        return w.to_string();
    }
    let mut c = w.chars();
    match c.next() {
        Some(f) if f.is_lowercase() => f.to_uppercase().chain(c).collect(),
        _ => w.to_string(),
    }
}

/// Text with every word after a full stop, question mark or exclamation mark capitalised.
/// `after_sentence` says whether the text before it ended a sentence.
pub fn sentence_case(text: &str, mut after_sentence: bool) -> String {
    let mut out = Vec::new();
    for w in text.split_whitespace() {
        let w = if after_sentence && !is_punct_only(w) { capitalise(w) } else { w.to_string() };
        after_sentence = ends_sentence(&w) || (after_sentence && is_punct_only(&w));
        out.push(w);
    }
    out.join(" ")
}

#[derive(Clone)]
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
                // spoken numbers become figures, and a number locks only once it is complete:
                // the word after it (past any "and"/"point") is agreed, so "twenty" can't lock as 20
                // before "thousand" arrives
                let groups = crate::numbers::group(&hyp);
                let mut rest = None;
                for (gi, g) in groups.iter().enumerate() {
                    if g.end <= self.locked_in_utt {
                        continue;
                    }
                    if g.start < self.locked_in_utt {
                        // a number grew back over words already shown: show the rest as said
                        rest = Some(hyp[self.locked_in_utt..].to_vec());
                        break;
                    }
                    let complete = !g.number || {
                        let mut j = gi + 1;
                        if groups.get(j).is_some_and(|n| !n.number && crate::numbers::is_joiner(&n.text)) {
                            j += 1;
                        }
                        groups.get(j).is_some_and(|n| n.start < agree)
                    };
                    if g.end > agree || !complete {
                        break;
                    }
                    self.push_locked(g.text.clone(), measure);
                    self.locked_in_utt = g.end;
                }
                self.tentative = rest.unwrap_or_else(|| groups.iter().filter(|g| g.start >= self.locked_in_utt).map(|g| g.text.clone()).collect());
                self.prev_hyp = hyp;
                self.last_change = Some(Instant::now());
            }
            CaptionEvent::Final { utt, text } => {
                self.switch_utt(*utt, measure);
                let raw = self.words_for(*utt, text);
                self.skip = None;
                let words: Vec<String> = crate::numbers::group(&raw).into_iter().map(|g| g.text).collect();
                // compare with the latest hypothesis up to what was locked, formatted the same way
                let upto = self.locked_in_utt.min(self.prev_hyp.len());
                let locked: Vec<String> = crate::numbers::group(&self.prev_hyp[..upto]).into_iter().map(|g| g.text).collect();
                if words.len() >= locked.len() && words[..locked.len()] == *locked {
                    for w in words.into_iter().skip(locked.len()) {
                        self.push_locked(w, measure);
                    }
                } else {
                    // final text disagrees with what was locked (re-decoding engines): replace this utterance once
                    self.pop_utt_words();
                    for w in words {
                        self.push_locked(w, measure);
                    }
                }
                self.tentative.clear();
                self.prev_hyp.clear();
                self.locked_in_utt = 0;
                self.shown_in_utt = 0;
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
            self.shown_in_utt = 0;
            self.prev_hyp.clear();
        }
    }

    fn pop_utt_words(&mut self) {
        for _ in 0..self.shown_in_utt {
            while self.lines.len() > 1 && self.lines.last().is_some_and(|l| l.is_empty()) {
                self.lines.pop();
            }
            if let Some(l) = self.lines.last_mut() {
                l.pop();
            }
        }
        while self.lines.len() > 1 && self.lines.last().is_some_and(|l| l.is_empty()) {
            self.lines.pop();
        }
        self.shown_in_utt = 0;
    }

    fn push_locked(&mut self, w: String, measure: Measure) {
        if is_punct_only(&w) {
            // late punctuation belongs to the previous word; drop it if the screen was cleared
            if let Some(last) = self.lines.iter_mut().rev().find_map(|l| l.last_mut()) {
                glue_punct(last, &w);
            }
            return;
        }
        self.shown_in_utt += 1;
        // a new sentence starts with a capital, whatever case the engine gave it
        let w = match self.lines.iter().rev().find_map(|l| l.last()) {
            Some(prev) if ends_sentence(prev) => capitalise(&w),
            _ => w,
        };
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
        let shown = self.shown_in_utt;
        for w in words {
            self.push_locked(w, measure);
        }
        self.shown_in_utt = shown;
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
        let mut after_sentence = self.lines.iter().rev().find_map(|l| l.last()).is_some_and(|w| ends_sentence(w));
        for w in &self.tentative {
            let last = out.last_mut().unwrap();
            if is_punct_only(w) {
                glue_punct(&mut last.text, w);
                after_sentence = ends_sentence(&last.text);
                continue;
            }
            let w = &if after_sentence { capitalise(w) } else { w.clone() };
            after_sentence = ends_sentence(w);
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
}

impl Rollup {
    /// Advance by `dt` seconds; returns the current offset in lines (positive = drawn lower, sliding up).
    pub fn step(&mut self, bottom: Option<u64>, rollup_ms: u32, dt: f32) -> f32 {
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

/// How long a new word takes to fade in.
pub const WORD_FADE_SECS: f32 = 0.15;
/// How long captions take to fade out when they clear (after silence, Clear or Stop).
pub const CLEAR_FADE_SECS: f32 = 0.25;
/// Time constant for a centred line gliding to its new width as words arrive.
const GLIDE_TAU_SECS: f32 = 0.06;

/// Ease in and out.
pub fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Per-line animation: text that arrived recently, fading in, and the width the line is drawn at.
#[derive(Default)]
struct LineAnim {
    text: String,
    /// (byte offset where newer text starts, seconds since it arrived); oldest first.
    segs: Vec<(usize, f32)>,
    /// Drawn width in screen points, gliding towards the laid-out width.
    width: Option<f32>,
}

/// Everything that moves on one output surface: roll-up, words fading in, lines gliding to
/// their new centre, and the last captions fading out after a clear.
#[derive(Default)]
pub struct Motion {
    rollup: Rollup,
    offset: f32,
    lines: std::collections::HashMap<u64, LineAnim>,
    prev: Vec<DisplayLine>,
    /// The captions that were just cleared, and how visible they still are.
    ghost: Option<(Vec<DisplayLine>, f32)>,
    dt: f32,
    last: Option<Instant>,
    gliding: bool,
    /// Whether anything was moving after the last frame. If not, the app was redrawing slowly
    /// and the time since then mustn't count, or an animation starting now would be skipped.
    moving: bool,
}

/// Length in bytes of the longest common prefix, on a char boundary.
fn common_prefix(a: &str, b: &str) -> usize {
    a.char_indices().zip(b.chars()).take_while(|((_, x), y)| x == y).last().map(|((i, c), _)| i + c.len_utf8()).unwrap_or(0)
}

impl Motion {
    /// Advance one frame for the lines about to be drawn. `animate` is false for the test
    /// pattern, which is drawn still.
    pub fn update(&mut self, lines: &[DisplayLine], rollup_ms: u32, animate: bool) {
        let now = Instant::now();
        let since = self.last.map(|t| now.duration_since(t).as_secs_f32()).unwrap_or(0.0);
        self.dt = if self.moving { since.min(0.1) } else { 0.0 };
        self.last = Some(now);
        if !animate {
            *self = Motion { last: self.last, ..Default::default() };
            return;
        }
        // cleared: keep the old lines to fade out; new speech replaces them at once
        if lines.is_empty() && !self.prev.is_empty() {
            self.ghost = Some((std::mem::take(&mut self.prev), 1.0));
        }
        if !lines.is_empty() {
            self.ghost = None;
        }
        if let Some((_, a)) = &mut self.ghost {
            *a -= self.dt / CLEAR_FADE_SECS;
            if *a <= 0.0 {
                self.ghost = None;
            }
        }
        let dt = self.dt;
        self.lines.retain(|i, _| lines.iter().any(|l| l.index == *i));
        for l in lines {
            let a = self.lines.entry(l.index).or_default();
            if a.text != l.text {
                let keep = common_prefix(&a.text, &l.text);
                a.segs.retain(|s| s.0 < keep);
                if keep < l.text.len() {
                    a.segs.push((keep, 0.0));
                }
                a.text = l.text.clone();
            } else {
                for s in &mut a.segs {
                    s.1 += dt;
                }
                a.segs.retain(|s| s.1 < WORD_FADE_SECS);
            }
        }
        self.offset = self.rollup.step(lines.last().map(|l| l.index), rollup_ms, dt);
        self.prev = lines.to_vec();
        self.moving = self.animating();
    }

    pub fn animating(&self) -> bool {
        self.rollup.animating() || self.ghost.is_some() || self.gliding || self.lines.values().any(|a| !a.segs.is_empty())
    }
}

#[derive(Clone)]
pub struct Style {
    pub font_px: f32,
    pub outline_px: f32,
    pub line_spacing: f32,
    pub max_lines: usize,
    pub vertical_pos: f32,
    pub safe: [f32; 4], // left, right, top, bottom
    /// Output background (key) colour.
    pub key: Color32,
    /// Caption visibility for fades: 0 = only the key colour, 1 = fully on.
    pub alpha: f32,
    /// Opaque box colour already mixed with the key colour, or None.
    pub box_fill: Option<Color32>,
    pub box_block: bool,
    /// Lines start at the left of the caption area instead of being centred.
    pub align_left: bool,
    pub box_pad: Vec2,
    pub box_radius: f32,
}

/// `color` at `opacity` over the key colour, as an opaque colour (sRGB mix, as a keyer sees it).
pub fn over_key(color: [u8; 3], opacity: f32, key: [u8; 3]) -> Color32 {
    let a = opacity.clamp(0.0, 1.0);
    let mix = |c: u8, g: u8| (c as f32 * a + g as f32 * (1.0 - a)).round() as u8;
    Color32::from_rgb(mix(color[0], key[0]), mix(color[1], key[1]), mix(color[2], key[2]))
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
            key: Color32::from_rgb(c.key_color[0], c.key_color[1], c.key_color[2]),
            alpha: 1.0,
            box_fill: (c.box_enabled && c.box_opacity > 0.0).then(|| over_key(c.box_color, c.box_opacity, c.key_color)),
            box_block: c.box_style == crate::config::BoxStyle::Block,
            align_left: c.align == crate::config::Align::Left,
            box_pad: Vec2::new(c.box_pad_x_px, c.box_pad_y_px),
            box_radius: c.box_radius_px,
        }
    }
    /// Usable text width in output pixels for an output of `w` pixels.
    pub fn text_width_px(&self, w: f32) -> f32 {
        let pad = if self.box_fill.is_some() { 2.0 * self.box_pad.x } else { 0.0 };
        (w * (1.0 - self.safe[0] - self.safe[1]) - 2.0 * self.outline_px - pad).max(50.0)
    }
}

pub fn font_id(px_per_unit: f32, style: &Style) -> FontId {
    FontId::new(style.font_px / px_per_unit, FontFamily::Name(CAPTION_FAMILY.into()))
}

const TEST_TEXT: &str = "Good afternoon, everyone, and welcome to this year's graduation ceremony. \
It is my great privilege to stand before you today. Please join me in congratulating the class of 2026!";

/// Caption lines for the test pattern, wrapped with the live layout rules.
pub fn test_lines(measure: Measure, width_px: f32, max_lines: usize) -> Vec<DisplayLine> {
    let mut m = CaptionModel::default();
    m.apply(&CaptionEvent::Final { utt: 0, text: TEST_TEXT.into() }, measure, width_px);
    let lines = m.display_lines(measure, width_px);
    let n = lines.len().min(max_lines.max(1));
    lines.into_iter().take(n).collect()
}

/// Test pattern for lining up the chroma key, drawn over the key colour and the sample captions:
/// frame edge and corner triangles (cropping/scaling), smooth ramps from the key colour to white and
/// to black (key clip, gain and spill), a black-to-white ramp and a stepped grey wedge, a moving
/// marker (output is live and smooth) and an info panel.
pub fn draw_test_pattern(painter: &Painter, rect: Rect, style: &Style, scale: f32, info: &[String], t_secs: f64) {
    let px = |v: f32| v / scale; // output pixels -> screen units
    let w = rect.width();
    let h = rect.height();
    let white = Color32::WHITE;
    let black = Color32::BLACK;
    let label = |p: Pos2, text: &str, align: egui::Align2| {
        let font = FontId::new(px(15.0).max(6.0), FontFamily::Name(crate::theme::SEMIBOLD.into()));
        let g = painter.layout_no_wrap(text.to_string(), font, white);
        let r = align.anchor_size(p, g.size());
        painter.rect_filled(r.expand(px(3.0)), px(3.0), Color32::from_black_alpha(200));
        painter.galley(r.min, g, white);
    };

    // frame edge: a 1-pixel border and corner marks show cropping or scaling on the mixer
    painter.rect_stroke(rect.shrink(px(0.5)), 0.0, egui::Stroke::new(px(1.0), white), egui::StrokeKind::Middle);
    // corner triangles: the right angle sits exactly on the corner pixel, so a cropped or
    // overscanned picture shows as a blunted or missing tip
    let tri = px(64.0);
    for (cx, cy, sx, sy) in [(rect.left(), rect.top(), 1.0, 1.0), (rect.right(), rect.top(), -1.0, 1.0), (rect.left(), rect.bottom(), 1.0, -1.0), (rect.right(), rect.bottom(), -1.0, -1.0)] {
        let c = Pos2::new(cx, cy);
        painter.add(egui::Shape::convex_polygon(vec![c, c + Vec2::new(sx * tri, 0.0), c + Vec2::new(0.0, sy * tri)], white, egui::Stroke::NONE));
    }

    // ramps, centred: no outlines, so the key end of each ramp disappears into the background
    let key = Color32::from_rgb(style.key.r(), style.key.g(), style.key.b());
    let ramp_w = w * 0.72;
    let band_h = h * 0.07;
    let gap = h * 0.045;
    let x0 = rect.center().x - ramp_w / 2.0;
    let mut y = rect.top() + h * 0.2;
    let ramps: [(&str, Color32, Color32); 3] = [("Background to white", key, white), ("Background to black", key, black), ("Black to white", black, white)];
    for (name, a, b) in ramps {
        let r = Rect::from_min_size(Pos2::new(x0, y), Vec2::new(ramp_w, band_h));
        ramp(painter, r, a, b);
        label(Pos2::new(r.left(), r.top() - px(6.0)), name, egui::Align2::LEFT_BOTTOM);
        y += band_h + gap;
    }
    // stepped grey wedge: exact 10% steps for the keyer's clip on black, greys and white
    let steps = 11;
    let sw = ramp_w / steps as f32;
    let wedge = Rect::from_min_size(Pos2::new(x0, y), Vec2::new(ramp_w, band_h * 0.7));
    for i in 0..steps {
        let v = (i as f32 / (steps - 1) as f32 * 255.0).round() as u8;
        painter.rect_filled(Rect::from_min_size(Pos2::new(wedge.left() + sw * i as f32, wedge.top()), Vec2::new(sw, wedge.height())), 0.0, Color32::from_gray(v));
    }
    label(Pos2::new(wedge.left(), wedge.top() - px(6.0)), "Grey steps 0–100%", egui::Align2::LEFT_BOTTOM);
    // percentage scale under the wedge, shared by every ramp above
    let font = FontId::new(px(13.0).max(6.0), FontFamily::Name(crate::theme::SEMIBOLD.into()));
    for i in 0..=4 {
        let u = i as f32 / 4.0;
        let x = wedge.left() + u * ramp_w;
        let g = painter.layout_no_wrap(format!("{}%", i * 25), font.clone(), white);
        let align = match i {
            0 => egui::Align2::LEFT_TOP,
            4 => egui::Align2::RIGHT_TOP,
            _ => egui::Align2::CENTER_TOP,
        };
        let r = align.anchor_size(Pos2::new(x, wedge.bottom() + px(6.0)), g.size());
        painter.rect_filled(r.expand(px(2.0)), px(2.0), Color32::from_black_alpha(200));
        painter.galley(r.min, g, white);
    }

    // moving marker: proves the output is live and shows judder or tearing
    let track = Rect::from_min_size(Pos2::new(x0, wedge.bottom() + px(40.0)), Vec2::new(ramp_w, px(16.0)));
    painter.line_segment([track.left_center(), track.right_center()], egui::Stroke::new(px(1.0).max(0.5), Color32::from_gray(210)));
    let phase = (t_secs % 4.0) / 2.0;
    let u = if phase < 1.0 { phase } else { 2.0 - phase } as f32;
    let mx = track.left() + u * (track.width() - track.height());
    painter.rect_filled(Rect::from_min_size(Pos2::new(mx, track.top()), Vec2::splat(track.height())), px(2.0), white);

    // info panel, top left
    let x = rect.left() + w * 0.04;
    let mut y = rect.top() + h * 0.05;
    let lines: Vec<_> = info
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let font = if i == 0 { FontId::new(px(22.0).max(7.0), FontFamily::Name(crate::theme::HEADING.into())) } else { FontId::proportional(px(16.0).max(6.0)) };
            painter.layout_no_wrap(l.clone(), font, white)
        })
        .collect();
    let pw = lines.iter().map(|g| g.size().x).fold(0.0, f32::max) + px(28.0);
    let ph = lines.iter().map(|g| g.size().y + px(4.0)).sum::<f32>() + px(20.0);
    let panel = Rect::from_min_size(Pos2::new(x, y), Vec2::new(pw, ph));
    painter.rect_filled(panel, px(6.0), Color32::from_rgb(0x14, 0x14, 0x14));
    crate::theme::logo(painter, Rect::from_min_size(panel.min + Vec2::new(px(12.0), px(9.0)), Vec2::splat(px(22.0))));
    y += px(10.0);
    for (i, g) in lines.into_iter().enumerate() {
        let gx = if i == 0 { x + px(38.0) } else { x + px(14.0) };
        let gh = g.size().y;
        painter.galley(Pos2::new(gx, y), g, white);
        y += gh + px(4.0);
    }
}

/// Smooth horizontal ramp from `a` (left) to `b` (right), mixed in sRGB in narrow columns so
/// it's even whatever space the renderer interpolates vertex colours in.
fn ramp(p: &Painter, r: Rect, a: Color32, b: Color32) {
    let n = 64;
    let mut mesh = egui::Mesh::default();
    for i in 0..=n {
        let u = i as f32 / n as f32;
        let x = r.left() + u * r.width();
        let c = mix(a, b, u);
        mesh.colored_vertex(Pos2::new(x, r.top()), c);
        mesh.colored_vertex(Pos2::new(x, r.bottom()), c);
        if i > 0 {
            let k = (i * 2) as u32;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k - 1, k + 1, k);
        }
    }
    p.add(egui::Shape::mesh(mesh));
}

/// Linear sRGB mix from `a` to `b`.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

fn snap_rect(r: Rect, ppp: f32) -> Rect {
    let s = |v: f32| (v * ppp).round() / ppp;
    Rect::from_min_max(Pos2::new(s(r.min.x), s(r.min.y)), Pos2::new(s(r.max.x), s(r.max.y)))
}

/// Draw captions into `rect` (screen units). `scale` = output pixels per screen unit.
pub fn draw(painter: &Painter, rect: Rect, lines: &[DisplayLine], motion: &mut Motion, style: &Style, scale: f32, ppp: f32) {
    // overdraw past the edges so edge feathering never blends with anything but the key colour
    painter.rect_filled(rect.expand(4.0), 0.0, style.key);
    motion.gliding = false;
    if let Some((ghost, a)) = motion.ghost.take() {
        let faded = Style { alpha: style.alpha * smooth(a), ..style.clone() };
        let mut still = Motion::default();
        draw_lines(painter, rect, &ghost, &mut still, &faded, scale, ppp);
        motion.ghost = Some((ghost, a));
    }
    draw_lines(painter, rect, lines, motion, style, scale, ppp);
}

fn draw_lines(painter: &Painter, rect: Rect, lines: &[DisplayLine], motion: &mut Motion, style: &Style, scale: f32, ppp: f32) {
    let offset_lines = motion.offset;
    if lines.is_empty() || style.alpha <= 0.002 {
        return;
    }
    // fades are drawn as opaque mixes with the key colour (what a keyer sees as partial transparency)
    let fade = |c: Color32| mix(style.key, c, style.alpha);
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
    let pad = if style.box_fill.is_some() { style.box_pad / scale } else { Vec2::ZERO };
    // hard clip: top of the N-line block; below lets the new line rise in
    let clip = Rect::from_min_max(Pos2::new(rect.left(), block_top - ol - pad.y), Pos2::new(rect.right(), (bottom + lh + ol + pad.y).min(rect.bottom())));
    let p = painter.with_clip_rect(clip.intersect(rect));
    // the line scrolling out is only drawn while the roll-up runs
    let extra = usize::from(offset_lines > 0.001);
    let visible = lines.len().min(style.max_lines + extra);
    let shown = &lines[lines.len() - visible..];
    let center_x = (left + right) / 2.0;
    // where a line's text starts: at the left of the caption area (inside the outline and box
    // padding), or centred on its visible width but never past the margins while a word is
    // still fading in at the end
    let text_left = |visible: f32, full: f32| {
        if style.align_left {
            left + ol + pad.x
        } else {
            (center_x - visible / 2.0).min(right - full).max(left)
        }
    };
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
    let snap = |v: f32| (v * ppp).round() / ppp;
    // each line laid out twice (outline and fill colours), with recently arrived text faded
    let layout = |l: &DisplayLine, base: Color32| {
        let mut job = egui::text::LayoutJob::default();
        let segs = motion.lines.get(&l.index).map(|a| a.segs.as_slice()).unwrap_or(&[]);
        let mut cuts: Vec<(usize, f32)> = vec![(0, 1.0)];
        cuts.extend(segs.iter().filter(|s| s.0 < l.text.len()).map(|s| (s.0, smooth(s.1 / WORD_FADE_SECS))));
        for (k, &(start, a)) in cuts.iter().enumerate() {
            let end = cuts.get(k + 1).map(|c| c.0).unwrap_or(l.text.len());
            if end > start {
                let format = egui::text::TextFormat { font_id: font.clone(), color: fade(mix(style.key, base, a)), ..Default::default() };
                job.append(&l.text[start..end], 0.0, format);
            }
        }
        p.layout_job(job)
    };
    let galleys: Vec<_> = shown.iter().map(|l| (layout(l, Color32::BLACK), layout(l, Color32::WHITE))).collect();
    // A line is centred, and its box sized, on its visible width: a word fading in counts in
    // proportion to how far it has faded in, so the line slides over and the box grows with it.
    // When words are taken away the line glides back rather than jumping.
    let k = 1.0 - (-motion.dt / GLIDE_TAU_SECS).exp();
    let text_w = |t: &str| p.layout_no_wrap(t.to_string(), font.clone(), Color32::WHITE).size().x;
    // per line: the width it is centred on, and its box in layers (right edge measured from
    // the text's left edge, and how faded in), widest and faintest first
    let widths: Vec<(f32, Vec<(f32, f32)>)> = shown
        .iter()
        .zip(&galleys)
        .map(|(l, (_, g))| {
            let full = g.size().x;
            let Some(a) = motion.lines.get_mut(&l.index) else { return (full, vec![(full, 1.0)]) };
            let mut visible = full;
            let segs: Vec<(usize, f32)> = a.segs.iter().copied().filter(|s| s.0 < l.text.len()).collect();
            let mut layers = Vec::new();
            for (n, &(start, age)) in segs.iter().enumerate().rev() {
                let end = segs.get(n + 1).map(|s| s.0).unwrap_or(l.text.len());
                let seg_w = text_w(&l.text[..end]) - text_w(&l.text[..start]);
                let alpha = smooth(age / WORD_FADE_SECS);
                visible -= seg_w.max(0.0) * (1.0 - alpha);
                layers.push((text_w(l.text[..end].trim_end()), alpha));
            }
            let settled = segs.first().map_or(full, |s| text_w(l.text[..s.0].trim_end()));
            if settled > 0.0 {
                layers.push((settled, 1.0));
            }
            let w = match a.width {
                Some(w) if visible < w - 0.5 / ppp => {
                    motion.gliding = true;
                    w + (visible - w) * k
                }
                _ => visible,
            };
            a.width = Some(w);
            (w, layers)
        })
        .collect();
    let galleys: Vec<_> = galleys.into_iter().zip(widths).map(|((o, f), (w, layers))| (o, f, w, layers)).collect();
    let radius = style.box_radius / scale;
    let line_y = |i: usize| bottom - ((shown.len() - 1 - i) as f32 + 1.0) * lh + offset_lines * lh;
    if let Some(fill) = style.box_fill {
        // text band of one line: glyph height, centred in the line pitch
        let gh = galleys.first().map(|g| g.1.size().y).unwrap_or(lh).min(lh);
        let band = |y: f32| (y + (lh - gh) / 2.0, y + (lh + gh) / 2.0);
        if style.box_block {
            // fixed block for the settled lines; the outgoing line slides under the clip
            let n = shown.len() - extra;
            let gw = galleys[extra..].iter().map(|g| g.2).fold(0.0, f32::max);
            // words still fading in bring their own piece of box past the block's edge
            for (i, g) in galleys.iter().enumerate().skip(extra) {
                let (t, b) = band(line_y(i));
                let left = text_left(g.2, g.1.size().x);
                for &(right, a) in g.3.iter().filter(|l| l.1 < 1.0) {
                    let r = Rect::from_min_max(Pos2::new(left, t), Pos2::new(left + right, b)).expand2(pad + Vec2::splat(ol));
                    p.rect_filled(snap_rect(r, ppp), radius, fade(mix(style.key, fill, a)));
                }
            }
            if n > 0 && gw > 0.0 {
                let top = band(bottom - n as f32 * lh).0;
                let bot = band(bottom - lh).1;
                let x0 = if style.align_left { left + ol + pad.x } else { center_x - gw / 2.0 };
                let r = Rect::from_min_max(Pos2::new(x0, top), Pos2::new(x0 + gw, bot)).expand2(pad + Vec2::splat(ol));
                p.rect_filled(snap_rect(r, ppp), radius, fade(fill));
            }
        } else {
            for (i, g) in galleys.iter().enumerate() {
                if g.2 <= 0.0 {
                    continue;
                }
                let (t, b) = band(line_y(i));
                // each new word brings its own piece of box, fading in with it
                let left = text_left(g.2, g.1.size().x);
                for &(right, a) in &g.3 {
                    let r = Rect::from_min_max(Pos2::new(left, t), Pos2::new(left + right, b)).expand2(pad + Vec2::splat(ol));
                    p.rect_filled(snap_rect(r, ppp), radius, fade(mix(style.key, fill, a)));
                }
            }
        }
    }
    for (i, (outline, fill, gw, _)) in galleys.into_iter().enumerate() {
        let y = line_y(i);
        let gh = fill.size().y;
        let x = text_left(gw, fill.size().x);
        let pos = Pos2::new(snap(x), snap(y + (lh - gh) / 2.0));
        for o in &offsets {
            p.galley(pos + *o, outline.clone(), Color32::BLACK);
        }
        p.galley(pos, fill, Color32::WHITE);
    }
}

// ---------- fonts ----------

pub const INTER: &[u8] = include_bytes!("../assets/fonts/Inter-Variable.ttf");
pub const OXANIUM: &[u8] = include_bytes!("../assets/fonts/Oxanium-Variable.ttf");

/// Caption font families: variable files (any weight on the `wght` axis) are tried first,
/// then static files per weight. File names cover Windows and macOS.
pub struct Family {
    pub name: &'static str,
    pub variable: &'static [&'static str],
    pub statics: &'static [(u16, &'static [&'static str])],
}

pub const FAMILIES: &[Family] = &[
    Family { name: "Inter (built in)", variable: &[], statics: &[] },
    Family { name: "Oxanium (built in)", variable: &[], statics: &[] },
    Family {
        name: "Segoe UI",
        variable: &["SegUIVar.ttf"],
        statics: &[(300, &["segoeuil.ttf"]), (400, &["segoeui.ttf"]), (600, &["seguisb.ttf"]), (700, &["segoeuib.ttf"]), (900, &["seguibl.ttf"])],
    },
    Family { name: "Bahnschrift", variable: &["bahnschrift.ttf"], statics: &[] },
    Family { name: "San Francisco", variable: &["SFNS.ttf"], statics: &[] },
    Family {
        name: "Arial",
        variable: &[],
        statics: &[(400, &["arial.ttf", "Arial.ttf"]), (700, &["arialbd.ttf", "Arial Bold.ttf"]), (900, &["ariblk.ttf", "Arial Black.ttf"])],
    },
    Family { name: "Calibri", variable: &[], statics: &[(300, &["calibril.ttf"]), (400, &["calibri.ttf"]), (700, &["calibrib.ttf"])] },
    Family { name: "Verdana", variable: &[], statics: &[(400, &["verdana.ttf", "Verdana.ttf"]), (700, &["verdanab.ttf", "Verdana Bold.ttf"])] },
    Family { name: "Tahoma", variable: &[], statics: &[(400, &["tahoma.ttf", "Tahoma.ttf"]), (700, &["tahomabd.ttf", "Tahoma Bold.ttf"])] },
    Family { name: "Trebuchet MS", variable: &[], statics: &[(400, &["trebuc.ttf", "Trebuchet MS.ttf"]), (700, &["trebucbd.ttf", "Trebuchet MS Bold.ttf"])] },
];

/// Weights a font offers.
#[derive(Clone, Debug, PartialEq)]
pub enum Weights {
    /// Variable font: any weight in this range.
    Range(u16, u16),
    /// Static files at these weights.
    Steps(Vec<u16>),
}

impl Weights {
    pub fn nearest(&self, w: u16) -> u16 {
        match self {
            Weights::Range(a, b) => w.clamp(*a, *b),
            Weights::Steps(v) => v.iter().copied().min_by_key(|x| (*x as i32 - w as i32).abs()).unwrap_or(w),
        }
    }
}

pub fn weight_name(w: u16) -> &'static str {
    match w {
        0..=149 => "Thin",
        150..=249 => "Extra Light",
        250..=349 => "Light",
        350..=449 => "Regular",
        450..=549 => "Medium",
        550..=649 => "Semibold",
        650..=749 => "Bold",
        750..=849 => "Extra Bold",
        _ => "Black",
    }
}

fn font_dirs() -> Vec<std::path::PathBuf> {
    let mut v = Vec::new();
    if let Ok(w) = std::env::var("WINDIR") {
        v.push(std::path::PathBuf::from(w).join("Fonts"));
    }
    if let Ok(l) = std::env::var("LOCALAPPDATA") {
        v.push(std::path::PathBuf::from(l).join("Microsoft\\Windows\\Fonts"));
    }
    v.push(crate::config::data_dir().join("fonts"));
    v.push(crate::config::exe_dir().join("fonts"));
    v.push("/System/Library/Fonts".into());
    v.push("/System/Library/Fonts/Supplemental".into());
    v.push("/Library/Fonts".into());
    v
}

fn find_file(names: &[&str]) -> Option<std::path::PathBuf> {
    font_dirs().into_iter().flat_map(|d| names.iter().map(move |n| d.join(n))).find(|p| p.is_file())
}

fn wght_axis(bytes: &[u8]) -> Option<(u16, u16)> {
    let fd = egui::FontData::from_owned(bytes.to_vec());
    fd.variation_axes().into_iter().find(|a| a.tag == egui::epaint::text::Tag::new(b"wght")).map(|a| (a.range.min.round() as u16, a.range.max.round() as u16))
}

/// A resolved caption font: bytes, where they came from, and the weight axis value to apply.
pub struct Resolved {
    pub source: String,
    pub bytes: std::borrow::Cow<'static, [u8]>,
    pub wght: Option<f32>,
}

/// Weights available for a family (or a font file path) on this machine; None if not installed.
pub fn family_weights(name: &str) -> Option<Weights> {
    match name {
        "Inter (built in)" => return Some(Weights::Range(100, 900)),
        "Oxanium (built in)" => return Some(Weights::Range(200, 800)),
        _ => {}
    }
    if let Some(f) = FAMILIES.iter().find(|f| f.name.eq_ignore_ascii_case(name)) {
        if let Some(p) = find_file(f.variable) {
            if let Some((a, b)) = std::fs::read(p).ok().as_deref().and_then(wght_axis) {
                return Some(Weights::Range(a.max(100), b.min(950)));
            }
        }
        let steps: Vec<u16> = f.statics.iter().filter(|(_, n)| find_file(n).is_some()).map(|(w, _)| *w).collect();
        return (!steps.is_empty()).then_some(Weights::Steps(steps));
    }
    let bytes = std::fs::read(font_path(name)?).ok()?;
    Some(match wght_axis(&bytes) {
        Some((a, b)) => Weights::Range(a.max(100), b.min(950)),
        None => Weights::Steps(vec![]),
    })
}

fn font_path(key: &str) -> Option<std::path::PathBuf> {
    let p = std::path::Path::new(key);
    p.extension()?;
    let pb = if p.is_absolute() { p.to_path_buf() } else { crate::config::data_dir().join(p) };
    pb.is_file().then_some(pb)
}

/// Load the caption font for a family (or file path) at a weight.
pub fn resolve_font(name: &str, weight: u16) -> Option<Resolved> {
    let w = weight as f32;
    match name {
        "Inter (built in)" => return Some(Resolved { source: name.into(), bytes: INTER.into(), wght: Some(w.clamp(100.0, 900.0)) }),
        "Oxanium (built in)" => return Some(Resolved { source: name.into(), bytes: OXANIUM.into(), wght: Some(w.clamp(200.0, 800.0)) }),
        _ => {}
    }
    let load = |p: std::path::PathBuf| std::fs::read(&p).ok().map(|b| (p.display().to_string(), b));
    if let Some(f) = FAMILIES.iter().find(|f| f.name.eq_ignore_ascii_case(name)) {
        if let Some((src, b)) = find_file(f.variable).and_then(load) {
            if let Some((a, z)) = wght_axis(&b) {
                return Some(Resolved { source: src, bytes: b.into(), wght: Some(w.clamp(a as f32, z as f32)) });
            }
        }
        let best = f.statics.iter().filter(|(_, n)| find_file(n).is_some()).min_by_key(|(sw, _)| (*sw as i32 - weight as i32).abs())?;
        let (src, b) = find_file(best.1).and_then(load)?;
        return Some(Resolved { source: src, bytes: b.into(), wght: None });
    }
    let (src, b) = font_path(name).and_then(load)?;
    let wght = wght_axis(&b).map(|(a, z)| w.clamp(a as f32, z as f32));
    Some(Resolved { source: src, bytes: b.into(), wght })
}

fn with_wght(bytes: std::borrow::Cow<'static, [u8]>, wght: Option<f32>) -> egui::FontData {
    let fd = match bytes {
        std::borrow::Cow::Borrowed(b) => egui::FontData::from_static(b),
        std::borrow::Cow::Owned(v) => egui::FontData::from_owned(v),
    };
    match wght {
        Some(w) => fd.tweak(egui::FontTweak { coords: egui::epaint::text::VariationCoords::new([("wght", w)]), ..Default::default() }),
        None => fd,
    }
}

pub fn install_fonts(ctx: &egui::Context, name: &str, weight: u16) {
    let mut defs = crate::theme::font_definitions();
    let mut family = Vec::new();
    match resolve_font(name, weight) {
        Some(r) => {
            tracing::info!("caption font: {} weight {:?}", r.source, r.wght);
            defs.font_data.insert("caption_font".into(), std::sync::Arc::new(with_wght(r.bytes, r.wght)));
            family.push("caption_font".to_string());
        }
        None => tracing::warn!("caption font '{name}' not found; using built-in Inter"),
    }
    // Inter at the same weight as fallback, so a missing glyph or font never shows as a box
    defs.font_data.insert("caption_fallback".into(), std::sync::Arc::new(with_wght(INTER.into(), Some(weight.clamp(100, 900) as f32))));
    family.push("caption_fallback".into());
    if let Some(fallback) = defs.families.get(&FontFamily::Proportional).cloned() {
        family.extend(fallback.into_iter().filter(|f| f != "inter400"));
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
    fn late_punctuation_glues_to_previous_utterance() {
        let mut c = CaptionModel::default();
        c.apply(&Final { utt: 1, text: "stand before you today".into() }, &m, 2000.0);
        c.apply(&Partial { utt: 2, text: ". Today you".into() }, &m, 2000.0);
        let shown: Vec<String> = c.display_lines(&m, 2000.0).into_iter().map(|l| l.text).collect();
        assert_eq!(shown, vec!["stand before you today. Today you"]);
        c.apply(&Final { utt: 2, text: ". Today you leave".into() }, &m, 2000.0);
        let shown: Vec<String> = c.display_lines(&m, 2000.0).into_iter().map(|l| l.text).collect();
        assert_eq!(shown, vec!["stand before you today. Today you leave"]);
    }

    #[test]
    fn final_that_disagrees_replaces_its_utterance_only() {
        let mut c = CaptionModel::default();
        c.apply(&Final { utt: 1, text: "Hello there.".into() }, &m, 2000.0);
        for t in ["we are gathered", "we are gathered hear", "we are gathered hear to"] {
            c.apply(&Partial { utt: 2, text: t.into() }, &m, 2000.0);
        }
        c.apply(&Final { utt: 2, text: "We are gathered here today.".into() }, &m, 2000.0);
        let shown: Vec<String> = c.display_lines(&m, 2000.0).into_iter().map(|l| l.text).collect();
        assert_eq!(shown, vec!["Hello there. We are gathered here today."]);
    }

    #[test]
    fn box_mixes_with_key_green() {
        const G: [u8; 3] = [0, 255, 0];
        assert_eq!(over_key([0, 0, 0], 1.0, G), Color32::from_rgb(0, 0, 0));
        assert_eq!(over_key([0, 0, 0], 0.6, G), Color32::from_rgb(0, 102, 0));
        assert_eq!(over_key([20, 50, 150], 0.5, G), Color32::from_rgb(10, 153, 75));
        let mut cfg = crate::config::Config::default();
        cfg.captions.box_color = [10, 240, 30];
        assert_eq!(cfg.clone().sanitized().captions.box_color, [10, 30, 30]);
        // blue key: a blue-heavy box is toned down instead, green is fine
        cfg.captions.key_color = [0, 0, 255];
        cfg.captions.box_color = [20, 50, 200];
        assert_eq!(cfg.clone().sanitized().captions.box_color, [20, 50, 50]);
        cfg.captions.key_color = [0, 0, 0];
        cfg.captions.box_color = [10, 240, 30];
        assert_eq!(cfg.sanitized().captions.box_color, [10, 240, 30]);
    }

    fn dl(i: u64, t: &str) -> DisplayLine {
        DisplayLine { index: i, text: t.into() }
    }

    /// Redraw continuously for `ms`, about 60 frames a second, as the app does while animating.
    fn frames(m: &mut Motion, lines: &[DisplayLine], ms: u64) {
        let end = Instant::now() + std::time::Duration::from_millis(ms);
        while Instant::now() < end {
            std::thread::sleep(std::time::Duration::from_millis(16));
            m.update(lines, 200, true);
        }
    }

    #[test]
    fn numbers_lock_only_when_complete() {
        let mut c = CaptionModel::default();
        let p = |t: &str| Partial { utt: 0, text: t.into() };
        let steps = [
            "we had twenty",
            "we had twenty",
            "we had twenty thousand",
            "we had twenty thousand",
            "we had twenty thousand people",
            "we had twenty thousand people",
            "we had twenty thousand people here in two thousand and",
            "we had twenty thousand people here in two thousand and",
            "we had twenty thousand people here in two thousand and twenty six",
            "we had twenty thousand people here in two thousand and twenty six",
        ];
        let mut seen = Vec::new();
        for t in steps {
            c.apply(&p(t), &m, 5000.0);
            seen.push(texts(&c).join(" "));
        }
        for s in &seen {
            assert!(!s.contains("20 1,000") && !s.contains("2,000 and 26") && !s.contains("2,000 and twenty"), "broken number on screen: {s}");
        }
        assert_eq!(seen[2], "we had 20,000");
        assert_eq!(seen.last().unwrap(), "we had 20,000 people here in 2026");
        c.apply(&Final { utt: 0, text: "We had 20,000 people here in 2026.".into() }, &m, 5000.0);
        assert!(texts(&c).join(" ").ends_with("in 2026."), "{:?}", texts(&c));
    }

    #[test]
    fn new_sentence_starts_with_a_capital() {
        assert!(ends_sentence("proud.") && ends_sentence("ready?") && ends_sentence("now!\"") && ends_sentence("2026."));
        assert!(!ends_sentence("e.g.") && !ends_sentence("well,") && !ends_sentence("wait…") && !ends_sentence("."));
        assert_eq!(sentence_case("proud. today. you leave", false), "proud. Today. You leave");
        assert_eq!(sentence_case("today we begin", true), "Today we begin");
        assert_eq!(sentence_case("e.g. this one", false), "e.g. this one");
        assert_eq!(capitalise("éclair"), "Éclair");
        assert_eq!(capitalise("iPhone"), "iPhone");
    }

    #[test]
    fn capital_after_late_full_stop_in_captions() {
        let mut c = CaptionModel::default();
        c.apply(&CaptionEvent::Final { utt: 1, text: "you should be proud".into() }, &m, 5000.0);
        // the full stop arrives at the head of the next utterance, then lower-case words
        c.apply(&CaptionEvent::Partial { utt: 2, text: ". today you".into() }, &m, 5000.0);
        assert_eq!(texts(&c).join(" "), "you should be proud. Today you");
        c.apply(&CaptionEvent::Final { utt: 2, text: ". today you leave. with knowledge".into() }, &m, 5000.0);
        assert_eq!(texts(&c).join(" "), "you should be proud. Today you leave. With knowledge");
    }

    #[test]
    fn new_words_fade_in_and_settle() {
        let mut m = Motion::default();
        m.update(&[dl(0, "Good afternoon")], 200, true);
        m.update(&[dl(0, "Good afternoon everyone")], 200, true);
        // only the new word is fading, from where the old text ended
        assert_eq!(m.lines[&0].segs.iter().map(|s| s.0).collect::<Vec<_>>(), vec![0, 14]);
        assert!(m.animating());
        frames(&mut m, &[dl(0, "Good afternoon everyone")], 250);
        assert!(m.lines[&0].segs.is_empty());
    }

    #[test]
    fn revised_word_fades_from_where_it_changed() {
        let mut m = Motion::default();
        m.update(&[dl(0, "the gradu")], 200, true);
        frames(&mut m, &[dl(0, "the gradu")], 250);
        m.update(&[dl(0, "the graduates")], 200, true);
        assert_eq!(m.lines[&0].segs.iter().map(|s| s.0).collect::<Vec<_>>(), vec![9]);
        assert_eq!(common_prefix("café au", "café noir"), "café ".len());
    }

    #[test]
    fn clear_fades_out_then_new_speech_replaces_it() {
        let mut m = Motion::default();
        m.update(&[dl(0, "Thank you")], 200, true);
        m.update(&[], 200, true);
        assert!(m.ghost.is_some() && m.animating());
        m.update(&[dl(2, "Next")], 200, true);
        assert!(m.ghost.is_none());
        frames(&mut m, &[], 400);
        assert!(m.ghost.is_none() && !m.animating());
    }

    #[test]
    fn animations_start_after_an_idle_pause() {
        let pause = || std::thread::sleep(std::time::Duration::from_millis(300));
        // the app redraws slowly while nothing moves; a clear then must still fade, not cut
        let mut m = Motion::default();
        frames(&mut m, &[dl(0, "Thank you.")], 250);
        assert!(!m.animating());
        pause();
        m.update(&[], 200, true);
        assert!(m.ghost.as_ref().is_some_and(|g| g.1 > 0.99), "fade-out skipped");
        // and a roll-up after a pause slides rather than jumping
        let mut m = Motion::default();
        frames(&mut m, &[dl(0, "one"), dl(1, "two")], 600);
        assert!(!m.animating());
        pause();
        m.update(&[dl(1, "two"), dl(2, "three")], 200, true);
        assert!(m.offset > 0.9, "roll-up skipped: {}", m.offset);
    }

    #[test]
    fn test_pattern_is_drawn_still() {
        let mut m = Motion::default();
        m.update(&[dl(0, "Thank you")], 200, true);
        m.update(&[dl(0, "pattern")], 200, false);
        assert!(!m.animating());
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
        r.step(Some(l[l.len() - 2].index), 200, 0.0);
        assert!(r.step(Some(l.last().unwrap().index), 200, 0.016) > 0.5);
    }
}
