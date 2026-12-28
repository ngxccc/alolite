//! Smooth per-frame gain ramp and 1 ms lookahead peak limiter for 16 kHz call audio.
//!
//! Boosted microphone or speaker audio (> 100%) can exceed full scale; running a 1 ms
//! lookahead limiter with block-boundary gain interpolation avoids hard-clipping waveforms
//! and prevents audible clicks when volume sliders are dragged.

use super::FRAME_SAMPLES;

/// 1 ms block at 16 kHz (`320 / 16 = 20` blocks per 20 ms frame).
pub const LIMITER_BLOCK_SAMPLES: usize = 16;
const LIMITER_BLOCKS: usize = FRAME_SAMPLES / LIMITER_BLOCK_SAMPLES;
const CEILING: f32 = 0.98;
/// ~80 ms recovery time constant per 1 ms block so speech after a shout is not ducked.
const RELEASE: f32 = 0.0124;
const PCM_SCALE: f32 = 32_768.0;

/// Linearly interpolates a gain change across one 20 ms frame instead of stepping at
/// frame boundaries, avoiding clicks while dragging a volume slider.
#[derive(Debug, Default, Clone)]
pub struct GainRamp(Option<f32>);

impl GainRamp {
    pub fn reset(&mut self) {
        self.0 = None;
    }

    /// Applies a smooth ramp from the previous frame's target gain to `target`.
    /// The first frame after a reset starts immediately at `target`.
    #[allow(
        clippy::cast_precision_loss,
        reason = "FRAME_SAMPLES is 320, well within exact f32 mantissa range"
    )]
    pub fn apply(&mut self, frame: &mut [f32; FRAME_SAMPLES], target: f32) {
        let start = self.0.unwrap_or(target);
        let inv_len = 1.0 / FRAME_SAMPLES as f32;
        if (target - start).abs() < f32::EPSILON {
            if (target - 1.0).abs() >= f32::EPSILON {
                for sample in frame.iter_mut() {
                    *sample *= target;
                }
            }
        } else {
            let delta = target - start;
            for (index, sample) in frame.iter_mut().enumerate() {
                let gain = start + delta * (index + 1) as f32 * inv_len;
                *sample *= gain;
            }
        }
        self.0 = Some(target);
    }
}

/// Lookahead peak limiter with one 1 ms (`LIMITER_BLOCK_SAMPLES`) block of delay.
///
/// Gain is interpolated smoothly between 1 ms block boundaries, and every boundary accounts
/// for both neighbouring blocks so no sample overshoots `CEILING` and gain never steps
/// mid-waveform.
#[derive(Debug, Clone)]
pub struct LookaheadLimiter {
    delayed: [f32; LIMITER_BLOCK_SAMPLES],
    delayed_peak: f32,
    gain: f32,
}

impl Default for LookaheadLimiter {
    fn default() -> Self {
        Self {
            delayed: [0.0; LIMITER_BLOCK_SAMPLES],
            delayed_peak: 0.0,
            gain: 1.0,
        }
    }
}

impl LookaheadLimiter {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Ends playback after the last frame by fading out the 1 ms delayed tail instead
    /// of dropping it mid-waveform.
    #[allow(
        clippy::cast_precision_loss,
        reason = "LIMITER_BLOCK_SAMPLES is 16, well within exact f32 mantissa range"
    )]
    pub fn finish(&mut self) -> Option<[f32; FRAME_SAMPLES]> {
        if self.delayed_peak == 0.0 {
            self.reset();
            return None;
        }
        let mut frame = [0.0; FRAME_SAMPLES];
        let start = self.gain;
        let inv_block = 1.0 / LIMITER_BLOCK_SAMPLES as f32;
        for (index, (out, sample)) in frame.iter_mut().zip(self.delayed).enumerate() {
            let gain = start * (1.0 - (index + 1) as f32 * inv_block);
            *out = (sample * gain).clamp(-1.0, 1.0);
        }
        self.reset();
        Some(frame)
    }

    #[allow(
        clippy::cast_precision_loss,
        reason = "LIMITER_BLOCK_SAMPLES is 16, well within exact f32 mantissa range"
    )]
    pub fn apply(&mut self, frame: &mut [f32; FRAME_SAMPLES]) {
        for sample in frame.iter_mut() {
            if !sample.is_finite() {
                *sample = 0.0;
            }
        }
        let target = |peak: f32| if peak > CEILING { CEILING / peak } else { 1.0 };

        let mut peaks = [0.0_f32; LIMITER_BLOCKS + 1];
        peaks[0] = self.delayed_peak;
        for (peak, block) in peaks[1..]
            .iter_mut()
            .zip(frame.as_chunks::<LIMITER_BLOCK_SAMPLES>().0)
        {
            *peak = block.iter().fold(0.0_f32, |acc, s| acc.max(s.abs()));
        }

        let input = *frame;
        let mut start = self.gain;
        let inv_block = 1.0 / LIMITER_BLOCK_SAMPLES as f32;

        for block in 0..LIMITER_BLOCKS {
            let source = if block == 0 {
                &self.delayed[..]
            } else {
                &input[(block - 1) * LIMITER_BLOCK_SAMPLES..block * LIMITER_BLOCK_SAMPLES]
            };
            let end = (start + (1.0 - start) * RELEASE)
                .min(target(peaks[block]))
                .min(target(peaks[block + 1]));
            let delta = end - start;
            let dst =
                &mut frame[block * LIMITER_BLOCK_SAMPLES..(block + 1) * LIMITER_BLOCK_SAMPLES];
            for (index, (out, sample)) in dst.iter_mut().zip(source).enumerate() {
                let gain = start + delta * (index + 1) as f32 * inv_block;
                *out = (sample * gain).clamp(-1.0, 1.0);
            }
            start = end;
        }

        self.gain = start;
        self.delayed
            .copy_from_slice(&input[FRAME_SAMPLES - LIMITER_BLOCK_SAMPLES..]);
        self.delayed_peak = peaks[LIMITER_BLOCKS];
    }
}

/// Combined smooth gain ramp and 1 ms lookahead peak limiter operating on 16-bit PCM frames.
#[derive(Debug, Default, Clone)]
pub struct PcmGainLimiter {
    ramp: GainRamp,
    limiter: LookaheadLimiter,
}

impl PcmGainLimiter {
    pub fn reset(&mut self) {
        self.ramp.reset();
        self.limiter.reset();
    }

    /// Scales `samples` smoothly to `pct` (0..=200%) and applies lookahead peak limiting.
    pub fn process_pct(&mut self, samples: &mut [i16; FRAME_SAMPLES], pct: u8) {
        #[cfg(feature = "tracy")]
        let _tracy_span = tracing::info_span!("audio.limiter_process_pct").entered();
        let mut buf = pcm_to_f32(samples);
        let gain = f32::from(pct.min(200)) / 100.0;
        self.ramp.apply(&mut buf, gain);
        self.limiter.apply(&mut buf);
        f32_to_pcm(&buf, samples);
    }

    /// Applies lookahead peak limiting at unity gain (100%), e.g. after AGC/leveler.
    pub fn limit_unity(&mut self, samples: &mut [i16; FRAME_SAMPLES]) {
        self.process_pct(samples, 100);
    }

    /// Returns a faded-out PCM tail for the final 1 ms delayed block, if non-silent.
    pub fn finish_pcm(&mut self) -> Option<[i16; FRAME_SAMPLES]> {
        self.ramp.reset();
        let tail = self.limiter.finish()?;
        let mut out = [0i16; FRAME_SAMPLES];
        f32_to_pcm(&tail, &mut out);
        Some(out)
    }
}

fn pcm_to_f32(samples: &[i16; FRAME_SAMPLES]) -> [f32; FRAME_SAMPLES] {
    std::array::from_fn(|i| f32::from(samples[i]) / PCM_SCALE)
}

fn f32_to_pcm(src: &[f32; FRAME_SAMPLES], dst: &mut [i16; FRAME_SAMPLES]) {
    for (out, &sample) in dst.iter_mut().zip(src.iter()) {
        let scaled = (sample * PCM_SCALE).round() as i32;
        *out = scaled.clamp(-32_768, 32_767) as i16;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boosted_speech_is_limited_smoothly_and_quiet_speech_passes_unchanged() {
        // Normal speech, a shout at 4x full scale, then quiet speech that recovers to unity gain.
        let amplitude = |n: usize| {
            if (3_200..6_400).contains(&n) {
                4.0
            } else {
                0.5
            }
        };
        let source = |n: usize| {
            if n % FRAME_SAMPLES == 7 {
                0.0
            } else {
                (n as f32 * 0.093).sin() * amplitude(n)
            }
        };

        let mut limiter = LookaheadLimiter::default();
        let mut previous = (0usize, 1.0_f32);

        for frame in 0..30 {
            let mut output: [f32; FRAME_SAMPLES] =
                std::array::from_fn(|i| source(frame * FRAME_SAMPLES + i));
            output[7] = f32::NAN;
            limiter.apply(&mut output);

            for (i, &out) in output.iter().enumerate() {
                assert!(out.abs() <= CEILING + 1e-6, "frame={frame} sample={i}");
                let Some(n) = (frame * FRAME_SAMPLES + i).checked_sub(LIMITER_BLOCK_SAMPLES) else {
                    continue;
                };
                if n < 3_200 - LIMITER_BLOCK_SAMPLES {
                    assert!(
                        (out - source(n)).abs() < 1e-6,
                        "quiet speech changed at {n}"
                    );
                }
                if source(n).abs() > 0.05 {
                    let gain = out / source(n);
                    let limit = 0.06 * (n - previous.0) as f32;
                    assert!((gain - previous.1).abs() <= limit, "gain stepped at {n}");
                    previous = (n, gain);
                }
            }
        }

        assert!(limiter.gain > 0.9, "gain did not recover: {}", limiter.gain);

        let tail = limiter.finish().expect("speech tail should be present");
        assert!(tail[0].abs() > 0.0);
        assert!(tail[LIMITER_BLOCK_SAMPLES - 1].abs() < 1e-6);
        assert!(tail[LIMITER_BLOCK_SAMPLES..].iter().all(|&s| s == 0.0));
        assert!(tail.iter().all(|&s| s.abs() <= CEILING));
        assert!(limiter.finish().is_none());
    }

    #[test]
    fn gain_ramp_interpolates_smoothly_across_slider_change() {
        let mut ramp = GainRamp::default();
        let mut frame1 = [1.0_f32; FRAME_SAMPLES];
        ramp.apply(&mut frame1, 0.5);
        assert!((frame1[0] - 0.5).abs() < 1e-6);
        assert!((frame1[FRAME_SAMPLES - 1] - 0.5).abs() < 1e-6);

        let mut frame2 = [1.0_f32; FRAME_SAMPLES];
        ramp.apply(&mut frame2, 1.5);
        assert!(frame2[0] > 0.5 && frame2[0] < 0.51);
        assert!((frame2[FRAME_SAMPLES - 1] - 1.5).abs() < 1e-5);
        for w in frame2.windows(2) {
            assert!(w[1] > w[0], "ramp must be monotonically increasing");
        }
    }

    #[test]
    fn pcm_gain_limiter_prevents_hard_clipping_at_200_percent() {
        let mut stage = PcmGainLimiter::default();
        let mut frame = [24_000i16; FRAME_SAMPLES];
        stage.process_pct(&mut frame, 200);
        // Ceiling 0.98 * 32768 = 32112.64 -> must never hit ±32767 hard clip.
        for &s in &frame {
            assert!(i32::from(s).abs() <= 32_114, "sample overshot ceiling: {s}");
        }
        let tail = stage.finish_pcm();
        assert!(tail.is_some());
        assert!(stage.finish_pcm().is_none());
    }
}
