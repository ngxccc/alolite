//! Linux audio backend dispatch: native PipeWire with automatic fallback to
//! `libpulse-simple`.

use anyhow::Result;

use crate::audio_backend::{
    AudioBackend, AudioDeviceList, PulseAudioBackend, PulseCapture, PulsePlayback,
};
use crate::pipewire_audio::{
    audio_backend_preference, is_pipewire_runtime_available, AudioBackendPreference,
    PipeWireAudioBackend, PipeWireCapture, PipeWirePlayback,
};

pub enum LinuxCapture {
    PipeWire(PipeWireCapture),
    Pulse(PulseCapture),
}

impl LinuxCapture {
    pub fn open(capture_dev: Option<&str>) -> Result<Self> {
        match audio_backend_preference() {
            AudioBackendPreference::Pulse => Ok(Self::Pulse(PulseCapture::open(capture_dev)?)),
            AudioBackendPreference::PipeWire => {
                Ok(Self::PipeWire(PipeWireCapture::open(capture_dev)?))
            }
            AudioBackendPreference::Auto => {
                if is_pipewire_runtime_available() {
                    if let Ok(pw) = PipeWireCapture::open(capture_dev) {
                        return Ok(Self::PipeWire(pw));
                    }
                }
                Ok(Self::Pulse(PulseCapture::open(capture_dev)?))
            }
        }
    }

    pub fn read_frame(&mut self, pcm: &mut [i16]) -> Result<()> {
        match self {
            Self::PipeWire(pw) => pw.read_frame(pcm),
            Self::Pulse(pa) => pa.read_frame(pcm),
        }
    }

    #[must_use]
    pub fn latency_us(&self) -> Option<u64> {
        match self {
            Self::PipeWire(pw) => pw.latency_us(),
            Self::Pulse(pa) => pa.latency_us(),
        }
    }
}

pub enum LinuxPlayback {
    PipeWire(PipeWirePlayback),
    Pulse(PulsePlayback),
}

impl LinuxPlayback {
    pub fn open(playback_dev: Option<&str>) -> Result<Self> {
        match audio_backend_preference() {
            AudioBackendPreference::Pulse => Ok(Self::Pulse(PulsePlayback::open(playback_dev)?)),
            AudioBackendPreference::PipeWire => {
                Ok(Self::PipeWire(PipeWirePlayback::open(playback_dev)?))
            }
            AudioBackendPreference::Auto => {
                if is_pipewire_runtime_available() {
                    if let Ok(pw) = PipeWirePlayback::open(playback_dev) {
                        return Ok(Self::PipeWire(pw));
                    }
                }
                Ok(Self::Pulse(PulsePlayback::open(playback_dev)?))
            }
        }
    }

    pub fn write_frame(&mut self, pcm: &[i16]) -> Result<()> {
        match self {
            Self::PipeWire(pw) => pw.write_frame(pcm),
            Self::Pulse(pa) => pa.write_frame(pcm),
        }
    }

    #[must_use]
    pub fn latency_us(&self) -> Option<u64> {
        match self {
            Self::PipeWire(pw) => pw.latency_us(),
            Self::Pulse(pa) => pa.latency_us(),
        }
    }
}

pub enum LinuxAudioBackend {
    PipeWire(PipeWireAudioBackend),
    Pulse(PulseAudioBackend),
}

impl LinuxAudioBackend {
    pub fn open(playback_dev: Option<&str>, capture_dev: Option<&str>) -> Result<Self> {
        Self::open_with_devices(playback_dev, capture_dev)
    }

    pub fn open_with_devices(
        playback_dev: Option<&str>,
        capture_dev: Option<&str>,
    ) -> Result<Self> {
        match audio_backend_preference() {
            AudioBackendPreference::Pulse => Ok(Self::Pulse(PulseAudioBackend::open(
                playback_dev,
                capture_dev,
            )?)),
            AudioBackendPreference::PipeWire => Ok(Self::PipeWire(
                PipeWireAudioBackend::open_with_devices(playback_dev, capture_dev)?,
            )),
            AudioBackendPreference::Auto => {
                if is_pipewire_runtime_available() {
                    if let Ok(pw) =
                        PipeWireAudioBackend::open_with_devices(playback_dev, capture_dev)
                    {
                        return Ok(Self::PipeWire(pw));
                    }
                }
                Ok(Self::Pulse(PulseAudioBackend::open(
                    playback_dev,
                    capture_dev,
                )?))
            }
        }
    }

    /// Enumerates audio devices via PulseAudio (`pipewire-pulse` on PipeWire systems).
    pub fn list_devices() -> Result<AudioDeviceList> {
        PulseAudioBackend::list_devices()
    }
}

impl AudioBackend for LinuxAudioBackend {
    fn name(&self) -> &'static str {
        match self {
            Self::PipeWire(pw) => pw.name(),
            Self::Pulse(pa) => pa.name(),
        }
    }

    fn read_frame(&mut self, pcm: &mut [i16]) -> Result<()> {
        match self {
            Self::PipeWire(pw) => pw.read_frame(pcm),
            Self::Pulse(pa) => pa.read_frame(pcm),
        }
    }

    fn write_frame(&mut self, pcm: &[i16]) -> Result<()> {
        match self {
            Self::PipeWire(pw) => pw.write_frame(pcm),
            Self::Pulse(pa) => pa.write_frame(pcm),
        }
    }

    fn total_latency_ms(&self) -> Option<i32> {
        match self {
            Self::PipeWire(pw) => pw.total_latency_ms(),
            Self::Pulse(pa) => pa.total_latency_ms(),
        }
    }
}
