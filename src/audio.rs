//! Audio capture with device selection, channel pick, level metering and auto-recovery.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};
use crossbeam_channel::{Sender, TrySendError};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct AudioChunk {
    pub rate: u32,
    pub samples: Vec<f32>,
    pub t: Instant,
}

#[derive(Clone, PartialEq, Debug)]
pub struct InputSelection {
    pub device: String,
    pub channel: u16,
}

/// State shared with the UI.
pub struct AudioShared {
    pub peak_db: AtomicU32,
    pub rms_db: AtomicU32,
    pub connected: AtomicBool,
    pub dropped_chunks: AtomicU64,
    pub reconnects: AtomicU64,
    pub last_callback: Mutex<Instant>,
    pub last_signal: Mutex<Instant>,
    pub status: Mutex<String>,
    pub device_channels: AtomicU32,
    pub device_rate: AtomicU32,
    pub selection: Mutex<InputSelection>,
    pub silence_floor_db: AtomicU32,
}

impl AudioShared {
    pub fn new(sel: InputSelection, floor_db: f32) -> Arc<Self> {
        Arc::new(Self {
            peak_db: AtomicU32::new((-120f32).to_bits()),
            rms_db: AtomicU32::new((-120f32).to_bits()),
            connected: AtomicBool::new(false),
            dropped_chunks: AtomicU64::new(0),
            reconnects: AtomicU64::new(0),
            last_callback: Mutex::new(Instant::now()),
            last_signal: Mutex::new(Instant::now()),
            status: Mutex::new("starting".into()),
            device_channels: AtomicU32::new(0),
            device_rate: AtomicU32::new(0),
            selection: Mutex::new(sel),
            silence_floor_db: AtomicU32::new(floor_db.to_bits()),
        })
    }
    pub fn peak_db(&self) -> f32 {
        f32::from_bits(self.peak_db.load(Ordering::Relaxed))
    }
    pub fn rms_db(&self) -> f32 {
        f32::from_bits(self.rms_db.load(Ordering::Relaxed))
    }
    /// Seconds since a callback carried signal above the floor (or since any callback).
    pub fn secs_without_signal(&self) -> f32 {
        let cb = self.last_callback.lock().elapsed().as_secs_f32();
        let sig = self.last_signal.lock().elapsed().as_secs_f32();
        if self.connected.load(Ordering::Relaxed) {
            sig.max(cb)
        } else {
            sig
        }
    }
}

pub fn list_input_devices() -> Vec<String> {
    let host = cpal::default_host();
    let mut names = Vec::new();
    if let Ok(devs) = host.input_devices() {
        for d in devs {
            let n = d.to_string();
            if !names.contains(&n) {
                names.push(n);
            }
        }
    }
    names
}

fn find_device(name: &str) -> Option<cpal::Device> {
    let host = cpal::default_host();
    if name.is_empty() {
        return host.default_input_device();
    }
    host.input_devices().ok()?.find(|d| d.to_string() == name)
}

fn to_db(x: f32) -> f32 {
    if x <= 1e-6 {
        -120.0
    } else {
        20.0 * x.log10()
    }
}

fn build_stream<T>(dev: &cpal::Device, cfg: &cpal::StreamConfig, channel: u16, tx: Sender<AudioChunk>, sh: Arc<AudioShared>, err_flag: Arc<AtomicBool>) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample + Sample + Send + 'static,
    f32: FromSample<T>,
{
    let ch = cfg.channels.max(1) as usize;
    let rate = cfg.sample_rate;
    let pick = if channel == 0 || channel as usize > ch { None } else { Some(channel as usize - 1) };
    let sh2 = sh.clone();
    dev.build_input_stream::<T, _, _>(
        cfg.clone(),
        move |data: &[T], _| {
            let frames = data.len() / ch;
            let mut out = Vec::with_capacity(frames);
            let (mut peak, mut sum) = (0f32, 0f32);
            for f in 0..frames {
                let v = match pick {
                    Some(c) => data[f * ch + c].to_sample::<f32>(),
                    None => {
                        let mut a = 0f32;
                        for c in 0..ch {
                            a += data[f * ch + c].to_sample::<f32>();
                        }
                        a / ch as f32
                    }
                };
                peak = peak.max(v.abs());
                sum += v * v;
                out.push(v);
            }
            let now = Instant::now();
            let pdb = to_db(peak);
            sh.peak_db.store(pdb.to_bits(), Ordering::Relaxed);
            sh.rms_db.store(to_db((sum / frames.max(1) as f32).sqrt()).to_bits(), Ordering::Relaxed);
            *sh.last_callback.lock() = now;
            if pdb > f32::from_bits(sh.silence_floor_db.load(Ordering::Relaxed)) {
                *sh.last_signal.lock() = now;
            }
            match tx.try_send(AudioChunk { rate, samples: out, t: now }) {
                Ok(()) => {}
                Err(TrySendError::Full(_)) => {
                    sh.dropped_chunks.fetch_add(1, Ordering::Relaxed);
                }
                Err(TrySendError::Disconnected(_)) => {}
            }
        },
        move |e| {
            tracing::warn!("audio stream error: {e}");
            *sh2.status.lock() = format!("stream error: {e}");
            err_flag.store(true, Ordering::Relaxed);
        },
        None,
    )
}

fn open(sel: &InputSelection, tx: &Sender<AudioChunk>, sh: &Arc<AudioShared>, err_flag: &Arc<AtomicBool>) -> anyhow::Result<cpal::Stream> {
    let dev = find_device(&sel.device).ok_or_else(|| anyhow::anyhow!("device not found: {}", if sel.device.is_empty() { "<default>" } else { &sel.device }))?;
    let sup = dev.default_input_config()?;
    let fmt = sup.sample_format();
    let cfg = sup.config();
    sh.device_channels.store(cfg.channels as u32, Ordering::Relaxed);
    sh.device_rate.store(cfg.sample_rate, Ordering::Relaxed);
    let (t, s, f) = (tx.clone(), sh.clone(), err_flag.clone());
    let c = sel.channel;
    let stream = match fmt {
        SampleFormat::F32 => build_stream::<f32>(&dev, &cfg, c, t, s, f)?,
        SampleFormat::I16 => build_stream::<i16>(&dev, &cfg, c, t, s, f)?,
        SampleFormat::I32 => build_stream::<i32>(&dev, &cfg, c, t, s, f)?,
        SampleFormat::U16 => build_stream::<u16>(&dev, &cfg, c, t, s, f)?,
        SampleFormat::U8 => build_stream::<u8>(&dev, &cfg, c, t, s, f)?,
        SampleFormat::I8 => build_stream::<i8>(&dev, &cfg, c, t, s, f)?,
        SampleFormat::F64 => build_stream::<f64>(&dev, &cfg, c, t, s, f)?,
        other => anyhow::bail!("unsupported sample format {other:?}"),
    };
    stream.play()?;
    tracing::info!("audio open: '{}' {} ch @ {} Hz {:?}, channel {}", dev, cfg.channels, cfg.sample_rate, fmt, c);
    Ok(stream)
}

/// Capture thread: owns the stream, reopens on error, silence of callbacks, or selection change.
pub fn spawn_capture(tx: Sender<AudioChunk>, sh: Arc<AudioShared>, stop: Arc<AtomicBool>) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("audio".into())
        .spawn(move || {
            let err_flag = Arc::new(AtomicBool::new(false));
            let mut stream: Option<cpal::Stream> = None;
            let mut current: Option<InputSelection> = None;
            let mut last_try = Instant::now() - Duration::from_secs(10);
            let mut opened_at = Instant::now();
            while !stop.load(Ordering::Relaxed) {
                let want = sh.selection.lock().clone();
                let stalled = stream.is_some() && opened_at.elapsed() > Duration::from_secs(2) && sh.last_callback.lock().elapsed() > Duration::from_secs(2);
                let changed = current.as_ref() != Some(&want);
                if stream.is_some() && (err_flag.load(Ordering::Relaxed) || stalled || changed) {
                    if !changed {
                        tracing::warn!("audio device lost (error={}, stalled={stalled}); reconnecting", err_flag.load(Ordering::Relaxed));
                        sh.reconnects.fetch_add(1, Ordering::Relaxed);
                    }
                    stream = None;
                    sh.connected.store(false, Ordering::Relaxed);
                    sh.peak_db.store((-120f32).to_bits(), Ordering::Relaxed);
                    sh.rms_db.store((-120f32).to_bits(), Ordering::Relaxed);
                }
                if stream.is_none() && (changed || last_try.elapsed() > Duration::from_secs(1)) {
                    last_try = Instant::now();
                    err_flag.store(false, Ordering::Relaxed);
                    current = Some(want.clone());
                    match open(&want, &tx, &sh, &err_flag) {
                        Ok(s) => {
                            stream = Some(s);
                            opened_at = Instant::now();
                            *sh.last_callback.lock() = Instant::now();
                            sh.connected.store(true, Ordering::Relaxed);
                            *sh.status.lock() = "ok".into();
                        }
                        Err(e) => {
                            *sh.status.lock() = format!("waiting: {e}");
                            tracing::debug!("audio open failed: {e}");
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        })
        .expect("spawn audio thread")
}

/// Rehearsal source: loops a WAV file in real time as if it were the live input.
pub fn spawn_file_player(path: String, tx: Sender<AudioChunk>, sh: Arc<AudioShared>, stop: Arc<AtomicBool>) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("wavplay".into())
        .spawn(move || {
            let (rate, mono) = match read_wav_mono(&path) {
                Ok(x) => x,
                Err(e) => {
                    *sh.status.lock() = format!("play file error: {e}");
                    tracing::error!("--play {path}: {e}");
                    return;
                }
            };
            *sh.status.lock() = format!("playing {path}");
            sh.connected.store(true, Ordering::Relaxed);
            sh.device_channels.store(1, Ordering::Relaxed);
            sh.device_rate.store(rate, Ordering::Relaxed);
            let block = (rate / 50) as usize; // 20 ms
            let floor = || f32::from_bits(sh.silence_floor_db.load(Ordering::Relaxed));
            let start = Instant::now();
            let mut sent = 0usize;
            while !stop.load(Ordering::Relaxed) {
                for c in mono.chunks(block) {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    sent += c.len();
                    let due = start + Duration::from_secs_f64(sent as f64 / rate as f64);
                    if let Some(d) = due.checked_duration_since(Instant::now()) {
                        std::thread::sleep(d);
                    }
                    let peak = c.iter().fold(0f32, |a, &x| a.max(x.abs()));
                    let rms = (c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).sqrt();
                    let now = Instant::now();
                    sh.peak_db.store(to_db(peak).to_bits(), Ordering::Relaxed);
                    sh.rms_db.store(to_db(rms).to_bits(), Ordering::Relaxed);
                    *sh.last_callback.lock() = now;
                    if to_db(peak) > floor() {
                        *sh.last_signal.lock() = now;
                    }
                    let _ = tx.try_send(AudioChunk { rate, samples: c.to_vec(), t: now });
                }
            }
        })
        .expect("spawn player thread")
}

pub fn read_wav_mono(path: &str) -> anyhow::Result<(u32, Vec<f32>)> {
    let mut r = hound::WavReader::open(path)?;
    let spec = r.spec();
    let ch = spec.channels.max(1) as usize;
    let raw: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1i64 << (spec.bits_per_sample - 1)) as f32;
            r.samples::<i32>().map(|s| s.map(|v| v as f32 * scale)).collect::<Result<_, _>>()?
        }
    };
    Ok((spec.sample_rate, raw.chunks(ch).map(|f| f.iter().sum::<f32>() / ch as f32).collect()))
}
