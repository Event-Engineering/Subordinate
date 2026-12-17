//! Incremental NeMo-style log-mel featuriser (128 bins, 25 ms Hann, 10 ms hop).

use rustfft::{num_complex::Complex, Fft, FftPlanner};
use std::sync::Arc;

pub struct MelParams {
    pub sample_rate: f32,
    pub n_fft: usize,
    pub win: usize,
    pub hop: usize,
    pub n_mels: usize,
    pub preemph: f32,
    pub log_eps: f32,
    pub dither: f32,
}

pub struct StreamingMel {
    p: MelParams,
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    fbank: Vec<(usize, Vec<f32>)>, // (first bin, weights)
    sig: Vec<f32>,
    sig_off: usize,
    n_total: usize,
    next_frame: usize,
    last_raw: f32,
    rng: u32,
    scratch: Vec<Complex<f32>>,
    power: Vec<f32>,
}

impl StreamingMel {
    pub fn new(p: MelParams) -> Self {
        let mut planner = FftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(p.n_fft);
        let mut window = vec![0f32; p.n_fft];
        let off = (p.n_fft - p.win) / 2;
        for n in 0..p.win {
            window[off + n] = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * n as f32 / (p.win - 1) as f32).cos();
        }
        let fbank = slaney_filterbank(p.n_mels, p.n_fft, p.sample_rate);
        let n_fft = p.n_fft;
        Self {
            p,
            fft,
            window,
            fbank,
            sig: Vec::new(),
            sig_off: 0,
            n_total: 0,
            next_frame: 0,
            last_raw: 0.0,
            rng: 0x9E37_79B9,
            scratch: vec![Complex::new(0.0, 0.0); n_fft],
            power: vec![0.0; n_fft / 2 + 1],
        }
    }

    pub fn reset(&mut self) {
        self.sig.clear();
        self.sig_off = 0;
        self.n_total = 0;
        self.next_frame = 0;
        self.last_raw = 0.0;
    }

    /// Push samples; appends completed frames (n_mels floats each) to `out`.
    pub fn push(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        for &x in samples {
            self.rng ^= self.rng << 13;
            self.rng ^= self.rng >> 17;
            self.rng ^= self.rng << 5;
            let d = x + self.p.dither * ((self.rng as f32 / u32::MAX as f32) * 2.0 - 1.0);
            let e = d - self.p.preemph * self.last_raw;
            self.last_raw = d;
            self.sig.push(e);
        }
        self.n_total += samples.len();
        let half = self.p.n_fft / 2;
        while self.next_frame * self.p.hop + half <= self.n_total {
            self.frame(self.next_frame, out);
            self.next_frame += 1;
        }
        self.trim();
    }

    /// Emit the remaining frames using zero padding at the end.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        let total_frames = self.n_total / self.p.hop + 1;
        while self.next_frame < total_frames {
            self.frame(self.next_frame, out);
            self.next_frame += 1;
        }
    }

    fn sample(&self, j: isize) -> f32 {
        if j < 0 || j as usize >= self.n_total || (j as usize) < self.sig_off {
            0.0
        } else {
            self.sig[j as usize - self.sig_off]
        }
    }

    fn frame(&mut self, t: usize, out: &mut Vec<f32>) {
        let half = (self.p.n_fft / 2) as isize;
        let start = (t * self.p.hop) as isize - half;
        for i in 0..self.p.n_fft {
            let v = self.sample(start + i as isize) * self.window[i];
            self.scratch[i] = Complex::new(v, 0.0);
        }
        self.fft.process(&mut self.scratch);
        for (k, p) in self.power.iter_mut().enumerate() {
            *p = self.scratch[k].norm_sqr();
        }
        for (first, w) in &self.fbank {
            let mut acc = 0f32;
            for (i, wi) in w.iter().enumerate() {
                acc += wi * self.power[first + i];
            }
            out.push((acc + self.p.log_eps).ln());
        }
    }

    fn trim(&mut self) {
        let need_from = (self.next_frame * self.p.hop).saturating_sub(self.p.n_fft / 2);
        if need_from > self.sig_off + 4096 {
            let drop = need_from - self.sig_off;
            self.sig.drain(..drop);
            self.sig_off = need_from;
        }
    }
}

fn hz_to_mel(hz: f32) -> f32 {
    if hz < 1000.0 {
        hz * 3.0 / 200.0
    } else {
        15.0 + (hz / 1000.0).ln() * 27.0 / 6.4f32.ln()
    }
}

fn mel_to_hz(m: f32) -> f32 {
    if m < 15.0 {
        m * 200.0 / 3.0
    } else {
        1000.0 * ((m - 15.0) * 6.4f32.ln() / 27.0).exp()
    }
}

/// librosa-compatible Slaney mel filterbank, stored sparsely.
fn slaney_filterbank(n_mels: usize, n_fft: usize, sr: f32) -> Vec<(usize, Vec<f32>)> {
    let bins = n_fft / 2 + 1;
    let fft_freqs: Vec<f32> = (0..bins).map(|k| k as f32 * sr / n_fft as f32).collect();
    let (lo, hi) = (hz_to_mel(0.0), hz_to_mel(sr / 2.0));
    let pts: Vec<f32> = (0..n_mels + 2).map(|i| mel_to_hz(lo + (hi - lo) * i as f32 / (n_mels + 1) as f32)).collect();
    let mut out = Vec::with_capacity(n_mels);
    for m in 0..n_mels {
        let (l, c, r) = (pts[m], pts[m + 1], pts[m + 2]);
        let enorm = 2.0 / (r - l);
        let w: Vec<f32> = fft_freqs
            .iter()
            .map(|&f| {
                let lower = (f - l) / (c - l);
                let upper = (r - f) / (r - c);
                lower.min(upper).max(0.0) * enorm
            })
            .collect();
        let first = w.iter().position(|&v| v > 0.0).unwrap_or(0);
        let last = w.iter().rposition(|&v| v > 0.0).unwrap_or(first);
        out.push((first, w[first..=last].to_vec()));
    }
    out
}
