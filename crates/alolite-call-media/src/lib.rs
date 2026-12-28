#[cfg(alolite_call_native)]
pub mod apm;
pub mod audio_backend;
#[cfg(alolite_call_native)]
pub mod dfn_weights;
pub mod engine;
pub mod leveler;
pub mod limiter;
pub mod media_timer;
pub mod neteq;
pub mod opus_codec;
pub mod ringtone;
pub mod screen;
pub mod teardown;
pub mod video;
pub mod wav_dump;
#[cfg(all(alolite_call_native, target_os = "windows"))]
pub mod winmm_audio;

pub const SAMPLE_RATE_HZ: u32 = 16_000;

pub const CHANNELS: usize = 1;

pub const FRAME_SAMPLES: usize = 320;

pub const MAX_OPUS_FRAME_SAMPLES: usize = 1_920;

pub const PLAYBACK_TLENGTH_BYTES: u32 = 1_920;

pub const fn is_native_call_supported() -> bool {
    cfg!(alolite_call_native)
}

pub fn set_dfn_weights_cache_path(path: std::path::PathBuf) {
    #[cfg(alolite_call_native)]
    dfn_weights::set_weights_cache_path(path);
    #[cfg(not(alolite_call_native))]
    drop(path);
}

pub const fn is_voice_call_supported() -> bool {
    cfg!(alolite_call_native)
}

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
pub use audio_backend::{NativeAudioBackend, NativeCapture, NativePlayback};
#[cfg(all(alolite_call_native, target_os = "linux"))]
pub use audio_backend::{PulseAudioBackend, PulseCapture, PulsePlayback};
pub use leveler::{AudioLeveler, LevelerConfig};
pub use limiter::{GainRamp, LookaheadLimiter, PcmGainLimiter, LIMITER_BLOCK_SAMPLES};
pub use neteq::{NetEq, NetEqConfig, PopOutcome};
#[cfg(alolite_call_native)]
pub use opus_codec::{LibOpusDecoder, LibOpusEncoder};
pub use opus_codec::{NullOpusDecoder, NullOpusEncoder, OpusDecoderBackend, OpusEncoderBackend};
pub use ringtone::{
    is_supported_ringtone_extension, resolve_ringtone_source, validate_custom_audio_path,
    RingtoneSource, RingtoneValidationError, ALLOWED_RINGTONE_EXTENSIONS, MAX_RINGTONE_FILE_BYTES,
};

#[cfg(all(target_os = "linux", feature = "call"))]
pub use screen::XdgPortalScreenCapture;
pub use screen::{NullScreenCapture, ScreenCaptureBackend, ScreenCaptureInfo};
#[cfg(all(alolite_call_native, target_os = "linux"))]
pub use video::V4l2FfmpegCamera;
#[cfg(alolite_call_native)]
pub use video::{is_openh264_available, OpenH264Decoder, OpenH264Encoder};
pub use video::{
    list_camera_devices, packetize_h264_frame, AssembledVideoFrame, CameraBackend,
    CameraDeviceInfo, EncodedVideoFrame, I420Frame, NullCameraBackend, NullVideoDecoder,
    NullVideoEncoder, RtpPacer, VideoAssembler, VideoAssemblerStats, VideoDecoderBackend,
    VideoEncoderBackend, VideoFrame, VideoFrameHub, VideoFrameSubscription, VideoPixelFormat,
    VideoRtpPacket,
};
