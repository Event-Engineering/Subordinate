//! Control window (laptop screen) and the keyed caption output window (HDMI).

use crate::audio::{self, AudioChunk, AudioShared, InputSelection};
use crate::captions::{self, CaptionModel, Motion, Style};
use crate::config::{Align, BoxStyle, Config, EngineKind, ThemeChoice, BOX_COLORS, KEY_COLORS};
use crate::theme::{self, icon};
use crate::pipeline::{self, CaptionEvent, Cmd, Stats};
use crate::platform::{self, MonitorInfo};
use crossbeam_channel::{Receiver, Sender};
use egui::{Color32, Key, RichText, Vec2, ViewportBuilder, ViewportCommand, ViewportId};
use parking_lot::Mutex;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const OUTPUT_ID: &str = "caption_output";
const TRANSCRIPT_KEEP: usize = 400;

/// State shared between the control window and the output viewport.
pub struct OnAir {
    pub cfg: crate::config::CaptionConfig,
    pub model: CaptionModel,
    pub motion: Motion,
    pub events: Receiver<CaptionEvent>,
    pub frozen: bool,
    pub running: bool,
    pub output_px: Vec2,
    pub output_ppp: f32,
    pub transcript: VecDeque<String>,
    pub partial: String,
    pub relayout: bool,
    pub test_pattern: bool,
    /// Captions shown (true) or hidden for a section of the show; recognition and transcript carry on.
    pub show: bool,
    /// Current fade level 0..1, moved towards `show` over `cfg.fade_ms`.
    pub fade: f32,
    fade_at: Option<Instant>,
    pub started: Instant,
}

impl OnAir {
    /// Advance the fade; returns true while it is still moving.
    pub fn step_fade(&mut self) -> bool {
        let now = Instant::now();
        let dt = self.fade_at.map(|t| now.duration_since(t).as_secs_f32()).unwrap_or(0.0);
        self.fade_at = Some(now);
        let target = if self.show { 1.0 } else { 0.0 };
        let rate = 1000.0 / self.cfg.fade_ms.max(1) as f32;
        if self.fade < target {
            self.fade = (self.fade + dt * rate).min(target);
        } else if self.fade > target {
            self.fade = (self.fade - dt * rate).max(target);
        }
        self.fade != target
    }

    /// Style for the output, with the fade applied.
    pub fn out_style(&self) -> Style {
        let mut s = Style::from(&self.cfg);
        // the test pattern ignores the fade so it can be checked while captions are hidden
        s.alpha = if self.test_pattern { 1.0 } else { smooth(self.fade) };
        s
    }

    pub fn test_info(&self) -> Vec<String> {
        let [r, g, b] = self.cfg.key_color;
        let t = self.started.elapsed();
        let ms = t.as_millis();
        vec![
            "Subordinate test pattern".into(),
            format!("Output {:.0} × {:.0} px  ·  scale {:.2}", self.output_px.x, self.output_px.y, self.output_ppp),
            format!("Background #{r:02X}{g:02X}{b:02X}"),
            format!("{}  ·  {:.0} px  ·  outline {:.0} px  ·  {} lines", self.cfg.font, self.cfg.font_size_px, self.cfg.outline_px, self.cfg.max_lines),
            format!("Running {:02}:{:02}:{:02}.{:03}", ms / 3_600_000, (ms / 60_000) % 60, (ms / 1000) % 60, ms % 1000),
        ]
    }
}

use captions::smooth;

/// What the output shows right now: the test pattern or live captions (hiding is a fade, in the style).
fn screen_lines(sh: &OnAir, measure: captions::Measure, width: f32) -> Vec<captions::DisplayLine> {
    if sh.test_pattern {
        captions::test_lines(measure, width, sh.cfg.max_lines)
    } else {
        sh.model.display_lines(measure, width)
    }
}


fn measure_fn<'a>(ctx: &'a egui::Context, style: &'a Style, ppp: f32) -> impl Fn(&str) -> f32 + 'a {
    let font = captions::font_id(ppp, style);
    move |t: &str| ctx.fonts_mut(|f| f.layout_no_wrap(t.to_string(), font.clone(), Color32::WHITE).size().x) * ppp
}

/// Drain engine events into the output caption model. Called from whichever window repaints first.
pub fn pump(sh: &mut OnAir, ctx: &egui::Context) {
    let style = Style::from(&sh.cfg);
    let ppp = if sh.output_ppp > 0.0 { sh.output_ppp } else { 1.0 };
    let out_w = if sh.output_px.x > 0.0 { sh.output_px.x } else { 1920.0 };
    let width = style.text_width_px(out_w);
    let measure = measure_fn(ctx, &style, ppp);
    if sh.relayout {
        sh.model.force_relayout(&measure, width);
        sh.relayout = false;
    }
    while let Ok(ev) = sh.events.try_recv() {
        match &ev {
            CaptionEvent::Partial { text, .. } => sh.partial = text.clone(),
            CaptionEvent::Final { text, .. } => {
                let mut text = text.as_str();
                if let Some((first, rest)) = text.split_once(' ').or(Some((text, ""))) {
                    if crate::captions::is_punct_only(first) {
                        if let Some(prev) = sh.transcript.back_mut() {
                            crate::captions::glue_punct(prev, first);
                        }
                        text = rest;
                    }
                }
                let after = sh.transcript.back().and_then(|t| t.split_whitespace().last()).is_some_and(crate::captions::ends_sentence);
                let text = crate::captions::sentence_case(&crate::numbers::format_text(text), after);
                if !text.is_empty() {
                    if sh.transcript.len() >= TRANSCRIPT_KEEP {
                        sh.transcript.pop_front();
                    }
                    sh.transcript.push_back(text);
                }
                sh.partial.clear();
            }
            CaptionEvent::Clear => sh.partial.clear(),
        }
        if !sh.frozen {
            sh.model.apply(&ev, &measure, width);
        }
    }
    if !sh.frozen && !sh.model.is_empty() {
        if let Some(t) = sh.model.last_change {
            if t.elapsed().as_secs_f32() > sh.cfg.silence_clear_secs {
                sh.model.clear();
            }
        }
    }
}

fn output_ui(ui: &mut egui::Ui, shared: &Arc<Mutex<OnAir>>) {
    let ctx = ui.ctx().clone();
    let mut sh = shared.lock();
    let rect = ctx.content_rect();
    let ppp = ctx.pixels_per_point();
    sh.output_px = rect.size() * ppp;
    sh.output_ppp = ppp;
    pump(&mut sh, &ctx);
    let fading = sh.step_fade();
    let style = sh.out_style();
    let width = style.text_width_px(sh.output_px.x);
    let lines = {
        let m = measure_fn(&ctx, &style, ppp);
        screen_lines(&sh, &m, width)
    };
    let (rollup_ms, test) = (sh.cfg.rollup_ms, sh.test_pattern);
    sh.motion.update(&lines, rollup_ms, !test);
    captions::draw(ui.painter(), rect, &lines, &mut sh.motion, &style, ppp, ppp);
    if sh.test_pattern {
        captions::draw_test_pattern(ui.painter(), rect, &style, ppp, &sh.test_info(), sh.started.elapsed().as_secs_f64());
    }
    ctx.set_cursor_icon(egui::CursorIcon::None);
    if sh.motion.animating() || fading || sh.test_pattern {
        ctx.request_repaint();
    } else {
        ctx.request_repaint_after(Duration::from_millis(250));
    }
}

pub struct ControlApp {
    cfg: Config,
    shared: Arc<Mutex<OnAir>>,
    audio: Arc<AudioShared>,
    gain: Arc<Mutex<f32>>,
    stats: Arc<Mutex<Stats>>,
    cmd_tx: Sender<Cmd>,
    sys: Arc<Mutex<(f32, f32)>>,
    devices: Vec<String>,
    monitors: Vec<MonitorInfo>,
    monitors_checked: Instant,
    target_monitor: Option<usize>,
    output_visible: bool,
    output_placed_on: Option<usize>,
    dirty_since: Option<Instant>,
    started: Instant,
    preview_motion: Motion,
    fonts_key: (String, u16),
    font_weights: Option<(String, Option<captions::Weights>)>,
    osc: Arc<crate::osc::OscShared>,
    models: crate::models::Downloader,
    models_gen: u64,
    models_ok: ([bool; 3], Option<Instant>),
    /// Review aid: `SUB_SHOTS=<dir>` saves the window for each settings tab as PNGs.
    shots: Option<(std::path::PathBuf, usize, Instant)>,
    peak_hold: (f32, Instant),
    rms_smooth: (f32, Instant),
    armed: Option<(Act, Instant)>,
    jump_latest: bool,
    stop: Arc<AtomicBool>,
    tab: Tab,
    companion_note: Option<String>,
    addrs: (Option<Instant>, Vec<String>),
    updater: crate::update::Updater,
    next_update_check: Instant,
}

impl ControlApp {
    pub fn new(cc: &eframe::CreationContext<'_>, cfg: Config, play: Option<String>) -> Self {
        captions::install_fonts(&cc.egui_ctx, &cfg.captions.font, cfg.captions.font_weight);
        theme::apply_style(&cc.egui_ctx);
        apply_theme(&cc.egui_ctx, cfg.ui.theme);

        crate::update::cleanup_after_update();
        let stop = Arc::new(AtomicBool::new(false));
        let (audio_tx, audio_rx) = crossbeam_channel::bounded::<AudioChunk>(400);
        let (ev_tx, ev_rx) = crossbeam_channel::unbounded::<CaptionEvent>();
        let (cmd_tx, cmd_rx) = crossbeam_channel::unbounded::<Cmd>();
        let audio = AudioShared::new(InputSelection { device: cfg.audio.device.clone(), channel: cfg.audio.channel }, cfg.audio.silence_floor_dbfs);
        match play {
            Some(p) => {
                audio::spawn_file_player(p, audio_tx, audio.clone(), stop.clone());
            }
            None => {
                audio::spawn_capture(audio_tx, audio.clone(), stop.clone());
            }
        }
        let gain = Arc::new(Mutex::new(cfg.audio.gain_db));
        let stats = Arc::new(Mutex::new(Stats::default()));

        let repaint_ctx = cc.egui_ctx.clone();
        let out_id = ViewportId::from_hash_of(OUTPUT_ID);
        let on_event: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            repaint_ctx.request_repaint_of(out_id);
            repaint_ctx.request_repaint();
        });
        let osc_repaint = on_event.clone();
        pipeline::spawn_engine_thread(cfg.engine.clone(), gain.clone(), audio_rx, cmd_rx, ev_tx, stats.clone(), stop.clone(), on_event);
        let running = cfg.engine.autostart;
        let _ = cmd_tx.send(Cmd::SetRunning(running));

        let sys = Arc::new(Mutex::new((0f32, 0f32)));
        spawn_sysmon(sys.clone(), stop.clone());
        platform::keep_awake(true);

        let shared = Arc::new(Mutex::new(OnAir {
            cfg: cfg.captions.clone(),
            model: CaptionModel::default(),
            motion: Motion::default(),
            events: ev_rx,
            frozen: false,
            running,
            output_px: Vec2::ZERO,
            output_ppp: 1.0,
            transcript: VecDeque::new(),
            partial: String::new(),
            relayout: false,
            test_pattern: false,
            show: true,
            fade: 1.0,
            fade_at: None,
            started: Instant::now(),
        }));
        let osc = crate::osc::spawn(
            cfg.osc.clone(),
            crate::osc::Sources { on_air: shared.clone(), cmd_tx: cmd_tx.clone(), audio: audio.clone(), stats: stats.clone(), no_audio_secs: cfg.audio.no_audio_warn_secs, repaint: osc_repaint, stop: stop.clone() },
        );
        let fonts_key = (cfg.captions.font.clone(), cfg.captions.font_weight);
        let mut me = Self {
            cfg,
            shared,
            audio,
            gain,
            stats,
            cmd_tx,
            sys,
            devices: audio::list_input_devices(),
            monitors: platform::monitors(),
            monitors_checked: Instant::now(),
            target_monitor: None,
            output_visible: true,
            output_placed_on: None,
            dirty_since: None,
            started: Instant::now(),
            preview_motion: Motion::default(),
            tab: Tab::Input,
            companion_note: None,
            addrs: (None, Vec::new()),
            updater: crate::update::Updater::new(),
            next_update_check: Instant::now() + Duration::from_secs(15),
            fonts_key,
            font_weights: None,
            models: crate::models::Downloader::new(),
            models_gen: 0,
            models_ok: ([true; 3], None),
            shots: std::env::var_os("SUB_SHOTS").map(|d| {
                // SUB_SHOTS_DELAY=<s>: wait before the first shot (e.g. for captions to appear with --play)
                let delay = std::env::var("SUB_SHOTS_DELAY").ok().and_then(|v| v.parse().ok()).unwrap_or(3.0f32);
                (std::path::PathBuf::from(d), 0, Instant::now() + Duration::from_secs_f32(delay))
            }),
            osc,
            peak_hold: (-90.0, Instant::now()),
            rms_smooth: (-90.0, Instant::now()),
            armed: None,
            jump_latest: false,
            stop,
        };
        me.resolve_monitor();
        me
    }

    fn mark_dirty(&mut self) {
        self.dirty_since = Some(Instant::now());
    }

    /// Match the configured display by device name first, then by index.
    fn resolve_monitor(&mut self) {
        let c = &self.cfg.captions;
        let by_name = if c.display_name.is_empty() { None } else { self.monitors.iter().find(|m| m.name == c.display_name).map(|m| m.index) };
        let found = by_name.or_else(|| self.monitors.iter().find(|m| m.index == c.display_index).map(|m| m.index));
        self.target_monitor = found;
    }

    /// This computer's IPv4 addresses for the Companion setup line, refreshed every 10 s.
    fn local_addrs(&mut self) -> Vec<String> {
        if self.addrs.0.is_none_or(|t| t.elapsed() > Duration::from_secs(10)) {
            let mut v: Vec<std::net::Ipv4Addr> = if_addrs::get_if_addrs()
                .unwrap_or_default()
                .into_iter()
                .filter_map(|i| match i.ip() {
                    std::net::IpAddr::V4(a) if !a.is_loopback() => Some(a),
                    _ => None,
                })
                .collect();
            // link-local (169.254) only if there's nothing better
            if v.iter().any(|a| !a.is_link_local()) {
                v.retain(|a| !a.is_link_local());
            }
            v.sort();
            v.dedup();
            self.addrs = (Some(Instant::now()), v.into_iter().map(|a| a.to_string()).collect());
        }
        self.addrs.1.clone()
    }

    /// Settings → App → Updates. Installing is refused while captioning.
    fn updates_section(&mut self, ui: &mut egui::Ui) {
        use crate::update::Phase;
        let k = theme::t(ui);
        theme::divider(ui, "Updates");
        let phase = self.updater.state.lock().phase.clone();
        let checked = self.updater.state.lock().checked;
        let running = self.shared.lock().running;
        let busy = self.updater.busy();
        let repaint = {
            let c = ui.ctx().clone();
            move || c.request_repaint()
        };
        let ago = |t: Option<Instant>| match t.map(|t| t.elapsed().as_secs()) {
            None => String::new(),
            Some(s) if s < 60 => " · checked just now".into(),
            Some(s) if s < 3600 => format!(" · checked {} min ago", s / 60),
            Some(s) => format!(" · checked {} h ago", s / 3600),
        };
        let (text, col) = match &phase {
            Phase::Idle => (format!("Version {}", crate::update::CURRENT), k.muted),
            Phase::Checking => ("Checking…".to_string(), k.muted),
            Phase::UpToDate => (format!("Version {} is the latest{}", crate::update::CURRENT, ago(checked)), k.success),
            Phase::Available(f, true) => (format!("Version {} is available (you have {})", f.version, crate::update::CURRENT), k.text),
            Phase::Available(f, false) => (format!("Version {} is out, but there's no build for this computer", f.version), k.muted),
            Phase::Downloading(f, got, total) => {
                let pct = if *total > 0 { format!(" {:.0}%", *got as f64 * 100.0 / *total as f64) } else { String::new() };
                (format!("Downloading {}…{pct}", f.version), k.text)
            }
            Phase::Ready(f, _) => (format!("Version {} is downloaded and checked", f.version), k.success),
            Phase::Installing => ("Installing…".to_string(), k.text),
            Phase::Failed(e) => (e.clone(), k.warning),
        };
        ui.add(egui::Label::new(RichText::new(text).color(col)).wrap());
        if let Phase::Downloading(_, got, total) = &phase {
            if *total > 0 {
                ui.add(egui::ProgressBar::new((*got as f64 / *total as f64) as f32).desired_height(6.0));
            }
        }
        if let Phase::Available(f, _) | Phase::Ready(f, _) | Phase::Downloading(f, ..) = &phase {
            if !f.notes.trim().is_empty() {
                egui::CollapsingHeader::new(RichText::new("What's new").color(k.muted)).id_salt("update_notes").show(ui, |ui| {
                    ui.add(egui::Label::new(RichText::new(f.notes.trim()).size(13.0).color(k.muted)).wrap());
                });
            }
        }
        ui.horizontal_wrapped(|ui| {
            match &phase {
                Phase::Available(f, true) => {
                    let size = f.assets.get(crate::update::asset_key().unwrap_or_default()).map(|a| a.size).unwrap_or(0);
                    let label = if size > 0 { format!("Download ({:.0} MB)", size as f64 / 1e6) } else { "Download".into() };
                    if theme::button(ui, theme::Kind::Primary, icon::JUMP_DOWN, &label).clicked() {
                        self.updater.download(repaint.clone());
                    }
                }
                Phase::Ready(..) => {
                    let r = ui.add_enabled_ui(!running, |ui| theme::button(ui, theme::Kind::Primary, icon::REFRESH, "Install and Restart")).inner;
                    if r.clicked() && self.updater.install().is_ok() {
                        // let the new copy take over: save settings now, then quit
                        let _ = self.cfg.save();
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    if running {
                        ui.label(RichText::new("Stop captioning to install").size(13.0).color(k.muted));
                    }
                }
                _ => {}
            }
            if !busy && !matches!(phase, Phase::Ready(..) | Phase::Installing) && theme::button(ui, theme::Kind::Secondary, icon::REFRESH, "Check Now").clicked() {
                self.updater.check(&self.cfg.updates.url, false, repaint.clone());
            }
        });
        if theme::toggle(ui, &mut self.cfg.updates.check, "Check for updates automatically").changed() {
            self.mark_dirty();
        }
        theme::label(ui, "Updates are only ever offered: nothing installs until you choose, and never while captioning.");
    }

    fn set_running(&mut self, r: bool) {
        self.shared.lock().running = r;
        let _ = self.cmd_tx.send(Cmd::SetRunning(r));
        let mut sh = self.shared.lock();
        sh.model.clear();
    }

    /// F5-F9, or Cmd/Ctrl+1-5 (Mac keyboards need fn for F-keys). Key-repeat is ignored so a
    /// held key can't strobe Hide; Stop and showing the test pattern need a second press within 2 s.
    fn hotkeys(&mut self, ctx: &egui::Context) {
        for a in Act::ALL {
            let h = a.hint();
            let (f, n) = (fkey(h.f), num_key(h.n));
            let hit = ctx.input(|i| {
                i.events.iter().any(|e| matches!(e, egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. } if *key == f || (*key == n && modifiers.command)))
            });
            if !hit {
                continue;
            }
            if self.guarded(a) {
                if matches!(self.armed, Some((b, t)) if b == a && t.elapsed() < Duration::from_secs(2)) {
                    self.armed = None;
                    self.act(a);
                } else {
                    self.armed = Some((a, Instant::now()));
                }
            } else {
                self.armed = None;
                self.act(a);
            }
        }
        if self.armed.is_some_and(|(_, t)| t.elapsed() >= Duration::from_secs(2)) {
            self.armed = None;
        }
    }

    /// Actions that can take captions off air while live need confirming.
    fn guarded(&self, a: Act) -> bool {
        let sh = self.shared.lock();
        match a {
            Act::Running => sh.running,
            Act::Test => sh.running && !sh.test_pattern,
            _ => false,
        }
    }

    fn act(&mut self, a: Act) {
        match a {
            Act::Running => {
                let r = !self.shared.lock().running;
                self.set_running(r);
            }
            Act::Captions => self.toggle_show(),
            Act::Freeze => self.toggle_freeze(),
            Act::Clear => self.shared.lock().model.clear(),
            Act::Test => {
                let mut sh = self.shared.lock();
                sh.test_pattern = !sh.test_pattern;
            }
        }
    }

    fn toggle_freeze(&mut self) {
        let mut sh = self.shared.lock();
        sh.frozen = !sh.frozen;
        if !sh.frozen {
            sh.model.clear();
        }
    }

    fn toggle_show(&mut self) {
        let mut sh = self.shared.lock();
        sh.show = !sh.show;
    }

    /// What the caption output is doing, most important first. The first entry is the status.
    /// Subordinate can't know whether the mixer has the key up, so nothing here claims "on air".
    fn states(&self) -> Vec<(theme::Tone, &'static str, &'static str)> {
        use theme::Tone::*;
        let sh = self.shared.lock();
        let mut v = Vec::new();
        if !self.output_visible || self.target_monitor.is_none() {
            v.push((Danger, icon::MONITOR_OFF, "No Output"));
        }
        if sh.test_pattern {
            v.push((Warning, icon::GRID, "Test Pattern"));
        }
        if !sh.running {
            v.push((Neutral, icon::STOP, "Stopped"));
        }
        if !sh.show {
            v.push((Warning, icon::CAPTIONS_OFF, "Hidden"));
        }
        if sh.frozen {
            v.push((Warning, icon::FREEZE, "Frozen"));
        }
        if v.is_empty() {
            v.push((Live, icon::CAPTIONS, "Captioning"));
        }
        v
    }

    fn manage_output(&mut self, ctx: &egui::Context) {
        if self.monitors_checked.elapsed() > Duration::from_secs(2) {
            self.monitors_checked = Instant::now();
            let now = platform::monitors();
            if now != self.monitors {
                tracing::info!("display layout changed: {:?}", now.iter().map(|m| m.label()).collect::<Vec<_>>());
                self.monitors = now;
                self.output_placed_on = None;
            }
            self.resolve_monitor();
        }
        let id = ViewportId::from_hash_of(OUTPUT_ID);
        let target = self.target_monitor;
        let show = self.output_visible && (target.is_some() || !self.cfg.captions.hide_when_display_missing);
        if !show {
            self.output_placed_on = None;
            return; // not calling show_viewport_deferred closes the window
        }
        let idx = target.unwrap_or(self.cfg.captions.display_index);
        let builder = ViewportBuilder::default()
            .with_title("Subordinate Caption Output")
            .with_decorations(false)
            .with_resizable(false)
            .with_taskbar(false)
            .with_has_shadow(false)
            .with_window_level(egui::WindowLevel::AlwaysOnTop)
            .with_monitor(idx)
            .with_fullscreen(true);
        let shared = self.shared.clone();
        ctx.show_viewport_deferred(id, builder, move |ui, _class| output_ui(ui, &shared));
        if self.output_placed_on != Some(idx) {
            ctx.send_viewport_cmd_to(id, ViewportCommand::SetMonitor(idx));
            ctx.send_viewport_cmd_to(id, ViewportCommand::Fullscreen(true));
            ctx.send_viewport_cmd_to(id, ViewportCommand::CursorVisible(false));
            self.output_placed_on = Some(idx);
            tracing::info!("caption output placed on monitor {idx}");
        }
    }

    /// Header: mark and name, the output status, latency, then problems first; stats on the right.
    fn header(&mut self, ui: &mut egui::Ui) {
        let k = theme::t(ui);
        let st = self.stats.lock().clone();
        let running = self.shared.lock().running;
        let states = self.states();
        let no_audio = running && self.audio.secs_without_signal() > self.cfg.audio.no_audio_warn_secs;
        // a screenshot run is driven by the app itself, so the window needn't have focus
        let focused = ui.ctx().input(|i| i.focused) || self.shots.is_some();
        ui.horizontal(|ui| {
            ui.set_min_height(32.0);
            let (r, _) = ui.allocate_exact_size(Vec2::splat(26.0), egui::Sense::hover());
            theme::logo(ui.painter(), r);
            ui.add_space(2.0);
            ui.label(RichText::new("Subordinate").font(theme::heading_font(20.0)).color(k.text)).on_hover_text(theme::TAGLINE);
            ui.add_space(12.0);
            let (tone, ic, text) = states[0];
            theme::tally(ui, tone, ic, text).on_hover_text("What the caption output is showing");
            if running {
                let ms = st.last_latency_ms;
                let tone = if ms <= 0.0 {
                    theme::Tone::Neutral
                } else if ms < 1000.0 {
                    theme::Tone::Success
                } else if ms < 2000.0 {
                    theme::Tone::Warning
                } else {
                    theme::Tone::Danger
                };
                if ms > 0.0 {
                    theme::pill(ui, tone, icon::GAUGE, &format!("{ms:.0} ms")).on_hover_text("Speech to final caption, last sentence");
                }
            }
            if let Some((a, _)) = self.armed {
                theme::pill(ui, theme::Tone::Warning, icon::ALERT, &format!("Press {} again to {}", a.hint().text(), if a == Act::Running { "stop" } else { "go to test pattern" }));
            }
            if no_audio {
                theme::pill(ui, theme::Tone::Danger, icon::ALERT, "No Audio");
            }
            if st.rtf > 0.8 {
                theme::pill(ui, theme::Tone::Danger, icon::GAUGE, "Engine Falling Behind");
            }
            if !focused {
                theme::pill(ui, theme::Tone::Warning, icon::COMMAND, "Hotkeys Off: Click Here");
            }
            let update = match &self.updater.state.lock().phase {
                crate::update::Phase::Available(f, true) | crate::update::Phase::Downloading(f, ..) => Some(format!("Update {} Available", f.version)),
                crate::update::Phase::Ready(f, _) => Some(format!("Update {} Ready", f.version)),
                _ => None,
            };
            if let Some(text) = update {
                let r = theme::pill(ui, theme::Tone::Neutral, icon::JUMP_DOWN, &text).interact(egui::Sense::click()).on_hover_text("Open Settings → App → Updates");
                if r.clicked() {
                    self.cfg.ui.settings_open = true;
                    self.tab = Tab::App;
                }
                r.on_hover_cursor(egui::CursorIcon::PointingHand);
            }
            if st.engine_status.starts_with("load") || st.engine_status.starts_with("restart") {
                theme::pill(ui, theme::Tone::Warning, icon::CPU, &format!("Engine {}", st.engine_status));
            }
            for (tone, ic, text) in states.iter().skip(1) {
                theme::pill(ui, *tone, ic, text);
            }
            if ui.available_width() > 380.0 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| self.stats_line(ui, &st));
            }
        });
    }

    /// Action bar: transport, then output toggles in groups; the settings toggle sits at the far right.
    /// It never wraps: as the window narrows, key chips go first, then labels (icons + tooltips stay).
    fn actions(&mut self, ui: &mut egui::Ui) {
        use theme::{Btn, Kind::*};
        let (running, frozen, test, show) = {
            let sh = self.shared.lock();
            (sh.running, sh.frozen, sh.test_pattern, sh.show)
        };
        let latch = |on: bool| if on { Latched } else { Secondary };
        let open = self.cfg.ui.settings_open;
        // (action, kind, icon, label, tooltip); None is the settings toggle
        let items: Vec<(Option<Act>, theme::Kind, &str, &str, &str)> = vec![
            (
                Some(Act::Running),
                Primary,
                if running { icon::STOP } else { icon::PLAY },
                if running { "Hold to Stop" } else { "Start Captioning" },
                if running { "Hold to stop captioning (or press the key twice)" } else { "Start captioning" },
            ),
            (Some(Act::Captions), latch(!show), icon::CAPTIONS_OFF, "Hide Captions", "Fade the captions out or back in (set the fade time in the Output settings). Recognition and the transcript carry on."),
            (Some(Act::Freeze), latch(frozen), icon::FREEZE, "Freeze", "Hold the captions on screen"),
            (Some(Act::Clear), Secondary, icon::CLEAR, "Clear", "Clear the captions now"),
            (Some(Act::Test), latch(test), icon::GRID, "Test Pattern", if running && !test { "Hold to show the test pattern on the output (or press the key twice)" } else { "Line-up and key check on the output" }),
            (None, Secondary, if open { icon::PANEL_CLOSE } else { icon::PANEL_OPEN }, "Settings", if open { "Hide settings for a bigger preview" } else { "Show settings" }),
        ];
        let gaps = 3.0 * 12.0 + 12.0 + ui.spacing().item_spacing.x * items.len() as f32;
        // key hints only while the modifier is held; the tooltip always names the shortcut
        let show_keys = ui.input(|i| i.modifiers.command);
        let build = |i: usize, level: u8| -> Btn {
            let (a, kind, ic, label, _) = items[i];
            let kind = match kind {
                Primary => Primary,
                Latched => Latched,
                Secondary => Secondary,
            };
            let mut b = Btn::new(kind, ic, if level >= 2 && a != Some(Act::Running) { "" } else { label }).height(theme::TRANSPORT_H);
            if show_keys {
                b = b.badge(a.map(|a| a.hint().text()));
            }
            if a == Some(Act::Running) {
                b = b.width(if level == 0 { 220.0 } else { 180.0 });
            }
            b
        };
        let avail = ui.available_width();
        let level = (0..3u8).find(|l| (0..items.len()).map(|i| build(i, *l).natural_width(ui)).sum::<f32>() + gaps <= avail).unwrap_or(2);
        let mut fire = Vec::new();
        let mut toggle_settings = false;
        ui.horizontal(|ui| {
            for i in 0..items.len() {
                let (a, _, _, _, tip) = items[i];
                if matches!(a, Some(Act::Captions) | Some(Act::Clear) | Some(Act::Test)) {
                    ui.add_space(12.0);
                }
                if a.is_none() {
                    let w = build(i, level).natural_width(ui);
                    let room = ui.available_width() - w;
                    if room > 0.0 {
                        ui.add_space(room);
                    }
                }
                let hold = if a.is_some_and(|a| self.guarded(a)) { 0.6 } else { 0.0 };
                let (r, f) = build(i, level).hold(hold).show(ui);
                match a {
                    Some(a) => r.on_hover_text(format!("{tip}\nShortcut: {}", a.shortcut_text())),
                    None => r.on_hover_text(tip),
                };
                if f {
                    match a {
                        Some(a) => fire.push(a),
                        None => toggle_settings = true,
                    }
                }
            }
        });
        if toggle_settings {
            self.cfg.ui.settings_open = !open;
            self.mark_dirty();
        }
        for a in fire {
            self.armed = None;
            self.act(a);
        }
    }

    /// `SUB_SHOTS=<dir>` (optionally `SUB_SHOTS_SIZE=1280x800`): open settings, then for each tab
    /// save `<dir>/<n>-<tab>.png` from the renderer itself (no screen-recording permission needed).
    fn take_shots(&mut self, ctx: &egui::Context) {
        let Some((dir, step, at)) = self.shots.clone() else { return };
        ctx.request_repaint_after(Duration::from_millis(100));
        if step == 0 && self.shots.as_ref().is_some_and(|s| s.2 > Instant::now()) {
            if let Some((w, h)) = std::env::var("SUB_SHOTS_SIZE").ok().and_then(|v| v.split_once('x').and_then(|(a, b)| Some((a.parse::<f32>().ok()?, b.parse::<f32>().ok()?)))) {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(w, h)));
            }
            self.cfg.ui.settings_open = true;
            if let Some(w) = std::env::var("SUB_SHOTS_PANEL").ok().and_then(|v| v.parse::<f32>().ok()) {
                self.cfg.ui.settings_width = w;
            }
        }
        if Instant::now() < at {
            return;
        }
        let tabs = Tab::ALL;
        if step >= tabs.len() * 2 {
            self.shots = None;
            return;
        }
        let tab = tabs[step / 2];
        if step % 2 == 0 {
            self.tab = tab;
        } else {
            let path = dir.join(format!("{}-{}.png", step / 2 + 1, tab.label().to_lowercase()));
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                if let Err(e) = write_png(&path, img.resolution()[0], img.resolution()[1], img.as_raw()) {
                    tracing::warn!("screenshot {}: {e}", path.display());
                }
            })));
        }
        self.shots = Some((dir, step + 1, Instant::now() + Duration::from_millis(900)));
    }

    /// Interface zoom: fixed, or auto from the window's size (measured unzoomed, so the zoom
    /// doesn't feed back into itself), changed only in visible steps so resizing doesn't jitter.
    fn apply_zoom(&self, ctx: &egui::Context) {
        let cur = ctx.zoom_factor();
        let want = if self.cfg.ui.scale > 0.0 {
            self.cfg.ui.scale
        } else {
            let r = ctx.content_rect();
            let (w, h) = (r.width() * cur, r.height() * cur);
            (w / 1500.0).min(h / 950.0).clamp(1.0, 1.25)
        };
        if (want - cur).abs() > 0.04 || (self.cfg.ui.scale > 0.0 && want != cur) {
            ctx.set_zoom_factor(want);
        }
    }

    /// Whether a model pack's files are on disk (checked every few seconds, not every frame).
    fn model_ok(&mut self, id: crate::models::PackId) -> bool {
        if self.models_ok.1.is_none_or(|t| t.elapsed() > Duration::from_secs(3)) {
            for (i, p) in crate::models::PackId::ALL.iter().enumerate() {
                self.models_ok.0[i] = crate::models::installed(*p, &self.cfg.engine);
            }
            self.models_ok.1 = Some(Instant::now());
        }
        self.models_ok.0[crate::models::PackId::ALL.iter().position(|p| *p == id).unwrap_or(0)]
    }

    /// Notice finished downloads: recheck the disk and tell the engine to load what's new.
    fn poll_models(&mut self) {
        let g = self.models.progress.lock().generation;
        if g != self.models_gen {
            self.models_gen = g;
            self.models_ok.1 = None;
            let _ = self.cmd_tx.send(Cmd::ModelsChanged);
        }
    }

    fn start_download(&self, ctx: &egui::Context, packs: &[crate::models::PackId], verify: bool) {
        let ctx = ctx.clone();
        self.models.start(packs, verify, &self.cfg.engine, move || ctx.request_repaint());
    }

    /// One pack: name and size, status, and Download / Cancel / Verify.
    fn model_row(&mut self, ui: &mut egui::Ui, id: crate::models::PackId) {
        use crate::models::PackId;
        let ok = self.model_ok(id);
        let prog = self.models.progress.lock().clone();
        let active = prog.active == Some(id);
        let queued = self.models.queued(id);
        let k = theme::t(ui);
        ui.horizontal(|ui| {
            ui.set_min_height(theme::CONTROL_H);
            let text_w = (ui.available_width() - 130.0).max(80.0);
            ui.allocate_ui_with_layout(Vec2::new(text_w, theme::CONTROL_H), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_max_width(text_w);
                ui.add(egui::Label::new(RichText::new(id.name()).strong()).truncate());
                let sub = if active {
                    let verb = if prog.verifying { "Checking" } else { "Downloading" };
                    if prog.total > 0 {
                        format!("{verb} {}  ·  {:.0} / {:.0} MB", prog.file, prog.done as f64 / 1e6, prog.total as f64 / 1e6)
                    } else {
                        format!("{verb} {}", prog.file)
                    }
                } else if queued {
                    "Waiting".into()
                } else {
                    match prog.result(id) {
                        Some(Err(e)) => e.clone(),
                        Some(Ok(m)) if ok => format!("Installed: {m}"),
                        _ if ok => "Installed".into(),
                        _ => format!("Not installed  ·  about {} MB", id.size_mb()),
                    }
                };
                let col = match prog.result(id) {
                    Some(Err(_)) if !active && !queued => k.danger,
                    _ => k.muted,
                };
                ui.add(egui::Label::new(RichText::new(sub.clone()).size(13.0).color(col)).truncate()).on_hover_text(sub);
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if active || queued {
                    if theme::button(ui, theme::Kind::Secondary, icon::X, "Cancel").clicked() {
                        self.models.cancel();
                    }
                } else if ok {
                    if theme::button(ui, theme::Kind::Secondary, icon::CHECK, "Verify").on_hover_text("Check every file against its checksum").clicked() {
                        self.start_download(ui.ctx(), &[id], true);
                    }
                } else {
                    let kind = if id == PackId::for_engine(self.cfg.engine.kind) { theme::Kind::Primary } else { theme::Kind::Secondary };
                    if theme::button(ui, kind, icon::JUMP_DOWN, "Download").clicked() {
                        self.start_download(ui.ctx(), &[id], false);
                    }
                }
            });
        });
        if active {
            ui.add(egui::ProgressBar::new(prog.fraction()).desired_height(6.0).fill(k.accent));
        }
        ui.add_space(6.0);
    }

    /// Banner over the preview when the selected engine has no model yet.
    fn models_banner(&mut self, ui: &mut egui::Ui) {
        use crate::models::PackId;
        let need = PackId::for_engine(self.cfg.engine.kind);
        if self.model_ok(need) {
            return;
        }
        let k = theme::t(ui);
        egui::Frame::new().fill(k.warning_bg).corner_radius(8).inner_margin(12).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(format!("{}  Speech model needed", icon::ALERT)).size(16.0).color(k.warning).strong());
            ui.label(format!(
                "Captioning needs the {} model. It's a one-off download of about {} MB; after that Subordinate runs offline.",
                self.cfg.engine.kind.label(),
                need.size_mb()
            ));
            // only a portable copy keeps models beside the app; an installed one uses the user data folder
            if crate::config::is_portable() && std::env::current_exe().map(|p| p.to_string_lossy().contains("AppTranslocation")).unwrap_or(false) {
                ui.add_space(4.0);
                ui.label(RichText::new("macOS is running this copy from a hidden read-only folder, so models can't be saved. Quit, move Subordinate.app into a folder of its own (for example a show folder in Documents), and open it from there.").color(k.danger));
            }
            ui.add_space(6.0);
            self.model_row(ui, need);
            if self.cfg.engine.second_pass && !self.model_ok(PackId::Parakeet) {
                self.model_row(ui, PackId::Parakeet);
            }
        });
        ui.add_space(12.0);
    }

    /// Preview and transcript, side by side when wide, stacked when narrow.
    fn main_area(&mut self, ui: &mut egui::Ui) {
        {
            self.models_banner(ui);
            let avail = ui.available_size();
            if avail.x >= 1000.0 {
                // wide: preview left, transcript full height on the right
                let tw = (avail.x * 0.36).clamp(340.0, 560.0);
                let pw = avail.x - tw - 12.0;
                let down = egui::Layout::top_down(egui::Align::Min);
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(Vec2::new(pw, avail.y), down, |ui| {
                        theme::card(ui).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.set_height(ui.available_height());
                            self.preview(ui, ui.available_height());
                        });
                    });
                    ui.add_space(12.0);
                    ui.allocate_ui_with_layout(Vec2::new(tw, avail.y), down, |ui| {
                        theme::card(ui).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.set_height(ui.available_height());
                            self.transcript(ui);
                        });
                    });
                });
            } else {
                theme::card(ui).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    self.preview(ui, avail.y * 0.55);
                });
                ui.add_space(12.0);
                theme::card(ui).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.set_height(ui.available_height());
                    self.transcript(ui);
                });
            }
        }
    }

    /// The displays drawn in their real arrangement (like the OS's Displays settings); click one
    /// to send the output there. Returns true when the choice changed.
    fn display_picker(&mut self, ui: &mut egui::Ui) -> bool {
        let k = theme::t(ui);
        let mons = self.monitors.clone();
        let w = ui.available_width();
        let h = 150.0;
        let (area, _) = ui.allocate_exact_size(Vec2::new(w, h), egui::Sense::hover());
        ui.painter().rect_filled(area, 8.0, k.raised);
        if mons.is_empty() {
            ui.painter().text(area.center(), egui::Align2::CENTER_CENTER, "No displays found", egui::FontId::proportional(14.0), k.muted);
            return false;
        }
        let (x0, y0) = (mons.iter().map(|m| m.x).min().unwrap_or(0) as f32, mons.iter().map(|m| m.y).min().unwrap_or(0) as f32);
        let (x1, y1) = (mons.iter().map(|m| m.x + m.w).max().unwrap_or(1) as f32, mons.iter().map(|m| m.y + m.h).max().unwrap_or(1) as f32);
        let inner = area.shrink(14.0);
        let scale = (inner.width() / (x1 - x0).max(1.0)).min(inner.height() / (y1 - y0).max(1.0));
        let off = inner.center() - Vec2::new((x1 - x0) * scale, (y1 - y0) * scale) / 2.0;
        let mut changed = false;
        for m in &mons {
            let r = egui::Rect::from_min_size(
                off + Vec2::new((m.x as f32 - x0) * scale, (m.y as f32 - y0) * scale),
                Vec2::new(m.w as f32 * scale, m.h as f32 * scale),
            )
            .shrink(3.0);
            let resp = ui.interact(r, ui.scope_id().with(("display", m.index)), egui::Sense::click());
            let selected = Some(m.index) == self.target_monitor;
            let fill = if selected { k.accent.gamma_multiply(0.25) } else if resp.hovered() { k.surface } else { k.bg };
            let stroke = if selected { egui::Stroke::new(2.0, k.accent) } else { egui::Stroke::new(1.0, if resp.hovered() { k.text } else { k.control }) };
            let p = ui.painter();
            p.rect(r, 4.0, fill, stroke, egui::StrokeKind::Inside);
            if m.primary {
                // a menu-bar strip marks the primary display, as macOS does
                let bar = egui::Rect::from_min_size(r.min + Vec2::splat(2.0), Vec2::new(r.width() - 4.0, (r.height() * 0.08).clamp(3.0, 6.0)));
                p.rect_filled(bar, 2.0, k.muted.gamma_multiply(0.6));
            }
            let big = (r.height() * 0.32).clamp(12.0, 28.0);
            let col = if selected { k.text } else { k.muted };
            p.text(r.center() - Vec2::new(0.0, big * 0.35), egui::Align2::CENTER_CENTER, format!("{}", m.index + 1), theme::heading_font(big), col);
            if r.height() > 44.0 && r.width() > 60.0 {
                p.text(r.center() + Vec2::new(0.0, big * 0.55), egui::Align2::CENTER_CENTER, m.friendly(), egui::FontId::proportional(12.0), col);
            }
            let tip = format!("{} {}  ·  {} × {}{}", m.friendly(), m.index + 1, m.w, m.h, if m.primary { "  ·  primary (has the menu bar)" } else { "" });
            if resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !selected {
                self.cfg.captions.display_index = m.index;
                self.cfg.captions.display_name = m.name.clone();
                self.output_placed_on = None;
                self.resolve_monitor();
                changed = true;
            }
        }
        let status = match mons.iter().find(|m| Some(m.index) == self.target_monitor) {
            Some(m) => format!("Output on {} {}  ·  {} × {}", m.friendly(), m.index + 1, m.w, m.h),
            None => "The chosen display isn't connected. Click one above.".into(),
        };
        theme::label(ui, &status);
        changed
    }

    fn settings(&mut self, ui: &mut egui::Ui) {
        // no text in the panel may force it wider: labels truncate (help text wraps explicitly)
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
        let mut changed = false;
        let mut engine_changed = false;
        let mut style_changed = false;
        let items: Vec<_> = Tab::ALL.iter().map(|t| (*t, t.icon(), t.label())).collect();
        theme::tabs(ui, &mut self.tab, &items);
        let tab = self.tab;
        ui.add_space(8.0);
        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            // keep a scrollbar's width spare so nothing ever sits under it
            ui.set_max_width(ui.available_width() - 6.0);
            ui.scope(|ui| match tab {
                Tab::Input => {
                    theme::divider(ui, "Device");
                    row(ui, "Input", |ui| {
                        let cur = if self.cfg.audio.device.is_empty() { "System default".to_string() } else { self.cfg.audio.device.clone() };
                        egui::ComboBox::from_id_salt("dev").width(ui.available_width()).truncate().selected_text(cur).show_ui(ui, |ui| {
                            if ui.selectable_label(self.cfg.audio.device.is_empty(), "System default").clicked() {
                                self.cfg.audio.device.clear();
                                changed = true;
                            }
                            for d in self.devices.clone() {
                                if ui.selectable_label(self.cfg.audio.device == d, &d).clicked() {
                                    self.cfg.audio.device = d;
                                    changed = true;
                                }
                            }
                        });
                    });
                    let nch = self.audio.device_channels.load(Ordering::Relaxed).max(1) as u16;
                    row(ui, "Channel", |ui| {
                        let ch_label = |c: u16| if c == 0 { "Mix all channels".to_string() } else { format!("Channel {c}") };
                        egui::ComboBox::from_id_salt("ch").width(ui.available_width()).truncate().selected_text(ch_label(self.cfg.audio.channel)).show_ui(ui, |ui| {
                            for c in 0..=nch.max(self.cfg.audio.channel) {
                                if ui.selectable_label(self.cfg.audio.channel == c, ch_label(c)).clicked() {
                                    self.cfg.audio.channel = c;
                                    changed = true;
                                }
                            }
                        });
                    });
                    row(ui, "Status", |ui| {
                        ui.label(format!("{}  ·  {} ch at {} Hz", self.audio.status.lock(), nch, self.audio.device_rate.load(Ordering::Relaxed)));
                    });
                    row(ui, "", |ui| {
                        if theme::button(ui, theme::Kind::Secondary, icon::REFRESH, "Rescan Devices").clicked() {
                            self.devices = audio::list_input_devices();
                        }
                    });
                    theme::divider(ui, "Level");
                    row(ui, "Gain", |ui| changed |= ui.add(egui::Slider::new(&mut self.cfg.audio.gain_db, -12.0..=24.0).suffix(" dB")).changed());
                }
                Tab::Output => {
                    theme::divider(ui, "Display");
                    changed |= self.display_picker(ui);
                    if self.target_monitor.is_some_and(|i| self.monitors.iter().any(|m| m.index == i && m.primary)) {
                        row(ui, "", |ui| { theme::pill(ui, theme::Tone::Warning, icon::ALERT, "Output is on the primary display"); });
                    }
                    theme::toggle(ui, &mut self.output_visible, "Output window open");
                    row(ui, "", |ui| {
                        if theme::button(ui, theme::Kind::Secondary, icon::MONITOR, "Re-place Output").on_hover_text("Move the output window back to full screen on its display").clicked() {
                            self.output_placed_on = None;
                        }
                    });
                    theme::divider(ui, "Background colour");
                    row(ui, "Colour", |ui| { ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().interact_size.x = 44.0;
                        for (name, rgb) in KEY_COLORS {
                            if swatch(ui, *rgb, self.cfg.captions.key_color == *rgb).on_hover_text(*name).clicked() {
                                self.cfg.captions.key_color = *rgb;
                                style_changed = true;
                            }
                        }
                        let mut rgb = self.cfg.captions.key_color;
                        if ui.color_edit_button_srgb(&mut rgb).on_hover_text("Custom Colour").changed() {
                            self.cfg.captions.key_color = rgb;
                            style_changed = true;
                        }
                    }); });
                    row(ui, "", |ui| {
                        let [r, g, b] = self.cfg.captions.key_color;
                        ui.add(egui::Label::new(RichText::new(format!("#{r:02X}{g:02X}{b:02X}  ·  green or blue for a chroma key, black for a luma key")).size(13.0).color(theme::t(ui).muted)).wrap());
                    });
                    theme::divider(ui, "Hide and show");
                    row(ui, "Fade time", |ui| style_changed |= ui.add(egui::Slider::new(&mut self.cfg.captions.fade_ms, 0..=2000).suffix(" ms")).on_hover_text("0 cuts instantly").changed());
                    theme::label(ui, "Use Test Pattern in the action bar to line up the frame and tune the keyer.");
                }
                Tab::Engine => {
                    theme::divider(ui, "Models");
                    for id in crate::models::PackId::ALL {
                        self.model_row(ui, id);
                    }
                    let missing: Vec<_> = crate::models::PackId::ALL.into_iter().filter(|p| !self.model_ok(*p)).collect();
                    if missing.len() > 1 && !self.models.busy() {
                        let mb: u32 = missing.iter().map(|p| p.size_mb()).sum();
                        if theme::button(ui, theme::Kind::Secondary, icon::JUMP_DOWN, &format!("Download all missing ({:.1} GB)", mb as f32 / 1000.0)).clicked() {
                            self.start_download(ui.ctx(), &missing, false);
                        }
                    }
                    theme::label(ui, &format!("Models live in {}", crate::config::resolve("models").display()));
                    theme::divider(ui, "Recognition");
                    row(ui, "Engine", |ui| {
                        let mut kind = self.cfg.engine.kind;
                        egui::ComboBox::from_id_salt("eng").width(ui.available_width()).truncate().selected_text(kind.label()).show_ui(ui, |ui| {
                            for k in EngineKind::ALL {
                                ui.selectable_value(&mut kind, k, k.label());
                            }
                        });
                        if kind != self.cfg.engine.kind {
                            self.cfg.engine.kind = kind;
                            let _ = self.cmd_tx.send(Cmd::SwitchEngine(kind));
                            changed = true;
                        }
                    });
                    engine_changed |= theme::toggle(ui, &mut self.cfg.engine.second_pass, "Second pass for punctuation")
                        .on_hover_text("Parakeet re-transcribes each finished sentence and replaces it once: better punctuation and words. Adds 0.1–1 s per sentence and about 900 MB of memory.")
                        .changed();
                    changed |= theme::toggle(ui, &mut self.cfg.engine.autostart, "Start captioning on launch").changed();
                    theme::divider(ui, "Speech detection");
                    // engine settings are sent when a drag ends, not on every frame of it
                    let commit = |r: egui::Response| r.drag_stopped() || (r.changed() && !r.dragged());
                    let mut vad = false;
                    // one control: higher sensitivity = lower speech-probability threshold
                    // (timings stay at their tuned defaults; they're in the config file)
                    let mut sens = ((0.9 - self.cfg.engine.vad_threshold) / 0.8 * 100.0).round().clamp(0.0, 100.0);
                    row(ui, "Sensitivity", |ui| {
                        let r = ui.add(egui::Slider::new(&mut sens, 0.0..=100.0).suffix("%").integer());
                        let r = r.on_hover_text("Raise it if quiet speakers are missed; lower it if noise or music turns into captions");
                        if r.changed() {
                            self.cfg.engine.vad_threshold = 0.9 - sens / 100.0 * 0.8;
                        }
                        vad |= commit(r);
                    });
                    engine_changed |= vad;
                }
                Tab::Text => {
                    theme::divider(ui, "Type");
                    row(ui, "Font", |ui| {
                        let mut font = self.cfg.captions.font.clone();
                        egui::ComboBox::from_id_salt("font").width(ui.available_width()).truncate().selected_text(&font).show_ui(ui, |ui| {
                            for f in captions::FAMILIES {
                                let installed = captions::family_weights(f.name).is_some();
                                let text = if installed { RichText::new(f.name) } else { RichText::new(format!("{}  (not installed)", f.name)).weak() };
                                ui.selectable_value(&mut font, f.name.to_string(), text);
                            }
                        });
                        if font != self.cfg.captions.font {
                            self.cfg.captions.font = font;
                            style_changed = true;
                        }
                    });
                    if self.font_weights.as_ref().map(|(n, _)| n != &self.cfg.captions.font).unwrap_or(true) {
                        self.font_weights = Some((self.cfg.captions.font.clone(), captions::family_weights(&self.cfg.captions.font)));
                    }
                    let weights = self.font_weights.as_ref().and_then(|(_, w)| w.clone());
                    row(ui, "Weight", |ui| {
                        let weight = &mut self.cfg.captions.font_weight;
                        match weights {
                            Some(captions::Weights::Range(a, b)) => {
                                let mut w = (*weight).clamp(a, b);
                                let name = captions::weight_name(w);
                                if ui.add(egui::Slider::new(&mut w, a..=b).step_by(10.0)).on_hover_text(name).changed() {
                                    *weight = w;
                                    style_changed = true;
                                }
                            }
                            Some(captions::Weights::Steps(v)) if v.len() > 1 => {
                                let mut w = captions::Weights::Steps(v.clone()).nearest(*weight);
                                let opts: Vec<(u16, &str)> = v.iter().map(|x| (*x, captions::weight_name(*x))).collect();
                                if theme::segmented(ui, &mut w, &opts) {
                                    *weight = w;
                                    style_changed = true;
                                }
                            }
                            Some(captions::Weights::Steps(v)) => {
                                ui.label(v.first().map(|w| captions::weight_name(*w)).unwrap_or("Fixed"));
                            }
                            None => {
                                ui.label(RichText::new("Not installed here: using Inter").color(theme::t(ui).warning));
                            }
                        }
                    });
                    let c = &mut self.cfg.captions;
                    row(ui, "Size", |ui| style_changed |= ui.add(egui::Slider::new(&mut c.font_size_px, 24.0..=160.0).suffix(" px")).changed());
                    row(ui, "Outline", |ui| style_changed |= ui.add(egui::Slider::new(&mut c.outline_px, 0.0..=16.0).suffix(" px")).changed());
                    row(ui, "Lines", |ui| style_changed |= ui.add(egui::Slider::new(&mut c.max_lines, 1..=4)).changed());
                    theme::divider(ui, "Position");
                    let pct = |v: f64, _: std::ops::RangeInclusive<usize>| format!("{:.0}%", v * 100.0);
                    row(ui, "Position", |ui| {
                        style_changed |= ui
                            .add(egui::Slider::new(&mut c.vertical_pos, 0.5..=1.0).custom_formatter(pct))
                            .on_hover_text("Where the bottom of the captions sits, from the top of the frame. Captions grow upwards from here.")
                            .changed()
                    });
                    row(ui, "Align", |ui| {
                        style_changed |= theme::segmented(ui, &mut c.align, &[(Align::Left, "Left"), (Align::Centre, "Centre")]);
                    });
                    let mut width = 1.0 - c.safe_left - c.safe_right;
                    row(ui, "Width", |ui| {
                        if ui.add(egui::Slider::new(&mut width, 0.4..=1.0).custom_formatter(pct)).on_hover_text("Widest a caption line can be, centred in the frame").changed() {
                            c.safe_left = (1.0 - width) / 2.0;
                            c.safe_right = c.safe_left;
                            style_changed = true;
                        }
                    });
                    theme::divider(ui, "Timing");
                    row(ui, "Clear after silence", |ui| style_changed |= ui.add(egui::Slider::new(&mut c.silence_clear_secs, 1.0..=30.0).suffix(" s")).changed());
                    theme::divider(ui, "Background box");
                    style_changed |= theme::toggle(ui, &mut c.box_enabled, "Box behind text").changed();
                    ui.add_enabled_ui(c.box_enabled, |ui| {
                        row(ui, "Style", |ui| style_changed |= theme::segmented(ui, &mut c.box_style, &[(BoxStyle::Line, "Per Line"), (BoxStyle::Block, "Whole Block")]));
                        row(ui, "Colour", |ui| { ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().interact_size.x = 44.0;
                            for (name, rgb) in BOX_COLORS {
                                if swatch(ui, *rgb, c.box_color == *rgb).on_hover_text(*name).clicked() {
                                    c.box_color = *rgb;
                                    style_changed = true;
                                }
                            }
                            let mut rgb = c.box_color;
                            if ui.color_edit_button_srgb(&mut rgb).on_hover_text("Custom colour (colours close to the background are toned down so they don't key out)").changed() {
                                c.box_color = rgb;
                                style_changed = true;
                            }
                        }); });
                        row(ui, "Opacity", |ui| {
                            let mut pct = c.box_opacity * 100.0;
                            if ui.add(egui::Slider::new(&mut pct, 10.0..=100.0).suffix("%").integer()).changed() {
                                c.box_opacity = pct / 100.0;
                                style_changed = true;
                            }
                        });
                        if c.box_opacity < 0.999 {
                            theme::label(ui, "Below 100% the box is mixed with the background colour. Check it keys cleanly on the mixer.");
                        }
                    });
                }
                Tab::App => {
                    theme::divider(ui, "Companion");
                    let mut osc_changed = theme::toggle(ui, &mut self.cfg.osc.enabled, "Allow remote control").changed();
                    ui.add_enabled_ui(self.cfg.osc.enabled, |ui| {
                        let k = theme::t(ui);
                        let port = self.cfg.osc.port;
                        let addrs = self.local_addrs();
                        row(ui, "Address", |ui| {
                            ui.vertical(|ui| {
                                if addrs.is_empty() {
                                    ui.label(RichText::new(format!("No network · port {port}")).color(k.warning));
                                }
                                for a in &addrs {
                                    ui.add(egui::Label::new(RichText::new(format!("{a}  port {port}")).monospace().color(k.text)).selectable(true));
                                }
                            });
                        });
                        let clients = self.osc.clients.lock().clone();
                        row(ui, "Connected", |ui| {
                            ui.vertical(|ui| {
                                if clients.is_empty() {
                                    ui.label(RichText::new("Nothing yet").color(k.muted));
                                }
                                for c in &clients {
                                    ui.label(RichText::new(format!("{}  {}  {}", icon::CHECK, c.name, c.addr.ip())).color(k.success));
                                }
                            });
                        });
                        theme::label(ui, "In Companion, add the \"Event Engineering: Subordinate\" connection. This computer appears in its list; if not, choose Manual and enter the address above.");
                        ui.horizontal(|ui| {
                            if theme::button(ui, theme::Kind::Secondary, icon::JUMP_DOWN, "Save Companion Module").clicked() {
                                self.companion_note = Some(match save_companion_module() {
                                    Ok(p) => format!("Saved to {}. In Companion: Modules → Import module package.", p.display()),
                                    Err(e) => format!("Couldn't save: {e}"),
                                });
                            }
                        });
                        if let Some(n) = &self.companion_note {
                            theme::label(ui, n);
                        }
                        egui::CollapsingHeader::new(RichText::new("Other OSC software").color(k.muted)).id_salt("osc_more").show(ui, |ui| {
                            row(ui, "Listen port (UDP)", |ui| osc_changed |= ui.add(egui::DragValue::new(&mut self.cfg.osc.port).range(1024..=65535)).changed());
                            row(ui, "Feedback to", |ui| osc_changed |= ui.add(egui::TextEdit::singleline(&mut self.cfg.osc.feedback).hint_text("host:port, optional").desired_width(ui.available_width())).changed());
                            row(ui, "Status", |ui| {
                                ui.label(self.osc.status.lock().clone());
                            });
                            row(ui, "Last command", |ui| {
                                let last = self.osc.last.lock().clone();
                                ui.label(last.map(|(t, m)| format!("{m}  ·  {:.0} s ago", t.elapsed().as_secs_f32())).unwrap_or_else(|| "None yet".into()));
                            });
                            theme::label(ui, "No argument toggles; 1 or 0 sets on or off. The /subordinate prefix is optional.");
                            egui::Frame::new().fill(k.raised).corner_radius(6).inner_margin(10).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                // short addresses (the /subordinate prefix is optional), each with
                                // its meaning underneath, so nothing needs a wide column
                                for (a, d) in [
                                    ("/captioning [1|0]", "Start or stop captioning (also /start, /stop)"),
                                    ("/captions [1|0]", "Fade captions in or out (also /show, /hide)"),
                                    ("/freeze [1|0]", "Hold the captions on screen"),
                                    ("/testpattern [1|0]", "Test pattern"),
                                    ("/clear", "Clear the captions"),
                                    ("/status", "Reply with the current state"),
                                    ("/subscribe [port]", "Send state on every change for 60 s; renew to stay subscribed"),
                                ] {
                                    ui.label(RichText::new(a).monospace().size(13.0).color(k.text));
                                    ui.add(egui::Label::new(RichText::new(d).size(13.0).color(k.muted)).wrap());
                                    ui.add_space(4.0);
                                }
                            });
                        });
                    });
                    if osc_changed {
                        *self.osc.cfg.lock() = self.cfg.osc.clone();
                        self.mark_dirty();
                    }
                    theme::divider(ui, "Appearance");
                    row(ui, "Theme", |ui| {
                        let mut choice = self.cfg.ui.theme;
                        if theme::segmented(ui, &mut choice, &[(ThemeChoice::System, "System"), (ThemeChoice::Light, "Light"), (ThemeChoice::Dark, "Dark")]) {
                            self.cfg.ui.theme = choice;
                            apply_theme(ui.ctx(), choice);
                            self.mark_dirty();
                        }
                    });
                    row(ui, "Interface size", |ui| {
                        let mut s = self.cfg.ui.scale;
                        let opts: [(f32, &str); 5] = [(0.0, "Auto"), (1.0, "100%"), (1.15, "115%"), (1.3, "130%"), (1.5, "150%")];
                        if theme::segmented(ui, &mut s, &opts) {
                            self.cfg.ui.scale = s;
                            self.mark_dirty();
                        }
                    });
                    self.updates_section(ui);
                    theme::divider(ui, "About");
                    let k = theme::t(ui);
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(40.0), egui::Sense::hover());
                        theme::logo(ui.painter(), r);
                        ui.label(RichText::new("Subordinate").font(theme::heading_font(16.0)).color(k.text));
                        ui.label(RichText::new(format!("v{}", env!("CARGO_PKG_VERSION"))).size(13.0).color(k.muted));
                    });
                    ui.label(RichText::new(theme::TAGLINE).color(k.muted));
                    theme::label(
                        ui,
                        &format!(
                            "Settings, logs and models are kept in {}{}. Settings save automatically.",
                            crate::config::data_dir().display(),
                            if crate::config::is_portable() { " (portable: beside the app)" } else { "" }
                        ),
                    );
                    if theme::button(ui, theme::Kind::Secondary, icon::MONITOR, "Show Folder").clicked() {
                        platform::reveal(&crate::config::config_path());
                    }
                }
            });
            ui.add_space(12.0);
        });
        if changed || engine_changed || style_changed {
            self.cfg = std::mem::take(&mut self.cfg).sanitized();
            self.mark_dirty();
        }
        if changed {
            *self.audio.selection.lock() = InputSelection { device: self.cfg.audio.device.clone(), channel: self.cfg.audio.channel };
            *self.gain.lock() = self.cfg.audio.gain_db;
            self.audio.silence_floor_db.store(self.cfg.audio.silence_floor_dbfs.to_bits(), Ordering::Relaxed);
        }
        if engine_changed {
            let _ = self.cmd_tx.send(Cmd::UpdateConfig(self.cfg.engine.clone()));
        }
        if style_changed {
            let mut sh = self.shared.lock();
            sh.cfg = self.cfg.captions.clone();
            sh.relayout = true;
        }
    }

    /// Output preview at the output's aspect ratio, centred, at most `max_h` tall, with a tally
    /// border; the state shows in the heading row so it never covers the picture.
    fn preview(&mut self, ui: &mut egui::Ui, max_h: f32) {
        let k = theme::t(ui);
        let states = self.states();
        let (tone, ic, text) = states[0];
        ui.horizontal(|ui| {
            ui.set_min_height(26.0);
            theme::heading(ui, "Output");
            {
                let sh = self.shared.lock();
                let [r, g, b] = sh.cfg.key_color;
                ui.label(RichText::new(format!("{:.0} × {:.0}  ·  #{r:02X}{g:02X}{b:02X}", sh.output_px.x, sh.output_px.y)).size(13.0).color(k.muted));
            }
            if tone != theme::Tone::Live {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    theme::pill(ui, tone, ic, text);
                });
            }
        });
        let (lines, style, out_px, test, info, t) = {
            let mut sh = self.shared.lock();
            sh.step_fade();
            let style = sh.out_style();
            let out = if sh.output_px.x > 0.0 { sh.output_px } else { Vec2::new(1920.0, 1080.0) };
            let ppp = if sh.output_ppp > 0.0 { sh.output_ppp } else { 1.0 };
            let lines = {
                let m = measure_fn(ui.ctx(), &style, ppp);
                screen_lines(&sh, &m, style.text_width_px(out.x))
            };
            (lines, style, out, sh.test_pattern, sh.test_info(), sh.started.elapsed().as_secs_f64())
        };
        let aspect = out_px.y / out_px.x.max(1.0);
        let avail = ui.available_width();
        let room_h = (max_h - 40.0).max(80.0);
        let w = avail.min(room_h / aspect);
        // fill the card's spare height (side-by-side layout) and centre the picture in it
        let h = if ui.available_height() > w * aspect + 1.0 { ui.available_height().min(room_h.max(w * aspect)) } else { w * aspect };
        let (row_rect, _) = ui.allocate_exact_size(Vec2::new(avail, h), egui::Sense::hover());
        let rect = egui::Rect::from_center_size(row_rect.center(), Vec2::new(w, w * aspect));
        let scale = out_px.x / rect.width();
        self.preview_motion.update(&lines, self.cfg.captions.rollup_ms, !test);
        let painter = ui.painter_at(rect);
        captions::draw(&painter, rect, &lines, &mut self.preview_motion, &style, scale, ui.ctx().pixels_per_point());
        if test {
            captions::draw_test_pattern(&painter, rect, &style, scale, &info, t);
        }
        // tally border (control window only, never on the output)
        ui.painter().rect_stroke(rect, 0.0, egui::Stroke::new(3.0, theme::tone_color(ui, &tone)), egui::StrokeKind::Outside);
        if self.preview_motion.animating() || test || (style.alpha > 0.0 && style.alpha < 1.0) {
            ui.ctx().request_repaint();
        }
    }

    fn transcript(&mut self, ui: &mut egui::Ui) {
        let k = theme::t(ui);
        // copy out so the shared lock isn't held while laying out text
        let (lines, partial, running, show) = {
            let sh = self.shared.lock();
            // a sentence's closing punctuation can arrive at the head of the next partial
            let lead = sh.partial.split_whitespace().next().is_some_and(|w| captions::is_punct_only(w) && captions::ends_sentence(w));
            let after = lead || sh.transcript.back().and_then(|t| t.split_whitespace().last()).is_some_and(captions::ends_sentence);
            let p = sh.partial.trim_start_matches(|c: char| c.is_ascii_punctuation() || c.is_whitespace());
            let p = captions::sentence_case(&crate::numbers::format_text(p), after);
            (sh.transcript.iter().cloned().collect::<Vec<_>>(), p, sh.running, sh.show)
        };
        ui.horizontal(|ui| {
            theme::heading(ui, "Transcript");
            if !show {
                ui.label(RichText::new(format!("{}  Captions hidden, still transcribing", icon::CAPTIONS_OFF)).size(13.0).color(k.warning));
            }
            // text size: a small A and a large A, as in a reader app
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let cur = self.cfg.ui.transcript_size.clamp(12.0, 32.0);
                let mut step = |ui: &mut egui::Ui, px: f32, delta: f32, tip: &str| {
                    let b = egui::Button::new(RichText::new("A").size(px).color(k.text)).min_size(Vec2::new(30.0, 28.0)).corner_radius(6);
                    let next = (cur + delta).clamp(12.0, 32.0);
                    let r = ui.add_enabled(next != cur, b).on_hover_text(format!("{tip} ({next:.0} pt)"));
                    if r.clicked() {
                        self.cfg.ui.transcript_size = next;
                        self.mark_dirty();
                    }
                };
                step(ui, 18.0, 2.0, "Larger transcript text");
                step(ui, 12.0, -2.0, "Smaller transcript text");
            });
        });
        let ts = self.cfg.ui.transcript_size.clamp(12.0, 32.0);
        let mut area = egui::ScrollArea::vertical().id_salt("tr").stick_to_bottom(true).auto_shrink([false, false]);
        if std::mem::take(&mut self.jump_latest) {
            area = area.vertical_scroll_offset(f32::MAX);
        }
        let out = area.show(ui, |ui| {
            ui.set_max_width(ui.available_width().min(ts * 45.0));
            if lines.is_empty() && partial.is_empty() {
                // an app note (icon, small, muted), so it can't be mistaken for transcribed speech
                let (ic, msg) = if running { (icon::MIC, "Waiting for speech: the transcript fills in here") } else { (icon::STOP, "Not captioning. Press Start Captioning to begin.") };
                ui.label(RichText::new(format!("{ic}  {msg}")).size(13.0).color(k.muted));
            }
            for l in &lines {
                ui.label(RichText::new(l).size(ts).color(k.text));
            }
            if !partial.is_empty() {
                ui.label(RichText::new(partial).size(ts).color(k.muted));
            }
        });
        let at_bottom = out.state.clamped_offset().y + out.inner_rect.height() >= out.content_size.y - 8.0;
        if !at_bottom {
            let r = egui::Rect::from_min_size(out.inner_rect.right_bottom() - Vec2::new(160.0, 44.0), Vec2::new(150.0, 36.0));
            if ui.put(r, |ui: &mut egui::Ui| theme::button(ui, theme::Kind::Secondary, icon::JUMP_DOWN, "Jump To Latest")).clicked() {
                self.jump_latest = true;
            }
        }
    }

    /// One quiet line of stats (right to left), fixed-width digits so it doesn't wobble; details on hover.
    fn stats_line(&mut self, ui: &mut egui::Ui, st: &Stats) {
        let k = theme::t(ui);
        let (cpu, mem) = *self.sys.lock();
        let (mean, p95, _) = st.latency_summary();
        let up = self.started.elapsed().as_secs();
        let reconnects = self.audio.reconnects.load(Ordering::Relaxed) as u64;
        let dropped = self.audio.dropped_chunks.load(Ordering::Relaxed) as u64;
        let faults = st.restarts + st.overruns + reconnects + dropped;
        let osc = self.osc.status.lock().clone();
        let mut parts = vec![format!("RTF {:.2}", st.rtf), format!("CPU {cpu:.0}%"), format!("{:.1} GB", mem / 1024.0), format!("{}:{:02}:{:02}", up / 3600, (up / 60) % 60, up % 60)];
        if faults > 0 {
            parts.push(format!("{faults} faults"));
        }
        if let Some(port) = osc.strip_prefix("Listening on UDP ") {
            parts.push(format!("OSC {port}"));
        }
        let col = if faults > 0 { k.warning } else { k.muted };
        ui.label(RichText::new(parts.join("  ")).monospace().size(13.0).color(col)).on_hover_ui(|ui| {
            egui::Grid::new("stats_tip").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                for (a, b) in [
                    ("Engine", st.engine_name.clone()),
                    ("Speech to final", format!("last {:.0} ms, mean {mean:.0} ms, p95 {p95:.0} ms", st.last_latency_ms)),
                    ("Real-time factor", format!("{:.2} (below 1 keeps up)", st.rtf)),
                    ("Queue", format!("{:.0} ms", st.queue_lag_ms)),
                    ("Detector", format!("{} {:.2}", if st.vad_speech { "speech" } else { "quiet" }, st.vad_prob)),
                    ("CPU, memory", format!("{cpu:.0}%, {:.1} GB", mem / 1024.0)),
                    ("Uptime", format!("{}:{:02}:{:02}", up / 3600, (up / 60) % 60, up % 60)),
                    ("Faults", format!("engine restarts {}, overruns {}, audio reconnects {reconnects}, dropped chunks {dropped}", st.restarts, st.overruns)),
                    ("OSC", osc.clone()),
                ] {
                    ui.label(RichText::new(a).color(k.muted));
                    ui.label(b);
                    ui.end_row();
                }
            });
        });
        ui.label(RichText::new(icon::ACTIVITY).size(14.0).color(col));
        ui.label(RichText::new(&st.engine_name).size(13.0).color(k.muted));
    }
}

impl eframe::App for ControlApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        {
            let mut sh = self.shared.lock();
            pump(&mut sh, ctx);
        }
        let fk = (self.cfg.captions.font.clone(), self.cfg.captions.font_weight);
        if self.fonts_key != fk {
            self.fonts_key = fk;
            captions::install_fonts(ctx, &self.fonts_key.0, self.fonts_key.1);
            self.shared.lock().relayout = true;
        }
        self.hotkeys(ctx);
        self.manage_output(ctx);
        // background update check: only ever offers, never installs
        if self.cfg.updates.check && Instant::now() >= self.next_update_check {
            self.next_update_check = Instant::now() + Duration::from_secs(6 * 3600);
            let c = ctx.clone();
            self.updater.check(&self.cfg.updates.url, true, move || c.request_repaint());
        }
        if let Some(t) = self.dirty_since {
            if t.elapsed() > Duration::from_secs(1) {
                self.dirty_since = None;
                match self.cfg.save() {
                    Ok(()) => tracing::info!("settings saved"),
                    Err(e) => tracing::error!("settings save failed: {e}"),
                }
            }
        }
        ctx.request_repaint_after(Duration::from_millis(50));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.apply_zoom(ui.ctx());
        self.take_shots(ui.ctx());
        let k = theme::t(ui);
        // the clear colour is the key colour (shared with the output), so cover it everywhere here
        ui.painter().rect_filled(ui.max_rect(), 0.0, k.bg);
        let bar = |v: i8| egui::Frame::new().fill(k.surface).inner_margin(egui::Margin::symmetric(16, v)).stroke(egui::Stroke::new(1.0, k.border));
        egui::Panel::top("header").frame(bar(8)).show_separator_line(false).show(ui, |ui| self.header(ui));
        egui::Panel::top("actions").frame(bar(10)).show_separator_line(false).show(ui, |ui| self.actions(ui));
        if self.cfg.ui.settings_open {
            // fixed width: content never stretches the panel (it's clipped instead); only dragging
            // the left edge changes it, and that width is remembered
            let width = self.cfg.ui.settings_width.clamp(380.0, 620.0);
            let panel = egui::Panel::right("settings")
                .exact_size(width)
                .resizable(false)
                .show_separator_line(false)
                .frame(egui::Frame::new().fill(k.surface).inner_margin(egui::Margin::symmetric(14, 10)).stroke(egui::Stroke::new(1.0, k.border)))
                .show(ui, |ui| {
                    ui.set_clip_rect(ui.max_rect());
                    self.settings(ui)
                });
            let edge = panel.response.rect;
            let grip = egui::Rect::from_min_max(egui::pos2(edge.left() - 4.0, edge.top()), egui::pos2(edge.left() + 4.0, edge.bottom()));
            let drag = ui.interact(grip, ui.scope_id().with("settings_resize"), egui::Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            if drag.hovered() || drag.dragged() {
                ui.painter().vline(edge.left(), edge.y_range(), egui::Stroke::new(2.0, k.accent));
            }
            if drag.dragged() {
                self.cfg.ui.settings_width = (width - drag.drag_delta().x).clamp(380.0, 620.0);
            }
            if drag.drag_stopped() {
                self.mark_dirty();
            }
        }
        self.poll_models();
        let no_audio = self.shared.lock().running && self.audio.secs_without_signal() > self.cfg.audio.no_audio_warn_secs;
        egui::CentralPanel::default().frame(egui::Frame::new().fill(k.bg)).show(ui, |ui| {
            // the meter strip lives inside the central area (not a panel of its own), so it never
            // covers the settings panel's drag edge
            let full = ui.max_rect();
            let strip = egui::Rect::from_min_max(egui::pos2(full.right() - 60.0, full.top()), full.max);
            ui.painter().rect_filled(strip, 0.0, k.surface);
            ui.painter().vline(strip.left(), strip.y_range(), egui::Stroke::new(1.0, k.border));
            ui.scope_builder(egui::UiBuilder::new().max_rect(strip.shrink2(Vec2::new(6.0, 12.0))), |ui| {
                let speech = self.stats.lock().vad_speech;
                let peak = self.audio.peak_db();
                let now = Instant::now();
                // peak hold: 1.5 s, then fall at 20 dB/s
                let (held, at) = self.peak_hold;
                let decayed = held - (now.duration_since(at).as_secs_f32() - 1.5).max(0.0) * 20.0;
                self.peak_hold = if peak >= decayed { (peak, now) } else { (held, at) };
                // RMS ballistics: instant rise, 24 dB/s fall
                let (s, t) = self.rms_smooth;
                let rms = self.audio.rms_db();
                let fall = s - now.duration_since(t).as_secs_f32() * 24.0;
                let shown = rms.max(fall);
                self.rms_smooth = (shown, now);
                level_meter(ui, peak, shown, decayed.max(peak), self.cfg.audio.silence_floor_dbfs, speech, no_audio);
            });
            let content = egui::Rect::from_min_max(full.min, egui::pos2(strip.left(), full.bottom())).shrink(16.0);
            ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| self.main_area(ui));
        });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.stop.store(true, Ordering::Relaxed);
        platform::keep_awake(false);
        let _ = self.cfg.save();
    }

    fn clear_color(&self, _v: &egui::Visuals) -> [f32; 4] {
        // shared by all windows: the output must never show anything but the key colour behind text
        let c = Color32::from_rgb(self.cfg.captions.key_color[0], self.cfg.captions.key_color[1], self.cfg.captions.key_color[2]);
        egui::Rgba::from(c).to_array()
    }
}

fn apply_theme(ctx: &egui::Context, choice: ThemeChoice) {
    ctx.set_theme(match choice {
        ThemeChoice::System => egui::ThemePreference::System,
        ThemeChoice::Light => egui::ThemePreference::Light,
        ThemeChoice::Dark => egui::ThemePreference::Dark,
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Input,
    Output,
    Engine,
    Text,
    App,
}

impl Tab {
    const ALL: [Tab; 5] = [Tab::Input, Tab::Output, Tab::Engine, Tab::Text, Tab::App];
    fn icon(self) -> &'static str {
        match self {
            Tab::Input => icon::MIC,
            Tab::Output => icon::MONITOR,
            Tab::Engine => icon::CPU,
            Tab::Text => icon::TYPE,
            Tab::App => icon::SLIDERS,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Tab::Input => "Input",
            Tab::Output => "Output",
            Tab::Engine => "Engine",
            Tab::Text => "Text",
            Tab::App => "App",
        }
    }
}

fn swatch(ui: &mut egui::Ui, rgb: [u8; 3], selected: bool) -> egui::Response {
    let k = theme::t(ui);
    let (r, resp) = ui.allocate_exact_size(egui::vec2(theme::CONTROL_H - 4.0, theme::CONTROL_H - 4.0), egui::Sense::click());
    ui.painter().rect_filled(r.shrink(3.0), 4.0, Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
    let stroke = if selected { egui::Stroke::new(2.0, k.accent_text) } else { egui::Stroke::new(1.0, k.control) };
    ui.painter().rect_stroke(r.shrink(1.0), 5.0, stroke, egui::StrokeKind::Inside);
    theme::focus_ring(ui, &resp, r, 5.0);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Settings row: fixed label column, control fills the rest (sliders get a fixed-width value box).
const LABEL_W: f32 = 140.0;

fn row(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    let muted = theme::t(ui).muted;
    // everything is sized from the width actually available, so a narrow panel squeezes the
    // slider rail rather than pushing the value box (or the label) out of the panel
    let total = ui.available_width();
    let label_w = LABEL_W.min(total * 0.34);
    ui.horizontal(|ui| {
        ui.set_min_height(theme::CONTROL_H);
        ui.set_max_width(total);
        let (r, _) = ui.allocate_exact_size(Vec2::new(label_w, theme::CONTROL_H), egui::Sense::hover());
        let font = egui::FontId::proportional(13.0);
        let g = ui.painter().layout(label.to_string(), font, muted, label_w - 6.0);
        ui.painter().galley(egui::Pos2::new(r.left(), r.center().y - g.size().y / 2.0), g, muted);
        let gap = ui.spacing().item_spacing.x;
        let rest = total - label_w - gap;
        let value_w = 84.0;
        let sp = ui.spacing_mut();
        sp.interact_size.x = value_w;
        sp.slider_width = (rest - value_w - gap * 2.0).max(40.0);
        add(ui);
    });
}

/// Full-height vertical input meter: speech light on top, dBFS scale, RMS bar with peak line,
/// peak hold and a tick at the signal floor, readout at the bottom.
fn level_meter(ui: &mut egui::Ui, peak_db: f32, rms_db: f32, hold_db: f32, floor_db: f32, speech: bool, no_audio: bool) {
    let k = theme::t(ui);
    let full = ui.available_rect_before_wrap();
    ui.allocate_rect(full, egui::Sense::hover())
        .on_hover_text(format!("Input peak {peak_db:.0} dBFS, RMS {rms_db:.0} dBFS{}{}", if speech { ", speech" } else { "" }, if no_audio { ". No audio!" } else { "" }));
    let p = ui.painter_at(full.expand(2.0));
    let cx = full.center().x;
    let top_col = if no_audio { k.warning } else if speech { k.accent_text } else { k.muted };
    p.text(egui::pos2(cx, full.top() + 8.0), egui::Align2::CENTER_CENTER, if no_audio { icon::ALERT } else { icon::MIC }, egui::FontId::proportional(16.0), top_col);
    p.circle_filled(egui::pos2(cx, full.top() + 26.0), 4.0, if speech { k.accent_text } else { k.border });
    let bar = egui::Rect::from_min_max(egui::pos2(full.right() - 20.0, full.top() + 40.0), egui::pos2(full.right() - 2.0, full.bottom() - 26.0));
    let norm = |db: f32| ((db + 60.0) / 60.0).clamp(0.0, 1.0);
    let y = |db: f32| bar.bottom() - bar.height() * norm(db);
    p.rect_filled(bar, 3.0, k.raised);
    // green to -12, amber to -3, red above
    let level = y(rms_db);
    for (lo, hi, col) in [(-60.0, -12.0, k.success), (-12.0, -3.0, k.warning), (-3.0, 0.0, k.danger)] {
        let top = y(hi).max(level);
        let bottom = y(lo);
        if top < bottom {
            p.rect_filled(egui::Rect::from_min_max(egui::pos2(bar.left(), top), egui::pos2(bar.right(), bottom)), 2.0, col);
        }
    }
    let line = |db: f32, col: Color32, w: f32| p.line_segment([egui::pos2(bar.left() - 2.0, y(db)), egui::pos2(bar.right() + 2.0, y(db))], egui::Stroke::new(w, col));
    line(peak_db, k.text, 2.0);
    if hold_db > -59.0 {
        line(hold_db, if hold_db > -3.0 { k.danger } else { k.muted }, 1.5);
    }
    if floor_db > -60.0 {
        let yy = y(floor_db);
        p.line_segment([egui::pos2(bar.left(), yy), egui::pos2(bar.right(), yy)], egui::Stroke::new(1.0, k.danger.gamma_multiply(0.8)));
    }
    for db in [0.0, -6.0, -12.0, -18.0, -24.0, -36.0, -48.0] {
        let yy = y(db);
        p.line_segment([egui::pos2(bar.left() - 5.0, yy), egui::pos2(bar.left() - 2.0, yy)], egui::Stroke::new(1.0, k.control));
        p.text(egui::pos2(bar.left() - 7.0, yy), egui::Align2::RIGHT_CENTER, format!("{}", -(db as i32)), egui::FontId::proportional(12.0), k.muted);
    }
    p.text(egui::pos2(cx, full.bottom() - 8.0), egui::Align2::CENTER_CENTER, if peak_db < -90.0 { "–".to_string() } else { format!("{peak_db:.0}") }, egui::FontId::monospace(13.0), if peak_db > -3.0 { k.danger } else { k.muted });
}

/// Show actions, in action-bar and hotkey order (F5..F9, Cmd+1..5).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Act {
    Running,
    Captions,
    Freeze,
    Clear,
    Test,
}

impl Act {
    const ALL: [Act; 5] = [Act::Running, Act::Captions, Act::Freeze, Act::Clear, Act::Test];
    fn shortcut_text(self) -> String {
        let h = self.hint();
        if cfg!(target_os = "macos") {
            format!("{}{} or F{}", icon::COMMAND, h.n, h.f)
        } else {
            format!("F{} or Ctrl+{}", h.f, h.n)
        }
    }

    fn hint(self) -> theme::KeyHint {
        let n = Act::ALL.iter().position(|a| *a == self).unwrap_or(0) as u8 + 1;
        theme::KeyHint { f: n + 4, n }
    }
}

fn fkey(n: u8) -> Key {
    match n {
        5 => Key::F5,
        6 => Key::F6,
        7 => Key::F7,
        8 => Key::F8,
        9 => Key::F9,
        _ => Key::F10,
    }
}

fn num_key(n: u8) -> Key {
    match n {
        1 => Key::Num1,
        2 => Key::Num2,
        3 => Key::Num3,
        4 => Key::Num4,
        5 => Key::Num5,
        _ => Key::Num6,
    }
}

fn spawn_sysmon(out: Arc<Mutex<(f32, f32)>>, stop: Arc<AtomicBool>) {
    std::thread::Builder::new()
        .name("sysmon".into())
        .spawn(move || {
            use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
            let Ok(mut sys) = System::new() else { return };
            let Ok(pid) = sysinfo::get_current_pid() else { return };
            let ncpu = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f32;
            while !stop.load(Ordering::Relaxed) {
                sys.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), false, ProcessRefreshKind::nothing().with_cpu().with_memory());
                if let Some(p) = sys.process(pid) {
                    *out.lock() = (p.cpu_usage() / ncpu, p.memory() as f32 / 1_048_576.0);
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        })
        .ok();
}

pub fn run(cfg: Config, play: Option<String>) -> anyhow::Result<()> {
    let opts = eframe::NativeOptions {
        viewport: ViewportBuilder::default().with_title("Subordinate — Caption Control").with_icon(std::sync::Arc::new(theme::window_icon())).with_inner_size([1280.0, 800.0]).with_min_inner_size([900.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native("Subordinate", opts, Box::new(move |cc| Ok(Box::new(ControlApp::new(cc, cfg, play)))))
        .map_err(|e| anyhow::anyhow!("GUI error: {e}"))
}

/// Minimal RGBA PNG writer for the review screenshots.
fn write_png(path: &std::path::Path, w: usize, h: usize, rgba: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut crc = flate2::Crc::new();
        crc.update(kind);
        crc.update(data);
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        out.extend_from_slice(&crc.sum().to_be_bytes());
    }
    let mut raw = Vec::with_capacity((w * 4 + 1) * h);
    for row in rgba.chunks(w * 4) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    z.write_all(&raw)?;
    let idat = z.finish()?;
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &idat);
    chunk(&mut out, b"IEND", &[]);
    std::fs::write(path, out)
}

/// The Companion module, built by scripts/build-companion.sh.
const COMPANION_MODULE: &[u8] = include_bytes!("../assets/companion/subordinate-companion.tgz");

/// Write the Companion module to Downloads and show it in Finder / Explorer.
fn save_companion_module() -> std::io::Result<std::path::PathBuf> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let dir = [home.join("Downloads"), home.clone()].into_iter().find(|d| d.is_dir()).unwrap_or(home);
    let path = dir.join(format!("subordinate-companion-{}.tgz", env!("CARGO_PKG_VERSION")));
    std::fs::write(&path, COMPANION_MODULE)?;
    platform::reveal(&path);
    Ok(path)
}
