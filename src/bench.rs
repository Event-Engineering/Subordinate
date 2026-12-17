//! `--bench`: run a WAV file or live input through VAD + engine and print metrics.

use crate::audio::{self, AudioChunk, AudioShared, InputSelection};
use crate::config::{resolve, Config, EngineKind};
use crate::engine;
use crate::pipeline::{summary, CaptionEvent, Pipeline, Stats, VadParams};
use crate::resample::Resampler;
use crate::vad::SileroVad;
use anyhow::{anyhow, Result};
use parking_lot::Mutex;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct BenchArgs {
    pub source: String,
    pub engine: Option<EngineKind>,
    pub fast: bool,
    pub seconds: f32,
    pub device: Option<String>,
    pub channel: Option<u16>,
    pub second_pass: Option<bool>,
}

fn load_wav(path: &str) -> Result<Vec<f32>> {
    let (rate, mono) = audio::read_wav_mono(path).map_err(|e| anyhow!("{path}: {e}"))?;
    let mut out = Vec::with_capacity(mono.len() * 16000 / rate as usize + 16);
    let mut rs = Resampler::new(rate, 16000);
    rs.process(&mono, &mut out);
    out.extend(std::iter::repeat_n(0.0, 16000)); // flush tail through VAD hangover
    println!("input: {path} ({} Hz, {:.1} s)", rate, mono.len() as f32 / rate as f32);
    Ok(out)
}

fn ts(sec: f32) -> String {
    format!("{:02}:{:05.2}", (sec / 60.0) as u32, sec % 60.0)
}

pub fn run(args: BenchArgs, mut cfg: Config) -> Result<()> {
    if let Some(k) = args.engine {
        cfg.engine.kind = k;
    }
    if let Some(sp) = args.second_pass {
        cfg.engine.second_pass = sp;
    }
    println!("engine: {}  threads: {}", cfg.engine.kind.label(), engine::ort_threads(cfg.engine.threads));
    let t_load = Instant::now();
    let eng = engine::create(cfg.engine.kind, &cfg.engine)?;
    let vad = SileroVad::load(&resolve(&cfg.engine.vad_model))?;
    let refiner = crate::pipeline::load_refiner(&cfg.engine);
    println!("second pass: {}", if refiner.is_some() { "Parakeet TDT 0.6B v2" } else { "off" });
    println!("model load: {:.2} s", t_load.elapsed().as_secs_f32());
    let mut pipe = Pipeline::new(eng, refiner, vad, VadParams::from(&cfg.engine));
    let stats = Mutex::new(Stats::default());

    // CPU / RSS sampler
    let stop = Arc::new(AtomicBool::new(false));
    let samples: Arc<Mutex<Vec<(f32, f32)>>> = Arc::new(Mutex::new(Vec::new()));
    {
        let (stop, samples) = (stop.clone(), samples.clone());
        std::thread::spawn(move || {
            use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
            let Ok(mut sys) = System::new() else { return };
            let Ok(pid) = sysinfo::get_current_pid() else { return };
            let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f32;
            let mut first = true;
            while !stop.load(Ordering::Relaxed) {
                sys.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), false, ProcessRefreshKind::nothing().with_cpu().with_memory());
                if let Some(p) = sys.process(pid) {
                    if !first {
                        samples.lock().push((p.cpu_usage() / n, p.memory() as f32 / 1_048_576.0));
                    }
                    first = false;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        });
    }

    let mut events: Vec<CaptionEvent> = Vec::new();
    // latency is None for forced segment cuts (not end of speech)
    let mut finals: Vec<(f32, String, Option<f32>)> = Vec::new();
    let mut eos_count = 0u64;
    let mut audio_pos = 0usize;
    let mut loop_time = 0f64;
    let t0 = Instant::now();
    let mut partials = 0usize;

    let mut handle = |chunk: &[f32], lag: Duration, pipe: &mut Pipeline, events: &mut Vec<CaptionEvent>, audio_pos: &mut usize| -> Result<()> {
        let t = Instant::now();
        pipe.process(chunk, lag, &stats, events)?;
        loop_time += t.elapsed().as_secs_f64();
        *audio_pos += chunk.len();
        for e in events.drain(..) {
            match e {
                CaptionEvent::Final { text, .. } => {
                    let st = stats.lock();
                    let lat = (st.utterances > eos_count).then_some(st.last_latency_ms);
                    eos_count = st.utterances;
                    drop(st);
                    let at = *audio_pos as f32 / 16000.0;
                    match lat {
                        Some(l) => println!("[{}] {}   ({:.0} ms)", ts(at), text, l),
                        None => println!("[{}] {}   (segment cut)", ts(at), text),
                    }
                    finals.push((at, text, lat));
                }
                CaptionEvent::Partial { .. } => partials += 1,
                CaptionEvent::Clear => {}
            }
        }
        Ok(())
    };

    if args.source.eq_ignore_ascii_case("live") {
        let (tx, rx) = crossbeam_channel::bounded::<AudioChunk>(400);
        let sel = InputSelection { device: args.device.clone().unwrap_or(cfg.audio.device.clone()), channel: args.channel.unwrap_or(cfg.audio.channel) };
        let sh = AudioShared::new(sel, cfg.audio.silence_floor_dbfs);
        audio::spawn_capture(tx, sh.clone(), stop.clone());
        println!("live capture for {:.0} s (Ctrl+C to abort)…", args.seconds);
        let mut rs: Option<(u32, Resampler)> = None;
        let mut buf = Vec::new();
        let end = Instant::now() + Duration::from_secs_f32(args.seconds);
        while Instant::now() < end {
            let Ok(c) = rx.recv_timeout(Duration::from_millis(500)) else {
                eprintln!("waiting for audio: {}", sh.status.lock());
                continue;
            };
            if rs.as_ref().map(|r| r.0) != Some(c.rate) {
                rs = Some((c.rate, Resampler::new(c.rate, 16000)));
            }
            buf.clear();
            rs.as_mut().unwrap().1.process(&c.samples, &mut buf);
            let b = std::mem::take(&mut buf);
            handle(&b, c.t.elapsed(), &mut pipe, &mut events, &mut audio_pos)?;
            buf = b;
        }
    } else {
        let audio = load_wav(&args.source)?;
        let chunk = 320; // 20 ms
        for (i, c) in audio.chunks(chunk).enumerate() {
            if !args.fast {
                let due = t0 + Duration::from_secs_f64(((i + 1) * chunk) as f64 / 16000.0);
                if let Some(d) = due.checked_duration_since(Instant::now()) {
                    std::thread::sleep(d);
                }
            }
            handle(c, Duration::ZERO, &mut pipe, &mut events, &mut audio_pos)?;
        }
    }
    pipe.flush(&stats, &mut events)?;
    handle(&[], Duration::ZERO, &mut pipe, &mut events, &mut audio_pos)?;
    stop.store(true, Ordering::Relaxed);
    let wall = t0.elapsed().as_secs_f64();

    let audio_s = audio_pos as f64 / 16000.0;
    let st = stats.lock().clone();
    let lat: VecDeque<f32> = finals.iter().filter_map(|f| f.2).collect();
    let (lmean, lp95, lmax) = summary(&lat);
    let (fmean, fp95, _) = summary(&st.finalize_ms);
    let cpu = samples.lock().clone();
    let cpu_mean = if cpu.is_empty() { 0.0 } else { cpu.iter().map(|c| c.0).sum::<f32>() / cpu.len() as f32 };
    let cpu_max = cpu.iter().map(|c| c.0).fold(0.0, f32::max);
    let ram_first = cpu.first().map(|c| c.1).unwrap_or(0.0);
    let ram_last = cpu.last().map(|c| c.1).unwrap_or(0.0);
    let ram_peak = cpu.iter().map(|c| c.1).fold(0.0, f32::max);

    println!();
    println!("==================== BENCH RESULT ====================");
    println!("engine                 {}{}", cfg.engine.kind.label(), if pipe.has_refiner() { " + Parakeet second pass" } else { "" });
    println!("audio                  {:.1} s   wall {:.1} s   mode {}", audio_s, wall, if args.fast { "fast" } else { "real-time" });
    println!("RTF (VAD+engine)       {:.3}", loop_time / audio_s.max(1e-6));
    println!("RTF (engine, speech)   {:.3}", st.rtf);
    println!("CPU % of machine       mean {:.1}  max {:.1}", cpu_mean, cpu_max);
    println!("RAM MB                 start {:.0}  end {:.0}  peak {:.0}", ram_first, ram_last, ram_peak);
    println!("end-of-speech→final ms mean {:.0}  p95 {:.0}  max {:.0}  (hangover {} ms incl.)", lmean, lp95, lmax, cfg.engine.vad_hangover_ms);
    println!("finalize compute ms    mean {:.0}  p95 {:.0}", fmean, fp95);
    println!("utterances             {}   partial updates {}", finals.len(), partials);
    println!("------------------------------------------------------");
    println!("TRANSCRIPT:");
    // late punctuation at the head of a final belongs to the previous line
    let mut lines: Vec<String> = Vec::new();
    for (_, t, _) in &finals {
        let (first, rest) = t.split_once(' ').unwrap_or((t.as_str(), ""));
        let t = if crate::captions::is_punct_only(first) {
            if let Some(prev) = lines.last_mut() {
                crate::captions::glue_punct(prev, first);
            }
            rest
        } else {
            t.as_str()
        };
        if !t.is_empty() {
            lines.push(t.to_string());
        }
    }
    for l in &lines {
        println!("{l}");
    }
    Ok(())
}
