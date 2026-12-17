//! Streaming windowed-sinc resampler (any rate -> 16 kHz).

const PHASES: usize = 256;

pub struct Resampler {
    step: f64,
    half: usize,
    table: Vec<f32>, // (PHASES + 1) * 2*half
    buf: Vec<f32>,
    pos: f64,
    passthrough: bool,
}

impl Resampler {
    pub fn new(in_rate: u32, out_rate: u32) -> Self {
        let passthrough = in_rate == out_rate;
        let step = in_rate as f64 / out_rate as f64;
        let cutoff = (out_rate as f64 / in_rate as f64).min(1.0) * 0.92;
        let half = ((10.0 / cutoff).ceil() as usize).clamp(8, 64);
        let taps = 2 * half;
        let mut table = vec![0f32; (PHASES + 1) * taps];
        for p in 0..=PHASES {
            let frac = p as f64 / PHASES as f64;
            let mut sum = 0.0;
            for t in 0..taps {
                // tap t sits at offset (t - half + 1) from floor(pos)
                let x = (t as f64 - half as f64 + 1.0) - frac;
                let s = if x.abs() < 1e-9 { 1.0 } else { (std::f64::consts::PI * x * cutoff).sin() / (std::f64::consts::PI * x * cutoff) };
                // Blackman window over [-half, half]
                let w = {
                    let n = (x + half as f64) / (2.0 * half as f64);
                    if (0.0..=1.0).contains(&n) {
                        0.42 - 0.5 * (2.0 * std::f64::consts::PI * n).cos() + 0.08 * (4.0 * std::f64::consts::PI * n).cos()
                    } else {
                        0.0
                    }
                };
                let v = s * w * cutoff;
                table[p * taps + t] = v as f32;
                sum += v;
            }
            // normalise DC gain
            if sum.abs() > 1e-9 {
                for t in 0..taps {
                    table[p * taps + t] /= sum as f32;
                }
            }
        }
        Self { step, half, table, buf: vec![0.0; half], pos: half as f64 - 1.0, passthrough }
    }

    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if self.passthrough {
            out.extend_from_slice(input);
            return;
        }
        self.buf.extend_from_slice(input);
        let taps = 2 * self.half;
        loop {
            let base = self.pos.floor() as isize;
            let start = base - self.half as isize + 1;
            if start < 0 || (start as usize + taps) > self.buf.len() {
                break;
            }
            let frac = self.pos - base as f64;
            let pf = frac * PHASES as f64;
            let p0 = pf.floor() as usize;
            let a = (pf - p0 as f64) as f32;
            let r0 = &self.table[p0 * taps..(p0 + 1) * taps];
            let r1 = &self.table[(p0 + 1) * taps..(p0 + 2) * taps];
            let src = &self.buf[start as usize..start as usize + taps];
            let mut acc = 0f32;
            for i in 0..taps {
                acc += src[i] * (r0[i] + a * (r1[i] - r0[i]));
            }
            out.push(acc);
            self.pos += self.step;
        }
        // drop consumed input, keep history
        let keep_from = (self.pos.floor() as isize - self.half as isize + 1).max(0) as usize;
        if keep_from > 0 {
            self.buf.drain(..keep_from);
            self.pos -= keep_from as f64;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rate_and_tone() {
        let mut r = Resampler::new(48000, 16000);
        let input: Vec<f32> = (0..48000).map(|i| (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 48000.0).sin()).collect();
        let mut out = Vec::new();
        for c in input.chunks(480) {
            r.process(c, &mut out);
        }
        assert!((out.len() as i64 - 16000).abs() < 100, "len {}", out.len());
        let rms = (out[1000..15000].iter().map(|x| x * x).sum::<f32>() / 14000.0).sqrt();
        assert!((rms - 0.707).abs() < 0.02, "rms {rms}");
    }
}
