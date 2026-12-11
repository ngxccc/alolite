//! Zero-allocation 16 kHz <-> 48 kHz (3x polyphase windowed-sinc FIR) bridge around
//! [`DeepFilterNet`], allowing 20 ms 16 kHz PCM frames (`320` samples) to run through the
//! fixed 48 kHz DeepFilterNet3 model (`2 x 480` samples) with minimal passband ripple.

use crate::{DeepFilterNet, FRAME};

/// 20 ms frame at 16 kHz mono (`320` samples = `960 / 3`).
pub const FRAME_16K: usize = 320;
const RATIO: usize = 3;
const TAPS_PER_PHASE: usize = 8;
const DECIM_TAPS: usize = RATIO * TAPS_PER_PHASE; // 24 taps at 48 kHz
const PCM_SCALE: f32 = 32_768.0;
const CUTOFF_48K: f64 = 0.145; // ~6.96 kHz at 48 kHz (clean voice band, >45 dB stopband at 8 kHz)

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-12 {
        1.0
    } else {
        let px = std::f64::consts::PI * x;
        px.sin() / px
    }
}

fn blackman_window(idx: usize, len: usize) -> f64 {
    let n = idx as f64 / (len - 1) as f64;
    let two_pi = 2.0 * std::f64::consts::PI;
    0.42 - 0.5 * (two_pi * n).cos() + 0.08 * (2.0 * two_pi * n).cos()
}

fn build_polyphase_upsampler() -> [[f32; TAPS_PER_PHASE]; RATIO] {
    let center = (DECIM_TAPS as f64 - 1.0) * 0.5;
    let mut phases = [[0.0_f32; TAPS_PER_PHASE]; RATIO];
    for (phase, coeffs) in phases.iter_mut().enumerate() {
        let mut raw = [0.0_f64; TAPS_PER_PHASE];
        let mut sum = 0.0_f64;
        for (tap, slot) in raw.iter_mut().enumerate() {
            let full_idx = tap * RATIO + phase;
            let t = full_idx as f64 - center;
            let h = 2.0
                * CUTOFF_48K
                * sinc(2.0 * CUTOFF_48K * t)
                * blackman_window(full_idx, DECIM_TAPS);
            *slot = h;
            sum += h;
        }
        let inv = if sum.abs() > 1e-12 { 1.0 / sum } else { 1.0 };
        for (dst, &v) in coeffs.iter_mut().zip(&raw) {
            *dst = (v * inv) as f32;
        }
    }
    phases
}

fn build_decimator() -> [f32; DECIM_TAPS] {
    let center = (DECIM_TAPS as f64 - 1.0) * 0.5;
    let mut raw = [0.0_f64; DECIM_TAPS];
    let mut sum = 0.0_f64;
    for (i, slot) in raw.iter_mut().enumerate() {
        let t = i as f64 - center;
        let h = 2.0 * CUTOFF_48K * sinc(2.0 * CUTOFF_48K * t) * blackman_window(i, DECIM_TAPS);
        *slot = h;
        sum += h;
    }
    let inv = if sum.abs() > 1e-12 { 1.0 / sum } else { 1.0 };
    std::array::from_fn(|i| (raw[i] * inv) as f32)
}

/// DeepFilterNet3 wrapper for 16 kHz mono 20 ms (`320`-sample) PCM streams.
pub struct DeepFilterNet16k {
    inner: DeepFilterNet,
    up_phases: [[f32; TAPS_PER_PHASE]; RATIO],
    up_hist: [f32; TAPS_PER_PHASE],
    decim_coeffs: [f32; DECIM_TAPS],
    decim_hist: [f32; DECIM_TAPS],
}

#[cfg(feature = "embed-weights")]
impl Default for DeepFilterNet16k {
    fn default() -> Self {
        Self::new()
    }
}

impl DeepFilterNet16k {
    #[cfg(feature = "embed-weights")]
    #[must_use]
    pub fn new() -> Self {
        Self::from_inner(DeepFilterNet::new())
    }

    #[must_use]
    pub fn try_new() -> Option<Self> {
        DeepFilterNet::try_new().map(Self::from_inner)
    }

    fn from_inner(mut inner: DeepFilterNet) -> Self {
        // Reference post-filter (Valin et al.) slightly improves suppression of residual hiss.
        inner.set_post_filter(0.02);
        Self {
            inner,
            up_phases: build_polyphase_upsampler(),
            up_hist: [0.0; TAPS_PER_PHASE],
            decim_coeffs: build_decimator(),
            decim_hist: [0.0; DECIM_TAPS],
        }
    }

    pub fn set_attenuation_limit(&mut self, decibels: f32) {
        self.inner.set_attenuation_limit(decibels);
    }

    pub fn set_post_filter(&mut self, beta: f32) {
        self.inner.set_post_filter(beta);
    }

    pub fn reset(&mut self) {
        self.inner.reset();
        self.up_hist.fill(0.0);
        self.decim_hist.fill(0.0);
    }

    /// Enhances one 20 ms (`320`-sample) 16 kHz mono `i16` frame in place.
    pub fn process_i16(&mut self, frame: &mut [i16; FRAME_16K]) {
        let mut hi_a = [0.0_f32; FRAME];
        let mut hi_b = [0.0_f32; FRAME];

        // 1. Upsample 320 samples (16 kHz) -> 960 samples (48 kHz = 2 x 480).
        for (i, &sample) in frame.iter().enumerate() {
            self.up_hist.rotate_right(1);
            self.up_hist[0] = f32::from(sample) / PCM_SCALE;

            for phase in 0..RATIO {
                let mut acc = 0.0_f32;
                for (h, w) in self.up_hist.iter().zip(&self.up_phases[phase]) {
                    acc += h * w;
                }
                let out_idx = i * RATIO + phase;
                if out_idx < FRAME {
                    hi_a[out_idx] = acc;
                } else {
                    hi_b[out_idx - FRAME] = acc;
                }
            }
        }

        // 2. Run DeepFilterNet3 on both 10 ms 48 kHz frames.
        self.inner.process(&mut hi_a);
        self.inner.process(&mut hi_b);

        // 3. Anti-alias filter and decimate 960 samples (48 kHz) -> 320 samples (16 kHz).
        for (i, out) in frame.iter_mut().enumerate() {
            for phase in 0..RATIO {
                let idx = i * RATIO + phase;
                let s = if idx < FRAME {
                    hi_a[idx]
                } else {
                    hi_b[idx - FRAME]
                };
                self.decim_hist.rotate_right(1);
                self.decim_hist[0] = s;
            }
            let mut acc = 0.0_f32;
            for (h, w) in self.decim_hist.iter().zip(&self.decim_coeffs) {
                acc += h * w;
            }
            let scaled = (acc * PCM_SCALE).round() as i32;
            *out = scaled.clamp(-32_768, 32_767) as i16;
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "unit test loads local weights fixture")]
mod tests {
    use super::*;

    #[test]
    fn suppresses_stationary_white_noise_at_16khz_and_resets_cleanly() {
        let weights_path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/dfn3.weights");
        crate::load_weights_from_path(&weights_path).expect("load local dfn3.weights");
        let mut dfn = DeepFilterNet16k::try_new().expect("weights loaded");
        let mut seed: u32 = 42;
        let mut next_noise = || -> i16 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let f = (seed as i32 as f32) / (i32::MAX as f32);
            (f * 1_600.0) as i16
        };

        let mut in_energy = 0.0_f64;
        let mut out_energy = 0.0_f64;
        for tick in 0..40 {
            let mut frame: [i16; FRAME_16K] = std::array::from_fn(|_| next_noise());
            if tick >= 20 {
                in_energy += frame
                    .iter()
                    .map(|&s| f64::from(s) * f64::from(s))
                    .sum::<f64>();
            }
            dfn.process_i16(&mut frame);
            if tick >= 20 {
                out_energy += frame
                    .iter()
                    .map(|&s| f64::from(s) * f64::from(s))
                    .sum::<f64>();
            }
        }
        assert!(
            out_energy < in_energy * 0.25,
            "expected >6 dB noise attenuation, got in={in_energy} out={out_energy}"
        );

        dfn.reset();
        let mut fresh = DeepFilterNet16k::try_new().expect("weights loaded");
        let mut a = [0i16; FRAME_16K];
        let mut b = [0i16; FRAME_16K];
        dfn.process_i16(&mut a);
        fresh.process_i16(&mut b);
        assert_eq!(a, b);
    }
}
