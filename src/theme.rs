//! Event Engineering design system for egui: tokens, embedded brand fonts, Lucide icons, small widgets.

use egui::{Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Painter, Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, TextStyle, Ui, Vec2};
use std::sync::Arc;

/// The logo's red. Hard-coded on purpose: the mark is never recoloured.
pub const HOUSE_RED: Color32 = Color32::from_rgb(0xC2, 0x27, 0x2D);
/// Brand control height (design system) and the taller transport buttons.
pub const CONTROL_H: f32 = 36.0;
pub const TRANSPORT_H: f32 = 40.0;

pub const TAGLINE: &str = "Subtitles that do as they're told";

pub const HEADING: &str = "heading";
pub const MEDIUM: &str = "medium";
pub const SEMIBOLD: &str = "semibold";

/// Lucide icon codepoints (subset embedded in assets/fonts/lucide-subset.ttf).
#[allow(dead_code)]
pub mod icon {
    pub const PLAY: &str = "\u{e13c}";
    pub const STOP: &str = "\u{e167}";
    pub const FREEZE: &str = "\u{e165}";
    pub const CLEAR: &str = "\u{e28f}";
    pub const EYE: &str = "\u{e0ba}";
    pub const EYE_OFF: &str = "\u{e0bb}";
    pub const GRID: &str = "\u{e0e9}";
    pub const MIC: &str = "\u{e118}";
    pub const MONITOR: &str = "\u{e11d}";
    pub const MONITOR_OFF: &str = "\u{e1dc}";
    pub const CPU: &str = "\u{e0a9}";
    pub const TYPE: &str = "\u{e198}";
    pub const BOX: &str = "\u{e1cb}";
    pub const SAVE: &str = "\u{e14d}";
    pub const REFRESH: &str = "\u{e145}";
    pub const CAPTIONS: &str = "\u{e3a4}";
    pub const CAPTIONS_OFF: &str = "\u{e5c1}";
    pub const CIRCLE: &str = "\u{e076}";
    pub const ALERT: &str = "\u{e193}";
    pub const AUDIO: &str = "\u{e55a}";
    pub const SUN: &str = "\u{e178}";
    pub const MOON: &str = "\u{e11e}";
    pub const SYSTEM: &str = "\u{e2b2}";
    pub const SCAN: &str = "\u{e257}";
    pub const ACTIVITY: &str = "\u{e038}";
    pub const CHECK: &str = "\u{e06c}";
    pub const X: &str = "\u{e1b2}";
    pub const ZAP: &str = "\u{e1b4}";
    pub const SETTINGS: &str = "\u{e154}";
    pub const PANEL_CLOSE: &str = "\u{e432}";
    pub const PANEL_OPEN: &str = "\u{e434}";
    pub const REMOTE: &str = "\u{e404}";
    pub const SLIDERS: &str = "\u{e29a}";
    pub const GAUGE: &str = "\u{e1bf}";
    pub const COMMAND: &str = "\u{e09a}";
    pub const LOCK: &str = "\u{e10b}";
    pub const UNLOCK: &str = "\u{e10c}";
    pub const JUMP_DOWN: &str = "\u{e455}";
    pub const INFO: &str = "\u{e0f9}";
}

/// Semantic colour tokens (design.eventdev.net → Colour).
#[derive(Clone, Copy)]
pub struct Tokens {
    pub bg: Color32,
    pub surface: Color32,
    pub raised: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub border: Color32,
    pub control: Color32,
    pub primary: Color32,
    pub primary_hover: Color32,
    pub on_primary: Color32,
    pub primary_icon: Color32,
    pub accent: Color32,
    pub accent_text: Color32,
    pub divider: Color32,
    pub danger: Color32,
    pub danger_bg: Color32,
    pub warning: Color32,
    pub warning_bg: Color32,
    pub success: Color32,
    pub success_bg: Color32,
}

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub fn tokens(dark: bool) -> Tokens {
    if dark {
        Tokens {
            bg: hex(0x0A0A0A),
            surface: hex(0x141414),
            raised: hex(0x1D1E1F),
            text: hex(0xF2F3F5),
            muted: hex(0xA3A6AD),
            border: hex(0x303133),
            control: hex(0x6B6E74),
            primary: hex(0xF2F3F5),
            primary_hover: hex(0xFFFFFF),
            on_primary: hex(0x141414),
            primary_icon: hex(0xC2272D),
            accent: hex(0xC2272D),
            accent_text: hex(0xFF5A5F),
            divider: Color32::from_rgba_unmultiplied(0xFF, 0x5A, 0x5F, 89),
            danger: hex(0xFF5A5F),
            danger_bg: hex(0x3A1416),
            warning: hex(0xE6A23C),
            warning_bg: hex(0x33250E),
            success: hex(0x74C94A),
            success_bg: hex(0x16291A),
        }
    } else {
        Tokens {
            bg: hex(0xF2F3F5),
            surface: hex(0xFFFFFF),
            raised: hex(0xF7F8FA),
            text: hex(0x303133),
            muted: hex(0x62656B),
            border: hex(0xDCDFE6),
            control: hex(0x868A91),
            primary: hex(0x303133),
            primary_hover: hex(0x1D1E1F),
            on_primary: hex(0xFFFFFF),
            primary_icon: hex(0xFF5A5F),
            accent: hex(0xC2272D),
            accent_text: hex(0xC2272D),
            divider: Color32::from_rgba_unmultiplied(0xC2, 0x27, 0x2D, 89),
            danger: hex(0xC2272D),
            danger_bg: hex(0xFDECEC),
            warning: hex(0x8A5A00),
            warning_bg: hex(0xFDF3E2),
            success: hex(0x2E7339),
            success_bg: hex(0xE8F4E4),
        }
    }
}

pub fn t(ui: &Ui) -> Tokens {
    tokens(ui.visuals().dark_mode)
}

/// Brand fonts (embedded, so it works offline) with egui's defaults as fallback.
pub fn font_definitions() -> FontDefinitions {
    let mut defs = FontDefinitions::default();
    let add = |defs: &mut FontDefinitions, k: &str, b: &'static [u8], w: f32| {
        let tweak = egui::FontTweak { coords: egui::epaint::text::VariationCoords::new([("wght", w)]), ..Default::default() };
        defs.font_data.insert(k.into(), Arc::new(FontData::from_static(b).tweak(tweak)));
    };
    // one variable file per family, pinned to a weight per use
    let inter = crate::captions::INTER;
    add(&mut defs, "inter400", inter, 400.0);
    add(&mut defs, "inter500", inter, 500.0);
    add(&mut defs, "inter600", inter, 600.0);
    add(&mut defs, "oxanium700", crate::captions::OXANIUM, 700.0);
    defs.font_data.insert("lucide".into(), Arc::new(FontData::from_static(include_bytes!("../assets/fonts/lucide-subset.ttf"))));
    let fallback = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let chain = |first: &[&str]| -> Vec<String> {
        let mut v: Vec<String> = first.iter().map(|s| s.to_string()).collect();
        v.push("lucide".into());
        v.extend(fallback.iter().cloned());
        v
    };
    defs.families.insert(FontFamily::Proportional, chain(&["inter400"]));
    defs.families.insert(FontFamily::Name(MEDIUM.into()), chain(&["inter500"]));
    defs.families.insert(FontFamily::Name(SEMIBOLD.into()), chain(&["inter600"]));
    defs.families.insert(FontFamily::Name(HEADING.into()), chain(&["oxanium700", "inter600"]));
    defs
}

pub fn heading_font(px: f32) -> FontId {
    FontId::new(px, FontFamily::Name(HEADING.into()))
}

pub fn medium_font(px: f32) -> FontId {
    FontId::new(px, FontFamily::Name(MEDIUM.into()))
}

/// Apply tokens, type scale and spacing to both light and dark styles.
pub fn apply_style(ctx: &egui::Context) {
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        let k = tokens(theme == egui::Theme::Dark);
        ctx.style_mut_of(theme, |s| {
            s.text_styles = [
                (TextStyle::Small, FontId::proportional(13.0)),
                (TextStyle::Body, FontId::proportional(15.0)),
                (TextStyle::Button, medium_font(15.0)),
                (TextStyle::Heading, heading_font(20.0)),
                (TextStyle::Monospace, FontId::monospace(14.0)),
            ]
            .into();
            let sp = &mut s.spacing;
            sp.item_spacing = Vec2::new(8.0, 8.0);
            sp.button_padding = Vec2::new(12.0, 6.0);
            sp.interact_size = Vec2::new(36.0, 32.0);
            sp.slider_width = 170.0;
            sp.combo_width = 220.0;
            let v = &mut s.visuals;
            v.dark_mode = theme == egui::Theme::Dark;
            v.panel_fill = k.surface;
            v.window_fill = k.surface;
            v.window_stroke = Stroke::new(1.0, k.border);
            v.window_corner_radius = CornerRadius::same(10);
            v.menu_corner_radius = CornerRadius::same(6);
            v.extreme_bg_color = k.bg;
            v.faint_bg_color = k.raised;
            v.hyperlink_color = k.accent_text;
            v.warn_fg_color = k.warning;
            v.error_fg_color = k.danger;
            v.override_text_color = None;
            v.slider_trailing_fill = true;
            // text selection and slider fill: house red at 35%, text stays readable on top
            v.selection.bg_fill = k.accent.gamma_multiply(0.45);
            v.selection.stroke = Stroke::new(1.0, k.text);
            v.text_cursor.stroke = Stroke::new(2.0, k.accent_text);
            let r = CornerRadius::same(6);
            let w = &mut v.widgets;
            w.noninteractive.bg_fill = k.surface;
            w.noninteractive.weak_bg_fill = k.surface;
            w.noninteractive.bg_stroke = Stroke::new(1.0, k.border);
            w.noninteractive.fg_stroke = Stroke::new(1.0, k.text);
            w.noninteractive.corner_radius = r;
            for (wv, fill, edge) in [(&mut w.inactive, k.surface, k.control), (&mut w.hovered, k.raised, k.text), (&mut w.active, k.raised, k.text), (&mut w.open, k.raised, k.control)] {
                wv.bg_fill = fill;
                wv.weak_bg_fill = fill;
                wv.bg_stroke = Stroke::new(1.0, edge);
                wv.fg_stroke = Stroke::new(1.5, k.text);
                wv.corner_radius = r;
                wv.expansion = 0.0;
            }
        });
    }
}

// ---------- widgets ----------

/// Subordinate logo (assets/logo/make_logo.py, same geometry): the EE four-square mark on a dark
/// tile, its bottom row turned into two subtitle lines and one square dimmed.
pub fn logo(p: &Painter, rect: Rect) {
    let s = rect.width().min(rect.height());
    let o = rect.min;
    p.rect(Rect::from_min_size(o, Vec2::splat(s)), s * 0.225, hex(0x141414), Stroke::new((s / 170.0).max(1.0), hex(0x303133)), StrokeKind::Inside);
    let c = s * 0.63;
    let sq = c * 47.95 / 103.71;
    let gap = c - 2.0 * sq;
    let x = o.x + (s - c) / 2.0;
    let y = o.y + (s - c) / 2.0;
    let bar = (sq - gap) / 2.0;
    let r = |x0: f32, y0: f32, x1: f32, y1: f32, col: Color32| p.rect_filled(Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1)), 0.0, col);
    r(x, y, x + sq, y + sq, HOUSE_RED);
    r(x + sq + gap, y, x + c, y + sq, hex(0x3A3C40));
    r(x, y + sq + gap, x + c, y + sq + gap + bar, hex(0xF2F3F5));
    r(x, y + sq + 2.0 * gap + bar, x + c * 0.66, y + c, hex(0xF2F3F5));
}

/// Window/taskbar icon (256 px RGBA, generated with the logo).
pub fn window_icon() -> egui::IconData {
    egui::IconData { rgba: include_bytes!("../assets/logo/subordinate-256.rgba").to_vec(), width: 256, height: 256 }
}


#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Secondary,
    Primary,
    /// A latched state that is engaged (Freeze on, Blank on): raised fill, red edge and icon.
    Latched,
}

/// Focus ring shared by all custom widgets.
pub fn focus_ring(ui: &Ui, resp: &Response, rect: Rect, radius: f32) {
    if resp.has_focus() {
        ui.painter().rect_stroke(rect.expand(2.0), radius + 2.0, Stroke::new(2.0, t(ui).accent_text), StrokeKind::Outside);
    }
}

pub struct Btn<'a> {
    pub kind: Kind,
    pub icon: &'a str,
    pub label: &'a str,
    /// Key hint chip; `None` hides it.
    pub key: Option<KeyHint>,
    pub min_width: f32,
    pub height: f32,
    /// Needs holding this long to fire (a progress fill shows); 0 fires on click.
    pub hold_secs: f32,
    /// Small corner badge drawn over the button (doesn't change its size).
    pub badge: Option<String>,
}

/// Hotkey hint: F-key on Windows, ⌘+digit on macOS.
#[derive(Clone, Copy)]
pub struct KeyHint {
    pub f: u8,
    pub n: u8,
}

impl KeyHint {
    pub fn text(self) -> String {
        if cfg!(target_os = "macos") {
            format!("{}{}", icon::COMMAND, self.n)
        } else {
            format!("F{}", self.f)
        }
    }
}

impl<'a> Btn<'a> {
    pub fn new(kind: Kind, icon: &'a str, label: &'a str) -> Self {
        Self { kind, icon, label, key: None, min_width: 0.0, height: CONTROL_H, hold_secs: 0.0, badge: None }
    }
    pub fn width(mut self, w: f32) -> Self {
        self.min_width = w;
        self
    }
    pub fn height(mut self, h: f32) -> Self {
        self.height = h;
        self
    }
    pub fn badge(mut self, b: Option<String>) -> Self {
        self.badge = b;
        self
    }
    pub fn hold(mut self, secs: f32) -> Self {
        self.hold_secs = secs;
        self
    }

    /// Width this button will take, without drawing it.
    pub fn natural_width(&self, ui: &Ui) -> f32 {
        let gi = ui.painter().layout_no_wrap(self.icon.to_string(), FontId::proportional(16.0), Color32::WHITE).size().x;
        let gl = ui.painter().layout_no_wrap(self.label.to_string(), medium_font(14.0), Color32::WHITE).size().x;
        let gk = self.key.map(|h| ui.painter().layout_no_wrap(h.text(), FontId::proportional(12.0), Color32::WHITE).size().x + 18.0).unwrap_or(0.0);
        let gap = if self.label.is_empty() { 0.0 } else { 8.0 };
        (24.0 + gi + gap + gl + gk).max(self.min_width)
    }

    /// Returns the response and whether the action fired (click, or a completed hold).
    pub fn show(self, ui: &mut Ui) -> (Response, bool) {
        let k = t(ui);
        let (fill, fg, icon_col, edge, edge_w) = match self.kind {
            Kind::Secondary => (k.surface, k.text, k.text, k.control, 1.0),
            Kind::Primary => (k.primary, k.on_primary, k.primary_icon, k.primary, 1.0),
            Kind::Latched => (k.raised, k.text, k.accent_text, k.accent_text, 2.0),
        };
        let font = medium_font(14.0);
        let gi = ui.painter().layout_no_wrap(self.icon.to_string(), FontId::proportional(16.0), icon_col);
        let gl = ui.painter().layout_no_wrap(self.label.to_string(), font, fg);
        let gk = self.key.map(|h| ui.painter().layout_no_wrap(h.text(), FontId::proportional(12.0), fg.gamma_multiply(0.65)));
        let pad = 12.0;
        let gap = if self.label.is_empty() { 0.0 } else { 8.0 };
        let content = gi.size().x + gap + gl.size().x + gk.as_ref().map(|g| 10.0 + g.size().x + 8.0).unwrap_or(0.0);
        let w = (pad * 2.0 + content).max(self.min_width);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, self.height), Sense::click_and_drag());
        let mut fired = false;
        let mut progress = 0.0;
        if self.hold_secs > 0.0 {
            let id = resp.id.with("hold");
            let now = ui.input(|i| i.time);
            if resp.is_pointer_button_down_on() {
                let start = ui.data_mut(|d| *d.get_temp_mut_or_insert_with(id, || now));
                progress = ((now - start) as f32 / self.hold_secs).min(1.0);
                if progress >= 1.0 && !ui.data(|d| d.get_temp::<bool>(id.with("done")).unwrap_or(false)) {
                    fired = true;
                    ui.data_mut(|d| d.insert_temp(id.with("done"), true));
                }
                ui.ctx().request_repaint();
            } else {
                ui.data_mut(|d| {
                    d.remove::<f64>(id);
                    d.remove::<bool>(id.with("done"));
                });
            }
        } else {
            fired = resp.clicked();
        }
        if ui.is_rect_visible(rect) {
            let hovered = resp.hovered();
            let fill = match self.kind {
                Kind::Secondary if hovered => k.raised,
                Kind::Primary if hovered => k.primary_hover,
                _ => fill,
            };
            let edge = if hovered && matches!(self.kind, Kind::Secondary) { k.text } else { edge };
            let p = ui.painter();
            p.rect(rect, 6.0, fill, Stroke::new(edge_w, edge), StrokeKind::Inside);
            if progress > 0.0 {
                let r = Rect::from_min_size(rect.min, Vec2::new(rect.width() * progress, rect.height()));
                p.rect_filled(r.shrink(2.0), 4.0, k.accent.gamma_multiply(0.55));
            }
            let cy = rect.center().y;
            let mut x = rect.center().x - content / 2.0;
            p.galley(Pos2::new(x, cy - gi.size().y / 2.0), gi.clone(), icon_col);
            x += gi.size().x + 8.0;
            p.galley(Pos2::new(x, cy - gl.size().y / 2.0), gl.clone(), fg);
            x += gl.size().x + 10.0;
            if let Some(g) = gk {
                let chip = Rect::from_min_size(Pos2::new(x, cy - g.size().y / 2.0 - 2.0), g.size() + Vec2::new(8.0, 4.0));
                p.rect_stroke(chip, 4.0, Stroke::new(1.0, fg.gamma_multiply(0.35)), StrokeKind::Inside);
                p.galley(chip.min + Vec2::new(4.0, 2.0), g, fg);
            }
        }
        if let Some(b) = &self.badge {
            let g = ui.painter().layout_no_wrap(b.clone(), FontId::new(11.0, FontFamily::Name(SEMIBOLD.into())), k.on_primary);
            let size = Vec2::new(g.size().x + 8.0, g.size().y + 2.0);
            let r = Rect::from_center_size(Pos2::new(rect.right() - size.x / 2.0 - 2.0, rect.top()), size);
            ui.layer_painter(egui::LayerId::new(egui::Order::Foreground, resp.id.with("badge"))).rect_filled(r, size.y / 2.0, k.primary);
            ui.layer_painter(egui::LayerId::new(egui::Order::Foreground, resp.id.with("badge"))).galley(r.min + Vec2::new(4.0, 1.0), g, k.on_primary);
        }
        focus_ring(ui, &resp, rect, 6.0);
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        (resp, fired)
    }
}

/// Button with a leading Lucide icon and a Title Case label.
pub fn button(ui: &mut Ui, kind: Kind, ic: &str, label: &str) -> Response {
    Btn::new(kind, ic, label).show(ui).0
}

/// Toggle switch row: label left, switch right (on = house red).
pub fn toggle(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let k = t(ui);
    let width = ui.available_width();
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(width, CONTROL_H), Sense::click());
    if resp.clicked() && ui.is_enabled() {
        *on = !*on;
        resp.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let enabled = ui.is_enabled();
        let a = if enabled { 1.0 } else { 0.45 };
        let p = ui.painter();
        p.text(Pos2::new(rect.left(), rect.center().y), Align2::LEFT_CENTER, label, FontId::proportional(14.0), k.text.gamma_multiply(a));
        let track = Rect::from_center_size(Pos2::new(rect.right() - 19.0, rect.center().y), Vec2::new(36.0, 20.0));
        let tval = ui.ctx().animate_bool_with_time(resp.id, *on, 0.15);
        let fill = if *on { if resp.hovered() { hex(0xA82127) } else { k.accent } } else { k.surface };
        let edge = if *on { fill } else if resp.hovered() { k.text } else { k.control };
        p.rect(track, 10.0, fill.gamma_multiply(a), Stroke::new(1.0, edge.gamma_multiply(a)), StrokeKind::Inside);
        let x = egui::lerp(track.left() + 10.0..=track.right() - 10.0, tval);
        p.circle_filled(Pos2::new(x, track.center().y), 7.0, if *on { Color32::WHITE } else { k.control }.gamma_multiply(a));
        focus_ring(ui, &resp, track, 10.0);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Segmented control (button group): one option chosen.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) -> bool {
    let k = t(ui);
    let font = medium_font(14.0);
    let mut changed = false;
    let galleys: Vec<_> = options.iter().map(|(_, l)| ui.painter().layout_no_wrap(l.to_string(), font.clone(), k.text)).collect();
    // padding shrinks (down to 6 px a side) so the control fits the space it's given
    let text_w: f32 = galleys.iter().map(|g| g.size().x).sum();
    let pad = ((ui.available_width() - text_w) / galleys.len().max(1) as f32).clamp(12.0, 24.0);
    let w: f32 = text_w + pad * galleys.len() as f32;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, CONTROL_H), Sense::hover());
    let mut x = rect.left();
    ui.painter().rect(rect, 6.0, k.surface, Stroke::new(1.0, k.control), StrokeKind::Inside);
    for (i, ((v, _), g)) in options.iter().zip(galleys).enumerate() {
        let seg = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(g.size().x + pad, rect.height()));
        x += seg.width();
        let resp = ui.interact(seg, ui.scope_id().with(("seg", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let chosen = *value == *v;
        if resp.clicked() && !chosen {
            *value = *v;
            changed = true;
        }
        let p = ui.painter();
        if chosen {
            p.rect_filled(seg.shrink(1.0), 5.0, k.primary);
        } else if resp.hovered() {
            p.rect_filled(seg.shrink(1.0), 5.0, k.raised);
        }
        let col = if chosen { k.on_primary } else { k.text };
        p.galley_with_override_text_color(seg.center() - g.size() / 2.0, g, col);
        focus_ring(ui, &resp, seg, 5.0);
    }
    changed
}

/// Labelled divider: small uppercase muted label and a 1px rule in red at 35%.
pub fn divider(ui: &mut Ui, label: &str) {
    let k = t(ui);
    ui.add_space(6.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 16.0), Sense::hover());
    let g = ui.painter().layout_no_wrap(label.to_uppercase(), FontId::new(12.5, FontFamily::Name(SEMIBOLD.into())), k.muted);
    let y = rect.center().y;
    ui.painter().galley(Pos2::new(rect.left(), y - g.size().y / 2.0), g.clone(), k.muted);
    ui.painter().line_segment([Pos2::new(rect.left() + g.size().x + 8.0, y), Pos2::new(rect.right(), y)], Stroke::new(1.0, k.divider));
    ui.add_space(2.0);
}

/// Tab strip across the top of a panel: icon over label, equal widths, red icon and underline when chosen.
pub fn tabs<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, items: &[(T, &str, &str)]) {
    let k = t(ui);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 50.0), Sense::hover());
    let w = rect.width() / items.len().max(1) as f32;
    for (i, (v, ic, label)) in items.iter().enumerate() {
        let r = Rect::from_min_size(Pos2::new(rect.left() + w * i as f32, rect.top()), Vec2::new(w, rect.height()));
        let resp = ui.interact(r, ui.scope_id().with(("tab", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.clicked() {
            *value = *v;
        }
        let chosen = *value == *v;
        let p = ui.painter();
        if chosen || resp.hovered() {
            p.rect_filled(r.shrink2(Vec2::new(2.0, 0.0)), 6.0, k.raised);
        }
        if chosen {
            p.rect_filled(Rect::from_min_max(Pos2::new(r.left() + 10.0, r.bottom() - 2.0), Pos2::new(r.right() - 10.0, r.bottom())), 1.0, k.accent_text);
        }
        p.text(Pos2::new(r.center().x, r.top() + 16.0), Align2::CENTER_CENTER, *ic, FontId::proportional(16.0), if chosen { k.accent_text } else { k.muted });
        focus_ring(ui, &resp, r, 6.0);
        let p = ui.painter();
        p.text(Pos2::new(r.center().x, r.top() + 37.0), Align2::CENTER_CENTER, *label, if chosen { medium_font(12.0) } else { FontId::proportional(12.0) }, if chosen { k.text } else { k.muted });
    }
    ui.painter().line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0, k.border));
}

#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Danger,
    Warning,
    Success,
    Neutral,
    Live,
}

/// Status pill: colour always paired with an icon and text.
pub fn pill(ui: &mut Ui, tone: Tone, ic: &str, text: &str) -> Response {
    let k = t(ui);
    let (bg, fg) = match tone {
        Tone::Danger => (k.danger_bg, k.danger),
        Tone::Warning => (k.warning_bg, k.warning),
        Tone::Success => (k.success_bg, k.success),
        Tone::Neutral => (k.raised, k.muted),
        Tone::Live => (k.accent, Color32::WHITE),
    };
    let gi = ui.painter().layout_no_wrap(ic.to_string(), FontId::proportional(14.0), fg);
    let gt = ui.painter().layout_no_wrap(text.to_string(), medium_font(12.0), fg);
    let size = Vec2::new(10.0 + gi.size().x + 6.0 + gt.size().x + 10.0, 26.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 13.0, bg);
    let cy = rect.center().y;
    p.galley(Pos2::new(rect.left() + 10.0, cy - gi.size().y / 2.0), gi.clone(), fg);
    p.galley(Pos2::new(rect.left() + 16.0 + gi.size().x, cy - gt.size().y / 2.0), gt, fg);
    resp
}

/// Section heading in Oxanium.
pub fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(heading_font(16.0)).color(t(ui).text));
}

/// Card frame on the page background.
pub fn card(ui: &Ui) -> egui::Frame {
    let k = t(ui);
    egui::Frame::new().fill(k.surface).stroke(Stroke::new(1.0, k.border)).corner_radius(10).inner_margin(12)
}

/// Field label (sentence case, muted).
pub fn label(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(13.0).color(t(ui).muted)).wrap());
}

/// Output status: fixed width so the header never reshuffles. Not red when running: it isn't a
/// tally light, Subordinate can't know what's on air.
pub fn tally(ui: &mut Ui, tone: Tone, ic: &str, text: &str) -> Response {
    let k = t(ui);
    let (bg, fg) = match tone {
        Tone::Live => (k.success_bg, k.success),
        Tone::Danger => (k.danger_bg, k.danger),
        Tone::Warning => (k.warning_bg, k.warning),
        Tone::Success => (k.success_bg, k.success),
        Tone::Neutral => (k.raised, k.muted),
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(150.0, 32.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 6.0, bg);
    if matches!(tone, Tone::Neutral) {
        p.rect_stroke(rect, 6.0, Stroke::new(1.0, k.border), StrokeKind::Inside);
    }
    let gi = p.layout_no_wrap(ic.to_string(), FontId::proportional(16.0), fg);
    let gt = p.layout_no_wrap(text.to_uppercase(), FontId::new(14.0, FontFamily::Name(HEADING.into())), fg);
    let total = gi.size().x + 8.0 + gt.size().x;
    let x = rect.center().x - total / 2.0;
    let cy = rect.center().y;
    p.galley(Pos2::new(x, cy - gi.size().y / 2.0), gi.clone(), fg);
    p.galley(Pos2::new(x + gi.size().x + 8.0, cy - gt.size().y / 2.0), gt, fg);
    resp
}

/// Colour for a tally tone, for borders elsewhere (the preview).
pub fn tone_color(ui: &Ui, tone: &Tone) -> Color32 {
    let k = t(ui);
    match tone {
        Tone::Live => k.control,
        Tone::Danger => k.danger,
        Tone::Warning => k.warning,
        Tone::Success => k.success,
        Tone::Neutral => k.border,
    }
}
