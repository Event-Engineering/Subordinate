//! Control window (laptop screen) and the keyed caption output window (HDMI).

use crate::audio::{self, AudioChunk, AudioShared, InputSelection};
use crate::captions::{self, CaptionModel, Rollup, Style};
use crate::config::{Config, EngineKind};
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
    pub rollup: Rollup,
    pub events: Receiver<CaptionEvent>,
    pub blank: bool,
    pub frozen: bool,
    pub running: bool,
    pub output_px: Vec2,
    pub output_ppp: f32,
    pub transcript: VecDeque<String>,
    pub partial: String,
    pub relayout: bool,
}

fn measure_fn<'a>(ctx: &'a egui::Context, style: &'a Style, ppp: f32) -> impl Fn(&str) -> f32 + 'a {
    let font = captions::font_id(ppp, style);
    move |t: &str| ctx.fonts_mut(|f| f.layout_no_wrap(t.to_string(), font.clone(), Color32::WHITE).size().x) * ppp
}

/// Drain engine events into the on-air model. Called from whichever window repaints first.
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
                if !text.is_empty() {
                    if sh.transcript.len() >= TRANSCRIPT_KEEP {
                        sh.transcript.pop_front();
                    }
                    sh.transcript.push_back(text.clone());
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
    let style = Style::from(&sh.cfg);
    let width = style.text_width_px(sh.output_px.x);
    let lines = if sh.blank {
        Vec::new()
    } else {
        let m = measure_fn(&ctx, &style, ppp);
        sh.model.display_lines(&m, width)
    };
    let bottom = lines.last().map(|l| l.index);
    let rollup_ms = sh.cfg.rollup_ms;
    let off = sh.rollup.update(bottom, rollup_ms);
    captions::draw(ui.painter(), rect, &lines, off, &style, ppp, ppp);
    ctx.set_cursor_icon(egui::CursorIcon::None);
    if sh.rollup.animating() {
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
    preview_rollup: Rollup,
    fonts_key: String,
    stop: Arc<AtomicBool>,
}

impl ControlApp {
    pub fn new(cc: &eframe::CreationContext<'_>, cfg: Config, play: Option<String>) -> Self {
        captions::install_fonts(&cc.egui_ctx, &cfg.captions.font);
        cc.egui_ctx.set_visuals(egui::Visuals::dark());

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
        pipeline::spawn_engine_thread(cfg.engine.clone(), gain.clone(), audio_rx, cmd_rx, ev_tx, stats.clone(), stop.clone(), on_event);
        let running = cfg.engine.autostart;
        let _ = cmd_tx.send(Cmd::SetRunning(running));

        let sys = Arc::new(Mutex::new((0f32, 0f32)));
        spawn_sysmon(sys.clone(), stop.clone());
        platform::keep_awake(true);

        let shared = Arc::new(Mutex::new(OnAir {
            cfg: cfg.captions.clone(),
            model: CaptionModel::default(),
            rollup: Rollup::default(),
            events: ev_rx,
            blank: false,
            frozen: false,
            running,
            output_px: Vec2::ZERO,
            output_ppp: 1.0,
            transcript: VecDeque::new(),
            partial: String::new(),
            relayout: false,
        }));
        let fonts_key = cfg.captions.font.clone();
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
            preview_rollup: Rollup::default(),
            fonts_key,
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

    fn set_running(&mut self, r: bool) {
        self.shared.lock().running = r;
        let _ = self.cmd_tx.send(Cmd::SetRunning(r));
        let mut sh = self.shared.lock();
        sh.model.clear();
    }

    fn hotkeys(&mut self, ctx: &egui::Context) {
        let (f5, f6, f7, f8) = ctx.input(|i| (i.key_pressed(Key::F5), i.key_pressed(Key::F6), i.key_pressed(Key::F7), i.key_pressed(Key::F8)));
        if f5 {
            let r = !self.shared.lock().running;
            self.set_running(r);
        }
        if f6 {
            self.toggle_freeze();
        }
        if f7 {
            self.shared.lock().model.clear();
        }
        if f8 {
            let mut sh = self.shared.lock();
            sh.blank = !sh.blank;
        }
    }

    fn toggle_freeze(&mut self) {
        let mut sh = self.shared.lock();
        sh.frozen = !sh.frozen;
        if !sh.frozen {
            sh.model.clear();
        }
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

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let (running, frozen, blank) = {
            let sh = self.shared.lock();
            (sh.running, sh.frozen, sh.blank)
        };
        let st = self.stats.lock().clone();
        let no_audio = self.audio.secs_without_signal() > self.cfg.audio.no_audio_warn_secs;
        ui.horizontal(|ui| {
            let (txt, col) = if running { ("● CAPTIONING", Color32::from_rgb(220, 40, 40)) } else { ("■ STOPPED", Color32::GRAY) };
            ui.label(RichText::new(txt).size(22.0).strong().color(col));
            ui.separator();
            if ui.add(egui::Button::new(RichText::new(if running { "Stop  [F5]" } else { "Start  [F5]" }).size(16.0))).clicked() {
                self.set_running(!running);
            }
            if ui.add(egui::Button::new(RichText::new("Freeze  [F6]").size(16.0)).selected(frozen)).clicked() {
                self.toggle_freeze();
            }
            if ui.add(egui::Button::new(RichText::new("Clear  [F7]").size(16.0))).clicked() {
                self.shared.lock().model.clear();
            }
            if ui.add(egui::Button::new(RichText::new("Blank to green  [F8]").size(16.0)).selected(blank)).clicked() {
                self.shared.lock().blank = !blank;
            }
            ui.separator();
            if no_audio {
                ui.label(RichText::new(" NO AUDIO ").size(22.0).strong().color(Color32::WHITE).background_color(Color32::from_rgb(200, 0, 0)));
            }
            if frozen {
                ui.label(RichText::new(" FROZEN ").size(18.0).strong().color(Color32::BLACK).background_color(Color32::YELLOW));
            }
            if blank {
                ui.label(RichText::new(" BLANK ").size(18.0).strong().color(Color32::BLACK).background_color(Color32::LIGHT_BLUE));
            }
            if self.target_monitor.is_none() {
                ui.label(RichText::new(" OUTPUT DISPLAY MISSING ").size(18.0).strong().color(Color32::WHITE).background_color(Color32::from_rgb(160, 80, 0)));
            }
            if st.engine_status.starts_with("load") || st.engine_status.starts_with("restart") {
                ui.label(RichText::new(format!(" ENGINE: {} ", st.engine_status)).color(Color32::BLACK).background_color(Color32::from_rgb(255, 170, 0)));
            }
        });
        ui.add_space(4.0);
        level_meter(ui, self.audio.peak_db(), self.audio.rms_db(), st.vad_speech);
    }

    fn settings(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        let mut engine_changed = false;
        let mut style_changed = false;
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.heading("Audio input");
            let cur = if self.cfg.audio.device.is_empty() { "<system default>".to_string() } else { self.cfg.audio.device.clone() };
            egui::ComboBox::from_id_salt("dev").width(260.0).selected_text(cur).show_ui(ui, |ui| {
                if ui.selectable_label(self.cfg.audio.device.is_empty(), "<system default>").clicked() {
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
            ui.horizontal(|ui| {
                if ui.button("Rescan devices").clicked() {
                    self.devices = audio::list_input_devices();
                }
                ui.label(format!("status: {}", self.audio.status.lock()));
            });
            let nch = self.audio.device_channels.load(Ordering::Relaxed).max(1) as u16;
            let ch_label = |c: u16| if c == 0 { "Mix all channels".to_string() } else { format!("Channel {c}") };
            egui::ComboBox::from_id_salt("ch").selected_text(ch_label(self.cfg.audio.channel)).show_ui(ui, |ui| {
                for c in 0..=nch.max(self.cfg.audio.channel) {
                    if ui.selectable_label(self.cfg.audio.channel == c, ch_label(c)).clicked() {
                        self.cfg.audio.channel = c;
                        changed = true;
                    }
                }
            });
            ui.label(format!("{} ch @ {} Hz", nch, self.audio.device_rate.load(Ordering::Relaxed)));
            changed |= ui.add(egui::Slider::new(&mut self.cfg.audio.gain_db, -12.0..=24.0).text("gain dB")).changed();
            changed |= ui.add(egui::Slider::new(&mut self.cfg.audio.no_audio_warn_secs, 1.0..=60.0).text("NO AUDIO after s")).changed();
            changed |= ui.add(egui::Slider::new(&mut self.cfg.audio.silence_floor_dbfs, -90.0..=-20.0).text("signal floor dBFS")).changed();

            ui.separator();
            ui.heading("Output display");
            let cur = self.monitors.iter().find(|m| Some(m.index) == self.target_monitor).map(|m| m.label()).unwrap_or_else(|| format!("{} (not connected)", self.cfg.captions.display_index));
            egui::ComboBox::from_id_salt("mon").width(260.0).selected_text(cur).show_ui(ui, |ui| {
                for m in self.monitors.clone() {
                    if ui.selectable_label(Some(m.index) == self.target_monitor, m.label()).clicked() {
                        self.cfg.captions.display_index = m.index;
                        self.cfg.captions.display_name = m.name.clone();
                        self.output_placed_on = None;
                        self.resolve_monitor();
                        changed = true;
                    }
                }
            });
            if self.target_monitor.is_some_and(|i| self.monitors.iter().any(|m| m.index == i && m.primary)) {
                ui.colored_label(Color32::YELLOW, "Warning: output is on the primary display.");
            }
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.output_visible, "Output window open");
                if ui.button("Re-place output").clicked() {
                    self.output_placed_on = None;
                }
            });

            ui.separator();
            ui.heading("Engine");
            let mut kind = self.cfg.engine.kind;
            egui::ComboBox::from_id_salt("eng").width(260.0).selected_text(kind.label()).show_ui(ui, |ui| {
                for k in EngineKind::ALL {
                    ui.selectable_value(&mut kind, k, k.label());
                }
            });
            if kind != self.cfg.engine.kind {
                self.cfg.engine.kind = kind;
                let _ = self.cmd_tx.send(Cmd::SwitchEngine(kind));
                changed = true;
            }
            engine_changed |= ui.add(egui::Slider::new(&mut self.cfg.engine.vad_threshold, 0.1..=0.9).text("VAD threshold")).changed();
            engine_changed |= ui.add(egui::Slider::new(&mut self.cfg.engine.vad_hangover_ms, 200..=2000).text("end-of-speech ms")).changed();
            engine_changed |= ui.add(egui::Slider::new(&mut self.cfg.engine.vad_min_speech_ms, 32..=600).text("min speech ms")).changed();
            engine_changed |= ui.add(egui::Slider::new(&mut self.cfg.engine.vad_preroll_ms, 0..=1000).text("pre-roll ms")).changed();
            ui.checkbox(&mut self.cfg.engine.autostart, "Start captioning on launch").changed().then(|| changed = true);

            ui.separator();
            ui.heading("Caption style");
            let mut font = self.cfg.captions.font.clone();
            egui::ComboBox::from_id_salt("font").width(260.0).selected_text(&font).show_ui(ui, |ui| {
                for (n, _) in captions::FONT_CHOICES {
                    ui.selectable_value(&mut font, n.to_string(), *n);
                }
            });
            if font != self.cfg.captions.font {
                self.cfg.captions.font = font;
                style_changed = true;
            }
            let c = &mut self.cfg.captions;
            style_changed |= ui.add(egui::Slider::new(&mut c.font_size_px, 24.0..=160.0).text("font size px")).changed();
            style_changed |= ui.add(egui::Slider::new(&mut c.outline_px, 0.0..=16.0).text("outline px")).changed();
            style_changed |= ui.add(egui::Slider::new(&mut c.line_spacing, 0.9..=1.8).text("line spacing")).changed();
            style_changed |= ui.add(egui::Slider::new(&mut c.vertical_pos, 0.5..=1.0).text("vertical position")).changed();
            style_changed |= ui.add(egui::Slider::new(&mut c.max_lines, 1..=4).text("lines")).changed();
            style_changed |= ui.add(egui::Slider::new(&mut c.safe_left, 0.0..=0.3).text("safe left")).changed();
            style_changed |= ui.add(egui::Slider::new(&mut c.safe_right, 0.0..=0.3).text("safe right")).changed();
            style_changed |= ui.add(egui::Slider::new(&mut c.safe_top, 0.0..=0.3).text("safe top")).changed();
            style_changed |= ui.add(egui::Slider::new(&mut c.safe_bottom, 0.0..=0.3).text("safe bottom")).changed();
            style_changed |= ui.add(egui::Slider::new(&mut c.silence_clear_secs, 1.0..=30.0).text("clear after silence s")).changed();
            style_changed |= ui.add(egui::Slider::new(&mut c.rollup_ms, 0..=600).text("roll-up ms")).changed();
            ui.separator();
            if ui.button("Save settings now").clicked() {
                self.dirty_since = Some(Instant::now() - Duration::from_secs(5));
            }
            ui.label(format!("Config: {}", crate::config::config_path().display()));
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

    fn preview(&mut self, ui: &mut egui::Ui) {
        ui.heading("On-air preview");
        let (lines, style, out_px) = {
            let sh = self.shared.lock();
            let style = Style::from(&sh.cfg);
            let out = if sh.output_px.x > 0.0 { sh.output_px } else { Vec2::new(1920.0, 1080.0) };
            let ppp = if sh.output_ppp > 0.0 { sh.output_ppp } else { 1.0 };
            let lines = if sh.blank {
                Vec::new()
            } else {
                let m = measure_fn(ui.ctx(), &style, ppp);
                sh.model.display_lines(&m, style.text_width_px(out.x))
            };
            (lines, style, out)
        };
        let avail = ui.available_width().min(900.0);
        let size = Vec2::new(avail, avail * out_px.y / out_px.x.max(1.0));
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let scale = out_px.x / rect.width();
        let off = self.preview_rollup.update(lines.last().map(|l| l.index), self.cfg.captions.rollup_ms);
        captions::draw(&ui.painter_at(rect), rect, &lines, off, &style, scale, ui.ctx().pixels_per_point());
        ui.painter().rect_stroke(rect, 0.0, egui::Stroke::new(1.0, Color32::GRAY), egui::StrokeKind::Outside);
        if self.preview_rollup.animating() {
            ui.ctx().request_repaint();
        }
    }

    fn transcript(&mut self, ui: &mut egui::Ui) {
        ui.heading("Live transcript");
        let sh = self.shared.lock();
        egui::ScrollArea::vertical().id_salt("tr").max_height(220.0).stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
            for l in &sh.transcript {
                ui.label(l);
            }
            if !sh.partial.is_empty() {
                ui.label(RichText::new(&sh.partial).italics().color(Color32::LIGHT_GRAY));
            }
        });
    }

    fn stats_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Stats");
        let st = self.stats.lock().clone();
        let (cpu, mem) = *self.sys.lock();
        let (mean, p95, max) = st.latency_summary();
        let (fmean, _, _) = pipeline::summary(&st.finalize_ms);
        let up = self.started.elapsed().as_secs();
        egui::Grid::new("stats").num_columns(4).striped(true).show(ui, |ui| {
            ui.label("Engine");
            ui.label(format!("{} — {}", st.engine_name, st.engine_status));
            ui.label("Uptime");
            ui.label(format!("{}:{:02}:{:02}", up / 3600, (up / 60) % 60, up % 60));
            ui.end_row();
            ui.label("Real-time factor");
            ui.label(RichText::new(format!("{:.3}", st.rtf)).color(if st.rtf > 0.8 { Color32::RED } else { Color32::LIGHT_GREEN }));
            ui.label("CPU / RAM");
            ui.label(format!("{cpu:.0}% / {mem:.0} MB"));
            ui.end_row();
            ui.label("End-of-speech → final");
            ui.label(format!("last {:.0} ms, mean {:.0}, p95 {:.0}, max {:.0}", st.last_latency_ms, mean, p95, max));
            ui.label("Finalize compute");
            ui.label(format!("{fmean:.0} ms"));
            ui.end_row();
            ui.label("VAD");
            ui.label(format!("{} p={:.2}", if st.vad_speech { "SPEECH" } else { "silence" }, st.vad_prob));
            ui.label("Queue lag");
            ui.label(format!("{:.0} ms", st.queue_lag_ms));
            ui.end_row();
            ui.label("Utterances");
            ui.label(st.utterances.to_string());
            ui.label("Restarts / overruns");
            ui.label(format!("{} / {}", st.restarts, st.overruns));
            ui.end_row();
            ui.label("Audio reconnects");
            ui.label(self.audio.reconnects.load(Ordering::Relaxed).to_string());
            ui.label("Dropped audio chunks");
            ui.label(self.audio.dropped_chunks.load(Ordering::Relaxed).to_string());
            ui.end_row();
        });
    }
}

impl eframe::App for ControlApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        {
            let mut sh = self.shared.lock();
            pump(&mut sh, ctx);
        }
        if self.fonts_key != self.cfg.captions.font {
            self.fonts_key = self.cfg.captions.font.clone();
            captions::install_fonts(ctx, &self.fonts_key);
            self.shared.lock().relayout = true;
        }
        self.hotkeys(ctx);
        self.manage_output(ctx);
        if let Some(t) = self.dirty_since {
            if t.elapsed() > Duration::from_secs(1) {
                self.dirty_since = None;
                match self.cfg.save() {
                    Ok(()) => tracing::info!("settings saved"),
                    Err(e) => tracing::error!("settings save failed: {e}"),
                }
            }
        }
        ctx.request_repaint_after(Duration::from_millis(100));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Panel::top("top").show(ui, |ui| {
            ui.add_space(4.0);
            self.top_bar(ui);
            ui.add_space(4.0);
        });
        egui::Panel::left("settings").resizable(true).default_size(330.0).show(ui, |ui| self.settings(ui));
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("main").show(ui, |ui| {
                self.preview(ui);
                ui.add_space(8.0);
                self.transcript(ui);
                ui.add_space(8.0);
                self.stats_panel(ui);
            });
        });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.stop.store(true, Ordering::Relaxed);
        platform::keep_awake(false);
        let _ = self.cfg.save();
    }

    fn clear_color(&self, _v: &egui::Visuals) -> [f32; 4] {
        // shared by all windows: the output must never show anything but #00FF00 behind text
        [0.0, 1.0, 0.0, 1.0]
    }
}

fn level_meter(ui: &mut egui::Ui, peak_db: f32, rms_db: f32, speech: bool) {
    let w = ui.available_width().min(700.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 18.0), egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 2.0, Color32::from_gray(30));
    let norm = |db: f32| ((db + 60.0) / 60.0).clamp(0.0, 1.0);
    let rms_w = rect.width() * norm(rms_db);
    let col = if peak_db > -3.0 {
        Color32::RED
    } else if peak_db > -12.0 {
        Color32::YELLOW
    } else {
        Color32::from_rgb(40, 200, 60)
    };
    p.rect_filled(egui::Rect::from_min_size(rect.min, Vec2::new(rms_w, rect.height())), 2.0, col);
    let px = rect.left() + rect.width() * norm(peak_db);
    p.line_segment([egui::pos2(px, rect.top()), egui::pos2(px, rect.bottom())], egui::Stroke::new(2.0, Color32::WHITE));
    for db in [-48.0, -36.0, -24.0, -12.0, -6.0] {
        let x = rect.left() + rect.width() * norm(db);
        p.line_segment([egui::pos2(x, rect.bottom() - 4.0), egui::pos2(x, rect.bottom())], egui::Stroke::new(1.0, Color32::GRAY));
    }
    ui.label(format!("Input: peak {:.0} dBFS, RMS {:.0} dBFS {}", peak_db, rms_db, if speech { "· SPEECH" } else { "" }));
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
        viewport: ViewportBuilder::default().with_title("Subordinate — Caption Control").with_inner_size([1280.0, 800.0]).with_min_inner_size([900.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native("Subordinate", opts, Box::new(move |cc| Ok(Box::new(ControlApp::new(cc, cfg, play)))))
        .map_err(|e| anyhow::anyhow!("GUI error: {e}"))
}
