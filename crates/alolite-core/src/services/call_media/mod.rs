//! Feature-gated ZRTC call media pipeline (`NetEq` jitter buffer, Opus codec, and audio I/O).
//!
//! System `libopus`, `libpulse-simple`, and optional WebRTC APM bindings are compiled only when
//! `alolite_call_native` is enabled (`call` feature on Linux, `docs/adr/0008-pure-rust-zrtc-audio-call-engine.md`).
//! Non-native targets and default builds provide [`NullAudioBackend`] and [`NullOpusDecoder`]/[`NullOpusEncoder`]
//! so headless, Windows MVP, and non-`call` builds stay green without native audio headers.

#[cfg(alolite_call_native)]
pub mod apm;
pub mod audio_backend;
pub mod engine;
pub mod leveler;
pub mod neteq;
pub mod opus_codec;
pub mod wav_dump;

/// Audio sample rate negotiated for ZRTC 1-1 calls (16 kHz wideband).
pub const SAMPLE_RATE_HZ: u32 = 16_000;

/// Mono channel count for ZRTC 1-1 voice calls.
pub const CHANNELS: usize = 1;

/// Samples per 20 ms playout/capture frame at 16 kHz mono (`16000 * 0.02 = 320`).
pub const FRAME_SAMPLES: usize = 320;

/// Maximum Opus packet duration in samples per channel (`120 ms` at 16 kHz = `1920`).
pub const MAX_OPUS_FRAME_SAMPLES: usize = 1_920;

/// PulseAudio playback `tlength` in bytes (`60 ms` = 3 frames of 320 `i16` samples = 1920 bytes).
pub const PLAYBACK_TLENGTH_BYTES: u32 = 1_920;

/// Whether native audio capture/playback and Opus encoding are compiled for this target.
pub const fn is_voice_call_supported() -> bool {
    cfg!(alolite_call_native)
}

/// Host voice-call capability flag and user-facing Vietnamese reason when unavailable.
pub fn voice_call_capability() -> (bool, Option<String>) {
    if is_voice_call_supported() {
        (true, None)
    } else {
        (
            false,
            Some("Gọi thoại hiện chưa hỗ trợ trên nền tảng này.".to_string()),
        )
    }
}

#[cfg(alolite_call_native)]
pub use apm::Apm;
pub use audio_backend::{
    list_audio_devices, normalize_device_id, AudioBackend, AudioDeviceInfo, AudioDeviceKind,
    AudioDeviceList, NullAudioBackend,
};
#[cfg(alolite_call_native)]
pub use audio_backend::{PulseAudioBackend, PulseCapture, PulsePlayback};
pub use leveler::{AudioLeveler, LevelerConfig};
pub use neteq::{NetEq, NetEqConfig, PopOutcome};
#[cfg(alolite_call_native)]
pub use opus_codec::{LibOpusDecoder, LibOpusEncoder};
pub use opus_codec::{NullOpusDecoder, NullOpusEncoder, OpusDecoderBackend, OpusEncoderBackend};
