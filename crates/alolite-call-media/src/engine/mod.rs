#![allow(
    clippy::let_underscore_must_use,
    reason = "Real-time audio/RTP loop ignores dropped channel/UDP sends"
)]

mod audio;
mod rtp;
mod runner;
#[cfg(test)]
mod tests;
mod video_session;

#[cfg(alolite_call_native)]
pub use audio::{pcm_level_pct, scale_pcm_pct};
pub use audio::{start_mic_test, MicTestHandle};
pub use rtp::{build_minimal_rtp, build_video_rtp, parse_video_rtp};

use std::future::Future;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;
#[cfg(test)]
use std::sync::Mutex as StdMutex;
use std::time::Duration;

use tokio::net::UdpSocket;
use tokio::sync::mpsc;

#[cfg(test)]
use alolite_protocol::call::zrtp::ControlBody;
use alolite_protocol::call::{RelayServerAddr, SrtpKeyMaterial};
#[cfg(test)]
use alolite_protocol::call::{SrtpContext, ZRTPPacket, ZrtpCmd};
#[cfg(test)]
use rtp::build_audio_rtcp_sr_sdes;

pub trait MediaTransport: Send + Sync {
    fn send_to(
        &self,
        buf: &[u8],
        target: SocketAddr,
    ) -> impl Future<Output = std::io::Result<usize>> + Send;

    fn recv_from<'a>(
        &'a self,
        buf: &'a mut [u8],
    ) -> impl Future<Output = std::io::Result<(usize, SocketAddr)>> + Send + 'a;
}

pub struct UdpMediaTransport(pub UdpSocket);

impl MediaTransport for UdpMediaTransport {
    fn send_to(
        &self,
        buf: &[u8],
        target: SocketAddr,
    ) -> impl Future<Output = std::io::Result<usize>> + Send {
        self.0.send_to(buf, target)
    }

    fn recv_from<'a>(
        &'a self,
        buf: &'a mut [u8],
    ) -> impl Future<Output = std::io::Result<(usize, SocketAddr)>> + Send + 'a {
        self.0.recv_from(buf)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallAudioMode {
    System,
    Null,
}

#[derive(Debug)]
pub enum MediaLoopCmd {
    Stop {
        send_end_call_pkt: bool,
    },
    SetMuted(bool),
    SetHeld(bool),
    SetCameraEnabled(bool),
    SetScreenShareEnabled(bool),
    SetCameraDevice(Option<String>),
    SetDevices {
        mic_id: Option<String>,
        speaker_id: Option<String>,
    },
}

#[derive(Debug)]
pub enum MediaLoopEvent {
    RelaySelected {
        relay: RelayServerAddr,
        public_p2p_addr: Option<String>,
    },
    MediaReady {
        call_id: u32,
    },
    MediaWatchdogTimeout,
    AudioDeviceOpened,
    AudioLevels {
        mic_level: u8,
        speaker_level: u8,
        mic_gain_pct: u8,
        speaker_gain_pct: u8,
    },
}

#[derive(Clone)]
pub struct CallAudioLevelState {
    pub mic_volume_pct: Arc<AtomicU8>,
    pub speaker_volume_pct: Arc<AtomicU8>,
    pub auto_mic_agc: Arc<AtomicBool>,
    pub auto_speaker_agc: Arc<AtomicBool>,
    pub ai_noise_suppression: Arc<AtomicBool>,
    pub live_mic_level: Arc<AtomicU8>,
    pub live_spk_level: Arc<AtomicU8>,
    pub live_mic_gain_pct: Arc<AtomicU8>,
    pub live_spk_gain_pct: Arc<AtomicU8>,
}

impl Default for CallAudioLevelState {
    fn default() -> Self {
        Self {
            mic_volume_pct: Arc::new(AtomicU8::new(100)),
            speaker_volume_pct: Arc::new(AtomicU8::new(100)),
            auto_mic_agc: Arc::new(AtomicBool::new(true)),
            auto_speaker_agc: Arc::new(AtomicBool::new(true)),
            ai_noise_suppression: Arc::new(AtomicBool::new(false)),
            live_mic_level: Arc::new(AtomicU8::new(0)),
            live_spk_level: Arc::new(AtomicU8::new(0)),
            live_mic_gain_pct: Arc::new(AtomicU8::new(100)),
            live_spk_gain_pct: Arc::new(AtomicU8::new(100)),
        }
    }
}

pub struct CallMediaConfig {
    pub call_id: u32,
    pub sess_id: String,
    pub is_caller: bool,
    pub uid: u32,
    pub relays: Vec<RelayServerAddr>,
    pub p2p_cands: Vec<SocketAddr>,
    pub peer_uid: u32,
    pub srtp_key: Option<SrtpKeyMaterial>,
    pub init_mic: Option<String>,
    pub init_spk: Option<String>,
    pub init_camera: Option<String>,
    pub init_camera_enabled: bool,
    pub echo_timeout: Duration,
    pub watchdog_timeout: Duration,
    pub audio_mode: CallAudioMode,
    pub levels: CallAudioLevelState,
    pub srtp_drop_count: Arc<AtomicU64>,
    pub dump_dir: std::path::PathBuf,
    pub video_hub: Arc<super::video::VideoFrameHub>,
}

pub struct CallMediaHandle {
    cmd_tx: mpsc::UnboundedSender<MediaLoopCmd>,
    task: Option<tokio::task::JoinHandle<()>>,
    stop_audio_flag: Arc<AtomicBool>,
}

impl CallMediaHandle {
    pub fn send_cmd(&self, cmd: MediaLoopCmd) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub async fn stop(mut self, send_end_call_pkt: bool) {
        let _ = self.cmd_tx.send(MediaLoopCmd::Stop { send_end_call_pkt });
        if let Some(task) = self.task.take() {
            let abort_handle = task.abort_handle();
            if tokio::time::timeout(Duration::from_secs(2), task)
                .await
                .is_err()
            {
                alolite_common::logger::log_error(
                    "call::media",
                    "media loop teardown timed out; aborting task",
                );
                abort_handle.abort();
            }
        }
        self.stop_audio_flag.store(true, Ordering::Release);
    }
}

impl Drop for CallMediaHandle {
    fn drop(&mut self) {
        self.stop_audio_flag.store(true, Ordering::Release);
        let _ = self.cmd_tx.send(MediaLoopCmd::Stop {
            send_end_call_pkt: false,
        });
        if let Some(task) = self.task.take() {
            if !task.is_finished() {
                task.abort();
            }
        }
    }
}

pub struct CallMediaEngine;

impl CallMediaEngine {
    pub fn start(
        config: CallMediaConfig,
        event_tx: mpsc::UnboundedSender<MediaLoopEvent>,
    ) -> CallMediaHandle {
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel::<MediaLoopCmd>();
        let stop_audio_flag = Arc::new(AtomicBool::new(false));
        let stop_for_task = Arc::clone(&stop_audio_flag);

        let task = tokio::spawn(async move {
            let socket = match UdpSocket::bind("0.0.0.0:0").await {
                Ok(sock) => sock,
                Err(e) => {
                    alolite_common::logger::log_error(
                        "call::udp",
                        &format!("UDP bind failed: {e}"),
                    );
                    return;
                }
            };
            Self::run(
                config,
                UdpMediaTransport(socket),
                cmd_rx,
                event_tx,
                stop_for_task,
            )
            .await;
        });

        CallMediaHandle {
            cmd_tx,
            task: Some(task),
            stop_audio_flag,
        }
    }

    pub async fn run<T: MediaTransport>(
        config: CallMediaConfig,
        transport: T,
        cmd_rx: mpsc::UnboundedReceiver<MediaLoopCmd>,
        event_tx: mpsc::UnboundedSender<MediaLoopEvent>,
        stop_audio_flag: Arc<AtomicBool>,
    ) {
        runner::run_media_loop(config, transport, cmd_rx, event_tx, stop_audio_flag).await;
    }
}
