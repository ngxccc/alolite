#[cfg(alolite_call_native)]
pub mod apm;
pub mod audio_backend;
pub mod engine;
pub mod leveler;
pub mod neteq;
pub mod opus_codec;
pub mod screen;
pub mod video;
pub mod wav_dump;

pub const SAMPLE_RATE_HZ: u32 = 16_000;

pub const CHANNELS: usize = 1;

pub const FRAME_SAMPLES: usize = 320;

pub const MAX_OPUS_FRAME_SAMPLES: usize = 1_920;

pub const PLAYBACK_TLENGTH_BYTES: u32 = 1_920;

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
pub use audio_backend::{PulseAudioBackend, PulseCapture, PulsePlayback};
pub use leveler::{AudioLeveler, LevelerConfig};
pub use neteq::{NetEq, NetEqConfig, PopOutcome};
#[cfg(alolite_call_native)]
pub use opus_codec::{LibOpusDecoder, LibOpusEncoder};
pub use opus_codec::{NullOpusDecoder, NullOpusEncoder, OpusDecoderBackend, OpusEncoderBackend};

#[cfg(all(target_os = "linux", feature = "call"))]
pub use screen::XdgPortalScreenCapture;
pub use screen::{NullScreenCapture, ScreenCaptureBackend, ScreenCaptureInfo};
#[cfg(alolite_call_native)]
pub use video::{is_openh264_available, OpenH264Decoder, OpenH264Encoder, V4l2FfmpegCamera};
pub use video::{
    list_camera_devices, packetize_h264_frame, AssembledVideoFrame, CameraBackend,
    CameraDeviceInfo, EncodedVideoFrame, I420Frame, NullCameraBackend, NullVideoDecoder,
    NullVideoEncoder, VideoAssembler, VideoAssemblerStats, VideoCallPipeline, VideoDecoderBackend,
    VideoEncoderBackend, VideoRtpPacket,
};
