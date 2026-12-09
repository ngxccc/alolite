#![allow(
    clippy::let_underscore_must_use,
    reason = "Real-time audio/RTP loop ignores dropped channel/UDP sends"
)]

mod audio;
mod rtp;
#[cfg(test)]
mod tests;

#[cfg(alolite_call_native)]
pub use audio::{pcm_level_pct, scale_pcm_pct};
pub use rtp::{build_minimal_rtp, build_video_rtp, parse_video_rtp};

use audio::{create_neteq, create_opus_encoder};
#[cfg(alolite_call_native)]
use audio::{spawn_audio_threads, AudioThreadsConfig};
use rtp::{
    build_audio_rtcp_sr_sdes, build_rtcp_pli, create_video_camera, create_video_decoder,
    create_video_encoder, create_video_encoder_with_size, decode_and_queue_audio,
    decode_video_rtp_packet, dispatch_p2p_outbound, is_init_response_ok, is_rtcp_keyframe_request,
    parse_init_response_public_addr, probe_local_ipv4, select_relay_with_echo,
};

use std::future::Future;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use tokio::net::UdpSocket;
use tokio::sync::mpsc;

use super::FRAME_SAMPLES;
use crate::clock::now_ms;
use crate::protocol::call::zrtp::{ControlBody, MSG_AUDIO_RTP_DOWN};
use crate::protocol::call::{
    P2pController, P2pRxOutcome, RelayServerAddr, ReqForwardSubCmd, SrtpContext, SrtpKeyMaterial,
    ZRTPPacket, ZrtpCmd,
};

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
    VideoFrame {
        is_local: bool,
        width: u32,
        height: u32,
        i420: Vec<u8>,
        is_keyframe: bool,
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
}

pub struct MicTestHandle {
    stop_flag: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl MicTestHandle {
    pub fn stop(mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(jh) = self.thread.take() {
            // Best-effort thread join during mic-test teardown; worker panics are non-fatal.
            let _ = jh.join();
        }
    }
}

pub fn start_mic_test<F>(
    norm_mic: Option<String>,
    audio_mode: CallAudioMode,
    levels: &CallAudioLevelState,
    on_levels: F,
) -> Option<MicTestHandle>
where
    F: Fn(u8, u8, u8, u8) + Send + 'static,
{
    #[cfg(alolite_call_native)]
    {
        if audio_mode != CallAudioMode::System {
            let _ = (norm_mic, levels, on_levels);
            return None;
        }
        use super::{
            media_timer, teardown, Apm, AudioLeveler, LevelerConfig, NativeCapture, PcmGainLimiter,
            CHANNELS, SAMPLE_RATE_HZ,
        };
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_worker = Arc::clone(&stop_flag);
        let auto_flag = Arc::clone(&levels.auto_mic_agc);
        let ai_ns_flag = Arc::clone(&levels.ai_noise_suppression);
        let vol_pct = Arc::clone(&levels.mic_volume_pct);
        let spk_gain = Arc::clone(&levels.live_spk_gain_pct);
        let mic_thread_guard = teardown::track_thread();
        let thread = std::thread::Builder::new()
            .name("alolite-mic-test".to_string())
            .spawn(move || {
                let _thread_guard = mic_thread_guard;
                let _media_timer = media_timer::acquire();
                let mut cap = match NativeCapture::open(norm_mic.as_deref()) {
                    Ok(c) => c,
                    Err(_) => return,
                };
                let apm = Apm::new(SAMPLE_RATE_HZ as i32, CHANNELS as i32, false, true, true).ok();
                let mut leveler = AudioLeveler::new(LevelerConfig::mic(), None);
                let mut limiter = PcmGainLimiter::default();
                let mut dfn: Option<alolite_deepfilternet::DeepFilterNet16k> = None;
                let mut buf = [0i16; FRAME_SAMPLES];
                let mut last_emit = std::time::Instant::now();
                while !stop_worker.load(Ordering::Relaxed) {
                    if cap.read_frame(&mut buf).is_err() {
                        std::thread::sleep(Duration::from_millis(20));
                        continue;
                    }
                    if let Some(ref a) = apm {
                        a.process_capture(&mut buf);
                    }
                    if ai_ns_flag.load(Ordering::Relaxed) {
                        let filter =
                            dfn.get_or_insert_with(alolite_deepfilternet::DeepFilterNet16k::new);
                        filter.process_i16(&mut buf);
                    } else if let Some(ref mut d) = dfn {
                        d.reset();
                    }
                    let gain_pct = if auto_flag.load(Ordering::Relaxed) {
                        leveler.process(&mut buf);
                        limiter.limit_unity(&mut buf);
                        leveler.gain_pct()
                    } else {
                        let pct = vol_pct.load(Ordering::Relaxed);
                        limiter.process_pct(&mut buf, pct);
                        pct
                    };
                    if last_emit.elapsed() >= Duration::from_millis(100) {
                        last_emit = std::time::Instant::now();
                        on_levels(
                            pcm_level_pct(&buf),
                            0,
                            gain_pct,
                            spk_gain.load(Ordering::Relaxed),
                        );
                    }
                }
            })
            .ok()?;
        Some(MicTestHandle {
            stop_flag,
            thread: Some(thread),
        })
    }
    #[cfg(not(alolite_call_native))]
    {
        let _ = (norm_mic, audio_mode, levels, on_levels);
        None
    }
}

pub struct CallMediaHandle {
    cmd_tx: mpsc::UnboundedSender<MediaLoopCmd>,
    task: tokio::task::JoinHandle<()>,
    stop_audio_flag: Arc<AtomicBool>,
}

impl CallMediaHandle {
    pub fn send_cmd(&self, cmd: MediaLoopCmd) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub async fn stop(self, send_end_call_pkt: bool) {
        let _ = self.cmd_tx.send(MediaLoopCmd::Stop { send_end_call_pkt });
        let abort_handle = self.task.abort_handle();
        if tokio::time::timeout(Duration::from_secs(2), self.task)
            .await
            .is_err()
        {
            crate::logger::log_error(
                "call::media",
                "media loop teardown timed out; aborting task",
            );
            abort_handle.abort();
        }
        self.stop_audio_flag.store(true, Ordering::Relaxed);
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
                    crate::logger::log_error("call::udp", &format!("UDP bind failed: {e}"));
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
            task,
            stop_audio_flag,
        }
    }

    pub async fn run<T: MediaTransport>(
        config: CallMediaConfig,
        transport: T,
        mut cmd_rx: mpsc::UnboundedReceiver<MediaLoopCmd>,
        event_tx: mpsc::UnboundedSender<MediaLoopEvent>,
        stop_audio_flag: Arc<AtomicBool>,
    ) {
        let CallMediaConfig {
            call_id,
            sess_id,
            is_caller,
            uid,
            relays,
            p2p_cands,
            peer_uid,
            srtp_key,
            init_mic,
            init_spk,
            init_camera,
            init_camera_enabled,
            echo_timeout,
            watchdog_timeout,
            audio_mode,
            levels,
            srtp_drop_count,
            dump_dir,
        } = config;

        let relay_addr: Option<SocketAddr> = if relays.is_empty() {
            None
        } else {
            select_relay_with_echo(&transport, &relays, uid, echo_timeout).await
        };
        crate::logger::call_debug(&format!(
            "[DEBUG-call] echo_done call_id={call_id} relay_found={} relay_addr={:?}",
            relay_addr.is_some(),
            relay_addr,
        ));

        let mut server_token = 0u32;
        let mut zrtp_ready = false;
        if let Some(target) = relay_addr {
            let init_pkt =
                ZRTPPacket::init_call(is_caller, 0, uid, call_id, peer_uid, sess_id.clone());
            let _ = transport.send_to(&init_pkt.encode(), target).await;

            let mut buf = [0u8; 2048];
            let deadline = tokio::time::Instant::now() + echo_timeout;
            while let Ok(Ok((n, _))) =
                tokio::time::timeout_at(deadline, transport.recv_from(&mut buf)).await
            {
                let decoded = ZRTPPacket::decode(&buf[..n]);
                crate::logger::call_debug(&format!(
                    "[DEBUG-call] init_rx n={n} decoded_ok={} pkt={:?}",
                    decoded.is_ok(),
                    decoded.as_ref().ok().map(|p| match p {
                        ZRTPPacket::Control {
                            is_reply,
                            cmd,
                            sub_cmd,
                            ..
                        } => format!("Control(reply={is_reply},cmd={cmd},sub={sub_cmd})"),
                        _ => "Other".to_string(),
                    })
                ));
                if let Ok(ZRTPPacket::Control {
                    is_reply: true,
                    cmd,
                    token,
                    body: ControlBody::Raw(bytes),
                    ..
                }) = decoded
                {
                    if cmd != ZrtpCmd::InitCallCaller as u16
                        && cmd != ZrtpCmd::InitCallCallee as u16
                    {
                        continue;
                    }
                    if is_init_response_ok(&bytes) {
                        server_token = if bytes.len() >= 12 {
                            u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]])
                        } else {
                            token
                        };
                        let public_addr = parse_init_response_public_addr(&bytes);
                        let matched_relay = relays
                            .iter()
                            .find(|r| r.ip == target.ip().to_string() && r.port == target.port())
                            .cloned()
                            .unwrap_or_else(|| RelayServerAddr {
                                ip: target.ip().to_string(),
                                port: target.port(),
                                server_type: 1,
                                rtcp_addr: None,
                                rtp_ipv6: None,
                                rtcp_ipv6: None,
                            });
                        let _ = event_tx.send(MediaLoopEvent::RelaySelected {
                            relay: matched_relay,
                            public_p2p_addr: public_addr,
                        });
                        zrtp_ready = true;
                    } else {
                        crate::logger::call_debug(&format!(
                            "[DEBUG-call] init_resp_non_zero len={} prefix={:02x?}",
                            bytes.len(),
                            &bytes[..bytes.len().min(8)]
                        ));
                        crate::logger::log_error(
                            "call::zrtp",
                            "InitResponse returned non-zero status",
                        );
                    }
                    break;
                }
            }
        }
        crate::logger::call_debug(&format!(
            "[DEBUG-call] zrtp_done call_id={call_id} zrtp_ready={zrtp_ready}"
        ));

        if !relays.is_empty() && !zrtp_ready {
            crate::logger::log_error(
                "call::zrtp",
                "relay Echo or ZRTP InitResponse failed/timed out; ending call",
            );
            let _ = event_tx.send(MediaLoopEvent::MediaWatchdogTimeout);
            return;
        }

        if zrtp_ready || (relays.is_empty() && !p2p_cands.is_empty()) {
            let _ = event_tx.send(MediaLoopEvent::MediaReady { call_id });
        }

        let muted_flag = Arc::new(AtomicBool::new(false));
        let held_flag = Arc::new(AtomicBool::new(false));
        let camera_flag = Arc::new(AtomicBool::new(init_camera_enabled));
        let mut video_assembler = super::video::VideoAssembler::new(false);
        let reopen_mic_flag = Arc::new(AtomicBool::new(false));
        let reopen_spk_flag = Arc::new(AtomicBool::new(false));
        let pending_devices = Arc::new(StdMutex::new((init_mic, init_spk)));
        let (tx_pcm_up, mut rx_pcm_up) = mpsc::channel::<[i16; FRAME_SAMPLES]>(16);
        let neteq = Arc::new(StdMutex::new(create_neteq()));

        #[cfg(alolite_call_native)]
        let spawned_threads = if audio_mode == CallAudioMode::System {
            let _ = event_tx.send(MediaLoopEvent::AudioDeviceOpened);
            spawn_audio_threads(AudioThreadsConfig {
                call_id,
                muted: Arc::clone(&muted_flag),
                held: Arc::clone(&held_flag),
                stop: Arc::clone(&stop_audio_flag),
                reopen_mic: Arc::clone(&reopen_mic_flag),
                reopen_spk: Arc::clone(&reopen_spk_flag),
                pending_devices: Arc::clone(&pending_devices),
                mic_volume_pct: Arc::clone(&levels.mic_volume_pct),
                speaker_volume_pct: Arc::clone(&levels.speaker_volume_pct),
                auto_mic_agc: Arc::clone(&levels.auto_mic_agc),
                auto_speaker_agc: Arc::clone(&levels.auto_speaker_agc),
                ai_noise_suppression: Arc::clone(&levels.ai_noise_suppression),
                live_mic_level: Arc::clone(&levels.live_mic_level),
                live_spk_level: Arc::clone(&levels.live_spk_level),
                live_mic_gain_pct: Arc::clone(&levels.live_mic_gain_pct),
                live_spk_gain_pct: Arc::clone(&levels.live_spk_gain_pct),
                tx_up: tx_pcm_up,
                neteq: Arc::clone(&neteq),
                dump_dir: dump_dir.clone(),
            })
        } else {
            let _ = &dump_dir;
            drop(tx_pcm_up);
            Vec::new()
        };
        #[cfg(not(alolite_call_native))]
        let spawned_threads: Vec<std::thread::JoinHandle<()>> = {
            let _ = &dump_dir;
            let _ = audio_mode;
            drop(tx_pcm_up);
            Vec::new()
        };

        let mut srtp_tx = srtp_key
            .as_ref()
            .and_then(|k| SrtpContext::from_combined(k.as_bytes()).ok());
        let mut srtp_rx = srtp_key
            .as_ref()
            .and_then(|k| SrtpContext::from_combined(k.as_bytes()).ok());
        let mut video_srtp_tx = srtp_key
            .as_ref()
            .and_then(|k| SrtpContext::from_combined(k.as_bytes()).ok());
        let mut video_srtp_rx = srtp_key
            .as_ref()
            .and_then(|k| SrtpContext::from_combined(k.as_bytes()).ok());
        let mut video_decoder = create_video_decoder();
        let mut video_encoder: Option<Box<dyn super::video::VideoEncoderBackend>> =
            init_camera_enabled.then(create_video_encoder);
        let mut video_camera: Option<Box<dyn super::video::CameraBackend>> =
            init_camera_enabled.then(|| create_video_camera(audio_mode, init_camera.as_deref()));
        let mut selected_camera_id = init_camera;
        let mut video_tx_seq: u16 = 1;
        let mut video_tx_ts: u32 = 0;
        let mut video_tx_frames: u64 = 0;
        let mut video_enc_dims: (u32, u32) = (
            super::video::DEFAULT_VIDEO_WIDTH,
            super::video::DEFAULT_VIDEO_HEIGHT,
        );

        let mut encoder = create_opus_encoder();
        let mut opus_out_buf = [0u8; 512];
        let mut p2p = P2pController::new(is_caller, call_id, uid, server_token, sess_id.clone());
        if let Some(ip) = probe_local_ipv4() {
            let _ = p2p.on_local_ip_probe(ip, now_ms());
        }
        if !p2p_cands.is_empty() {
            let probes = p2p.add_candidates(p2p_cands);
            dispatch_p2p_outbound(&transport, relay_addr, probes).await;
        }
        if let Some(target) = relay_addr {
            let prime = ZRTPPacket::Control {
                is_reply: false,
                magic: 0x01,
                field02: 0,
                seq: 1,
                uid,
                token: server_token,
                cmd: ZrtpCmd::ReqForward as u16,
                sub_cmd: ReqForwardSubCmd::ChannelPrime as u8,
                body: ControlBody::ForwardPrime([4, 0, 0, 0, 0, 0, 0, 0]),
            };
            let _ = transport.send_to(&prime.encode(), target).await;
        }

        let mut rtp_seq: u16 = 1;
        let mut tx_octets: u32 = 0;
        let mut last_rx_at = Instant::now();
        let mut recv_buf = [0u8; 2048];
        let mut ping_tick = tokio::time::interval(Duration::from_secs(5));
        let mut route_probe_tick = tokio::time::interval(Duration::from_secs(1));
        let mut change_addr_tick = tokio::time::interval(Duration::from_millis(500));
        let mut watchdog_tick = tokio::time::interval(Duration::from_millis(200));
        let mut levels_tick = tokio::time::interval(Duration::from_millis(100));
        let mut stats_tick = tokio::time::interval(Duration::from_secs(1));
        let mut video_tick = tokio::time::interval(Duration::from_millis(42));
        let mut tx_rtp: u64 = 0;
        let mut tx_enc_err: u64 = 0;
        let mut tx_srtp_err: u64 = 0;
        let mut rx_udp: u64 = 0;
        let mut rx_relay_audio: u64 = 0;
        let mut rx_relay_other: u64 = 0;
        let mut rx_p2p_audio: u64 = 0;
        let mut rx_decode_ok: u64 = 0;

        loop {
            tokio::select! {
                Some(cmd) = cmd_rx.recv() => {
                    match cmd {
                        MediaLoopCmd::SetMuted(m) => {
                            muted_flag.store(m, Ordering::Relaxed);
                        }
                        MediaLoopCmd::SetHeld(h) => {
                            held_flag.store(h, Ordering::Relaxed);
                        }
                        MediaLoopCmd::SetCameraEnabled(enabled) => {
                            let prev = camera_flag.swap(enabled, Ordering::Relaxed);
                            if enabled && !prev {
                                video_camera = Some(create_video_camera(
                                    audio_mode,
                                    selected_camera_id.as_deref(),
                                ));
                                video_encoder = Some(create_video_encoder());
                                video_enc_dims = (
                                    super::video::DEFAULT_VIDEO_WIDTH,
                                    super::video::DEFAULT_VIDEO_HEIGHT,
                                );
                                video_tx_frames = 0;
                            } else if !enabled && prev {
                                video_camera = None;
                                video_encoder = None;
                            }
                        }
                        MediaLoopCmd::SetCameraDevice(camera_id) => {
                            let changed = selected_camera_id != camera_id;
                            selected_camera_id = camera_id;
                            if changed && camera_flag.load(Ordering::Relaxed) {
                                video_camera = Some(create_video_camera(
                                    audio_mode,
                                    selected_camera_id.as_deref(),
                                ));
                            }
                        }
                        MediaLoopCmd::SetDevices { mic_id, speaker_id } => {
                            let (mic_changed, spk_changed) = {
                                let mut dev_g = pending_devices
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner());
                                let mc = dev_g.0 != mic_id;
                                let sc = dev_g.1 != speaker_id;
                                *dev_g = (mic_id, speaker_id);
                                (mc, sc)
                            };
                            if mic_changed {
                                reopen_mic_flag.store(true, Ordering::Release);
                            }
                            if spk_changed {
                                reopen_spk_flag.store(true, Ordering::Release);
                            }
                        }
                        MediaLoopCmd::Stop { send_end_call_pkt } => {
                            if send_end_call_pkt {
                                if let Some(target) = relay_addr {
                                    let end_pkt = ZRTPPacket::end_call(2, uid, server_token, call_id);
                                    let _ = transport.send_to(&end_pkt.encode(), target).await;
                                }
                            }
                            break;
                        }
                    }
                }
                Some(pcm) = rx_pcm_up.recv() => {
                    if (relay_addr.is_some() || p2p.active_peer().is_some())
                        && !held_flag.load(Ordering::Relaxed)
                    {
                        let effective_pcm = if muted_flag.load(Ordering::Relaxed) {
                            [0i16; FRAME_SAMPLES]
                        } else {
                            pcm
                        };
                        match encoder.encode(&effective_pcm, &mut opus_out_buf) {
                            Ok(enc_len) if enc_len > 0 => {
                                let rtp_pkt =
                                    build_minimal_rtp(rtp_seq, uid, &opus_out_buf[..enc_len]);
                                rtp_seq = rtp_seq.wrapping_add(1);
                                let wire_rtp = if let Some(ctx) = srtp_tx.as_mut() {
                                    match ctx.protect_rtp(&rtp_pkt) {
                                        Ok(pkt) => pkt,
                                        Err(e) => {
                                            tx_srtp_err += 1;
                                            crate::logger::log_error(
                                                "call::srtp",
                                                &format!("SRTP protect failed, dropping RTP packet: {e}"),
                                            );
                                            continue;
                                        }
                                    }
                                } else {
                                    rtp_pkt
                                };
                                tx_rtp += 1;
                                tx_octets = tx_octets.wrapping_add(enc_len as u32);
                                if tx_rtp == 1 {
                                    crate::logger::call_debug(&format!(
                                        "[DEBUG-call] first_tx_rtp seq={rtp_seq} ssrc={uid} has_token={} opus_len={enc_len} wire_len={}",
                                        server_token != 0,
                                        wire_rtp.len(),
                                    ));
                                }
                                let outbound = p2p.build_outbound_audio(wire_rtp);
                                dispatch_p2p_outbound(&transport, relay_addr, vec![outbound]).await;
                            }
                            Ok(_) => {}
                            Err(_) => {
                                tx_enc_err += 1;
                            }
                        }
                    }
                }
                Ok((n, src)) = transport.recv_from(&mut recv_buf) => {
                    rx_udp += 1;
                    match ZRTPPacket::decode(&recv_buf[..n]) {
                        Ok(ZRTPPacket::RelayMediaDown { msg_type, payload }) => {
                            if msg_type == MSG_AUDIO_RTP_DOWN {
                                rx_relay_audio += 1;
                                if !held_flag.load(Ordering::Relaxed)
                                    && decode_and_queue_audio(
                                        &payload,
                                        srtp_rx.as_mut(),
                                        &neteq,
                                        &srtp_drop_count,
                                    )
                                {
                                    rx_decode_ok += 1;
                                    last_rx_at = Instant::now();
                                    p2p.on_relay_audio_received(now_ms());
                                }
                            } else if msg_type == crate::protocol::call::zrtp::MSG_VIDEO_DOWN {
                                if !held_flag.load(Ordering::Relaxed)
                                    && decode_video_rtp_packet(
                                        &payload,
                                        video_srtp_rx.as_mut(),
                                        &mut video_assembler,
                                        video_decoder.as_mut(),
                                        &event_tx,
                                        &srtp_drop_count,
                                        now_ms(),
                                    )
                                {
                                    last_rx_at = Instant::now();
                                    if std::mem::take(&mut video_assembler.gap_detected) {
                                        let pli = build_rtcp_pli(uid, peer_uid);
                                        let out = p2p.build_outbound_video_rtcp(pli);
                                        dispatch_p2p_outbound(&transport, relay_addr, vec![out]).await;
                                    }
                                }
                            } else {
                                rx_relay_other += 1;
                                if rx_relay_other <= 3 {
                                    crate::logger::call_debug(&format!(
                                        "[DEBUG-call] rx_relay_other msg_type={msg_type} len={}",
                                        payload.len()
                                    ));
                                }
                            }
                        }
                        Ok(ZRTPPacket::P2p {
                            sender_role,
                            call_id: pkt_call_id,
                            kind,
                            body,
                            ..
                        }) => {
                            let (outcome, replies) = p2p.handle_p2p_packet(
                                src,
                                sender_role,
                                pkt_call_id,
                                kind,
                                body,
                                now_ms(),
                            );
                            dispatch_p2p_outbound(&transport, relay_addr, replies).await;
                            match outcome {
                                P2pRxOutcome::AudioMedia(payload) => {
                                    rx_p2p_audio += 1;
                                    if !held_flag.load(Ordering::Relaxed)
                                        && decode_and_queue_audio(
                                            &payload,
                                            srtp_rx.as_mut(),
                                            &neteq,
                                            &srtp_drop_count,
                                        )
                                    {
                                        rx_decode_ok += 1;
                                        last_rx_at = Instant::now();
                                    }
                                }
                                P2pRxOutcome::VideoMedia(payload) => {
                                    if !held_flag.load(Ordering::Relaxed)
                                        && decode_video_rtp_packet(
                                            &payload,
                                            video_srtp_rx.as_mut(),
                                            &mut video_assembler,
                                            video_decoder.as_mut(),
                                            &event_tx,
                                            &srtp_drop_count,
                                            now_ms(),
                                        )
                                    {
                                        last_rx_at = Instant::now();
                                        if std::mem::take(&mut video_assembler.gap_detected) {
                                            let pli = build_rtcp_pli(uid, peer_uid);
                                            let out = p2p.build_outbound_video_rtcp(pli);
                                            dispatch_p2p_outbound(&transport, relay_addr, vec![out])
                                                .await;
                                        }
                                    }
                                }
                                P2pRxOutcome::VideoRtcp(rtcp_payload) => {
                                    last_rx_at = Instant::now();
                                    if is_rtcp_keyframe_request(&rtcp_payload) {
                                        if let Some(enc) = video_encoder.as_mut() {
                                            enc.force_keyframe();
                                        }
                                    }
                                }
                                P2pRxOutcome::Handled | P2pRxOutcome::AudioRtcp(_) => {
                                    last_rx_at = Instant::now();
                                }
                                P2pRxOutcome::Drop => {}
                            }
                        }
                        Ok(ZRTPPacket::Control {
                            is_reply,
                            cmd,
                            sub_cmd,
                            token,
                            ..
                        }) => {
                            if is_reply {
                                last_rx_at = Instant::now();
                                if token != 0 {
                                    server_token = token;
                                }
                                p2p.on_server_reply(cmd, token);
                            } else if cmd == ZrtpCmd::ReqForward as u16 {
                                last_rx_at = Instant::now();
                                let replies = p2p.on_req_forward(sub_cmd);
                                dispatch_p2p_outbound(&transport, relay_addr, replies).await;
                            }
                        }
                        _ => {}
                    }
                }
                _ = ping_tick.tick() => {
                    if let Some(target) = relay_addr {
                        let ping = ZRTPPacket::ping(0, uid, server_token, sess_id.clone());
                        let _ = transport.send_to(&ping.encode(), target).await;
                    }
                }
                _ = route_probe_tick.tick() => {
                    if let Some(ip) = probe_local_ipv4() {
                        let pkts = p2p.on_local_ip_probe(ip, now_ms());
                        dispatch_p2p_outbound(&transport, relay_addr, pkts).await;
                    }
                }
                _ = change_addr_tick.tick() => {
                    let pkts = p2p.on_change_address_tick(now_ms());
                    dispatch_p2p_outbound(&transport, relay_addr, pkts).await;
                }
                _ = levels_tick.tick() => {
                    if audio_mode == CallAudioMode::System {
                        let _ = event_tx.send(MediaLoopEvent::AudioLevels {
                            mic_level: levels.live_mic_level.load(Ordering::Relaxed),
                            speaker_level: levels.live_spk_level.load(Ordering::Relaxed),
                            mic_gain_pct: levels.live_mic_gain_pct.load(Ordering::Relaxed),
                            speaker_gain_pct: levels.live_spk_gain_pct.load(Ordering::Relaxed),
                        });
                    }
                }
                _ = stats_tick.tick() => {
                    if tx_rtp > 0 && (relay_addr.is_some() || p2p.active_peer().is_some()) {
                        let rtp_ts = u32::from(rtp_seq).wrapping_mul(FRAME_SAMPLES as u32);
                        let rtcp = build_audio_rtcp_sr_sdes(
                            uid,
                            now_ms(),
                            rtp_ts,
                            tx_rtp as u32,
                            tx_octets,
                        );
                        let outbound = p2p.build_outbound_rtcp(rtcp);
                        dispatch_p2p_outbound(&transport, relay_addr, vec![outbound]).await;
                    }
                    let srtp_drop = srtp_drop_count.load(Ordering::Relaxed);
                    let (nq, ncarry) = {
                        let g = neteq.lock().unwrap_or_else(|e| e.into_inner());
                        (g.queued_packets(), g.carry_samples())
                    };
                    crate::logger::call_debug(&format!(
                        "[DEBUG-call] media_stats tx_rtp={tx_rtp} tx_enc_err={tx_enc_err} tx_srtp_err={tx_srtp_err} rx_udp={rx_udp} rx_relay_aud={rx_relay_audio} rx_relay_oth={rx_relay_other} rx_p2p_aud={rx_p2p_audio} rx_dec_ok={rx_decode_ok} srtp_drop={srtp_drop} neteq_q={nq} neteq_carry={ncarry} p2p_active={} srtp_tx={} srtp_rx={}",
                        p2p.active_peer().is_some(),
                        srtp_tx.is_some(),
                        srtp_rx.is_some(),
                    ));
                }
                _ = video_tick.tick() => {
                    if camera_flag.load(Ordering::Relaxed) && !held_flag.load(Ordering::Relaxed) {
                        if let Some(cam) = video_camera.as_mut() {
                            if let Ok(Some(frame)) = cam.read_i420_frame() {
                                let _ = event_tx.send(MediaLoopEvent::VideoFrame {
                                    is_local: true,
                                    width: frame.width,
                                    height: frame.height,
                                    i420: frame.data.clone(),
                                    is_keyframe: true,
                                });
                                if relay_addr.is_none() && p2p.active_peer().is_none() {
                                    continue;
                                }
                                if (frame.width, frame.height) != video_enc_dims {
                                    video_encoder = Some(create_video_encoder_with_size(
                                        frame.width,
                                        frame.height,
                                    ));
                                    video_enc_dims = (frame.width, frame.height);
                                    video_tx_frames = 0;
                                }
                                let Some(enc) = video_encoder.as_mut() else {
                                    continue;
                                };
                                if video_tx_frames == 0
                                    || video_tx_frames == 12
                                    || video_tx_frames == 36
                                    || video_tx_frames.is_multiple_of(48)
                                {
                                    enc.force_keyframe();
                                }
                                if let Ok(Some(encoded)) = enc.encode_i420(&frame) {
                                    video_tx_frames = video_tx_frames.saturating_add(1);
                                    let pt = if encoded.is_keyframe {
                                        super::video::VIDEO_KEY_PT
                                    } else {
                                        super::video::VIDEO_DELTA_PT
                                    };
                                    let chunks = super::video::packetize_h264_frame(
                                        &encoded.annex_b,
                                        super::video::MAX_VIDEO_CHUNK,
                                    );
                                    let count = chunks.len();
                                    let mut outbound_pkts = Vec::with_capacity(count);
                                    for (idx, chunk) in chunks.into_iter().enumerate() {
                                        let seq = video_tx_seq;
                                        video_tx_seq = video_tx_seq.wrapping_add(1);
                                        let rtp = build_video_rtp(
                                            seq,
                                            video_tx_ts,
                                            pt,
                                            idx + 1 == count,
                                            uid.max(1),
                                            &chunk,
                                        );
                                        let wire = if let Some(ctx) = video_srtp_tx.as_mut() {
                                            match ctx.protect_rtp(&rtp) {
                                                Ok(p) => p,
                                                Err(_) => {
                                                    tx_srtp_err += 1;
                                                    continue;
                                                }
                                            }
                                        } else {
                                            rtp
                                        };
                                        outbound_pkts.push(p2p.build_outbound_video(wire));
                                    }
                                    video_tx_ts = video_tx_ts.wrapping_add(3750);
                                    dispatch_p2p_outbound(&transport, relay_addr, outbound_pkts).await;
                                }
                            }
                        }
                    }
                }
                _ = watchdog_tick.tick() => {
                    // Do not fire MediaWatchdogTimeout while the call is intentionally held,
                    // since both endpoints may pause audio RTP during hold.
                    if held_flag.load(Ordering::Relaxed) {
                        last_rx_at = Instant::now();
                        continue;
                    }
                    if last_rx_at.elapsed() >= watchdog_timeout {
                        let _ = event_tx.send(MediaLoopEvent::MediaWatchdogTimeout);
                        break;
                    }
                }
            }
        }

        stop_audio_flag.store(true, Ordering::Relaxed);
        if !spawned_threads.is_empty() {
            let _ = tokio::task::spawn_blocking(move || {
                for jh in spawned_threads {
                    if jh.join().is_err() {
                        crate::logger::log_error("call::audio", "audio thread panicked");
                    }
                }
            })
            .await;
        }
    }
}
