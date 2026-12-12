use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Mutex;

use sonora::config::{EchoCanceller, HighPassFilter, NoiseSuppression, NoiseSuppressionLevel};
use sonora::{AudioProcessing, Config, StreamConfig};

const MIN_SAMPLE_RATE_HZ: i32 = 8_000;
const MAX_SAMPLE_RATE_HZ: i32 = 384_000;

struct ApmInner {
    apm: AudioProcessing,
    chunk_samples: usize,
    scratch: Vec<i16>,
}

pub struct Apm {
    inner: Mutex<ApmInner>,
    delay_ms: AtomicI32,
}

impl Apm {
    pub fn new(
        sample_rate_hz: i32,
        channels: i32,
        aec_enabled: bool,
        ns_enabled: bool,
        hpf_enabled: bool,
    ) -> Result<Self, String> {
        if !(MIN_SAMPLE_RATE_HZ..=MAX_SAMPLE_RATE_HZ).contains(&sample_rate_hz) {
            return Err(format!(
                "WebRTC AudioProcessing unavailable: invalid sample rate {sample_rate_hz}"
            ));
        }
        if channels <= 0 || channels > i32::from(u16::MAX) {
            return Err(format!(
                "WebRTC AudioProcessing unavailable: invalid channel count {channels}"
            ));
        }

        let rate = sample_rate_hz as u32;
        let ch = channels as u16;
        let stream_config = StreamConfig::new(rate, ch);
        let chunk_samples = stream_config.num_frames() * usize::from(ch);
        if chunk_samples == 0 {
            return Err("WebRTC AudioProcessing unavailable: empty 10ms frame".to_string());
        }

        let config = Config {
            echo_canceller: aec_enabled.then(EchoCanceller::default),
            high_pass_filter: hpf_enabled.then(HighPassFilter::default),
            noise_suppression: ns_enabled.then(|| NoiseSuppression {
                level: NoiseSuppressionLevel::High,
                ..Default::default()
            }),
            ..Default::default()
        };

        let apm = AudioProcessing::builder()
            .config(config)
            .capture_config(stream_config)
            .render_config(stream_config)
            .build();

        Ok(Self {
            inner: Mutex::new(ApmInner {
                apm,
                chunk_samples,
                scratch: vec![0i16; chunk_samples],
            }),
            delay_ms: AtomicI32::new(60),
        })
    }

    pub fn process_render(&self, pcm: &[i16]) {
        if pcm.is_empty() {
            return;
        }
        let Ok(mut inner) = self.inner.lock() else {
            return;
        };
        let ApmInner {
            apm,
            chunk_samples,
            scratch,
        } = &mut *inner;
        for chunk in pcm.chunks_exact(*chunk_samples) {
            if let Err(_err) = apm.process_render_i16(chunk, scratch) {
                break;
            }
        }
    }

    pub fn process_capture(&self, pcm: &mut [i16]) {
        if pcm.is_empty() {
            return;
        }
        let delay = self.delay_ms.load(Ordering::Relaxed);
        let Ok(mut inner) = self.inner.lock() else {
            return;
        };
        let ApmInner {
            apm,
            chunk_samples,
            scratch,
        } = &mut *inner;
        if delay >= 0 && apm.set_stream_delay_ms(delay).is_err() {
            // Sonora clamps out-of-range delay values internally.
        }
        for chunk in pcm.chunks_exact_mut(*chunk_samples) {
            scratch.copy_from_slice(chunk);
            if let Err(_err) = apm.process_capture_i16(scratch, chunk) {
                break;
            }
        }
    }

    pub fn set_delay_ms(&self, delay_ms: i32) {
        self.delay_ms.store(delay_ms, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apm_lifecycle_or_graceful_fallback() {
        let apm_res = Apm::new(16_000, 1, true, true, true);
        assert!(apm_res.is_ok());
        let Ok(apm) = apm_res else {
            return;
        };
        let render = vec![500i16; 320];
        apm.process_render(&render);
        let mut capture = vec![500i16; 320];
        apm.process_capture(&mut capture);
        assert_eq!(capture.len(), 320);
    }
}
