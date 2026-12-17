//! Silero VAD (v4 h/c or v5 state graphs) at 16 kHz, 512-sample frames.

use crate::engine::{f32_out, load_session, tensor_f32, tensor_i64};
use anyhow::Result;
use ort::session::Session;
use std::path::Path;

pub const FRAME: usize = 512;
const CONTEXT: usize = 64;

pub struct SileroVad {
    sess: Session,
    v5: bool,
    state: Vec<f32>,
    h: Vec<f32>,
    c: Vec<f32>,
    context: Vec<f32>,
}

impl SileroVad {
    pub fn load(path: &Path) -> Result<Self> {
        let sess = load_session(path, 1)?;
        let v5 = sess.inputs().iter().any(|i| i.name() == "state");
        let mut v = Self { sess, v5, state: vec![], h: vec![], c: vec![], context: vec![] };
        v.reset();
        Ok(v)
    }

    pub fn reset(&mut self) {
        self.state = vec![0.0; 2 * 128];
        self.h = vec![0.0; 2 * 64];
        self.c = vec![0.0; 2 * 64];
        self.context = vec![0.0; CONTEXT];
    }

    /// Speech probability for one 512-sample frame.
    pub fn prob(&mut self, frame: &[f32]) -> Result<f32> {
        debug_assert_eq!(frame.len(), FRAME);
        if self.v5 {
            let mut input = Vec::with_capacity(CONTEXT + FRAME);
            input.extend_from_slice(&self.context);
            input.extend_from_slice(frame);
            self.context.copy_from_slice(&frame[FRAME - CONTEXT..]);
            let out = self.sess.run(ort::inputs![
                "input" => tensor_f32(&[1, CONTEXT + FRAME], input)?,
                "state" => tensor_f32(&[2, 1, 128], std::mem::take(&mut self.state))?,
                "sr" => tensor_i64(&[], vec![16000])?,
            ])?;
            self.state = f32_out(&out, "stateN")?.1;
            Ok(f32_out(&out, "output")?.1.first().copied().unwrap_or(0.0))
        } else {
            let out = self.sess.run(ort::inputs![
                "input" => tensor_f32(&[1, FRAME], frame.to_vec())?,
                "sr" => tensor_i64(&[1], vec![16000])?,
                "h" => tensor_f32(&[2, 1, 64], std::mem::take(&mut self.h))?,
                "c" => tensor_f32(&[2, 1, 64], std::mem::take(&mut self.c))?,
            ])?;
            self.h = f32_out(&out, "hn")?.1;
            self.c = f32_out(&out, "cn")?.1;
            Ok(f32_out(&out, "output")?.1.first().copied().unwrap_or(0.0))
        }
    }
}
