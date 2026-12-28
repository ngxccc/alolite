#![allow(
    clippy::let_underscore_must_use,
    reason = "Real-time audio/RTP loop ignores dropped channel/UDP sends"
)]

mod audio;
mod rtp;
#[cfg(test)]
mod tests;
mod video_session;

#[cfg(alolite_call_native)]
pub use audio::{pcm_level_pct, scale_pcm_pct};
pub use audio::{start_mic_test, MicTestHandle};
pub use rtp::{build_minimal_rtp, build_video_rtp, parse_video_rtp};

use audio::{create_neteq, create_opus_encoder};
#[cfg(alolite_call_native)]
use audio::{spawn_audio_threads, AudioThreadsConfig};
use rtp::{
    build_audio_rtcp_sr_sdes, decode_and_queue_audio, dispatch_p2p_outbound,
    is_allowed_remote_addr, is_init_response_ok, parse_init_response_public_addr, probe_local_ipv4,
    select_relay_with_echo,
};
use video_session::{VideoMediaSession, VideoSessionConfig};

use std::future::Future;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use tokio::net::UdpSocket;
use tokio::sync::mpsc;

use super::FRAME_SAMPLES;
use alolite_common::clock::now_ms;
use alolite_protocol::call::zrtp::{ControlBody, MSG_AUDIO_RTP_DOWN};
use alolite_protocol::call::{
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
            video_hub,
        } = config;

        let p2p_cands: Vec<SocketAddr> = p2p_cands
            .into_iter()
            .filter(|addr| {
                let allowed = is_allowed_remote_addr(*addr);
                if !allowed {
                    alolite_common::logger::log_error(
                        "call::udp",
                        &format!("M-16: rejected unsafe P2P candidate address {addr}"),
                    );
                }
                allowed
            })
            .collect();

        let relay_addr: Option<SocketAddr> = if relays.is_empty() {
            None
        } else {
            select_relay_with_echo(&transport, &relays, uid, echo_timeout).await
        };
        alolite_common::logger::call_debug(&format!(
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
            while let Ok(Ok((n, from))) =
                tokio::time::timeout_at(deadline, transport.recv_from(&mut buf)).await
            {
                if from != target {
                    continue;
                }
                let decoded = ZRTPPacket::decode(&buf[..n]);
                alolite_common::logger::call_debug(&format!(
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
                        alolite_common::logger::call_debug(&format!(
                            "[DEBUG-call] init_resp_non_zero len={} prefix={:02x?}",
                            bytes.len(),
                            &bytes[..bytes.len().min(8)]
                        ));
                        alolite_common::logger::log_error(
                            "call::zrtp",
                            "InitResponse returned non-zero status",
                        );
                    }
                    break;
                }
            }
        }
        alolite_common::logger::call_debug(&format!(
            "[DEBUG-call] zrtp_done call_id={call_id} zrtp_ready={zrtp_ready}"
        ));

        if !relays.is_empty() && !zrtp_ready {
            alolite_common::logger::log_error(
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
        let reopen_mic_flag = Arc::new(AtomicBool::new(false));
        let reopen_spk_flag = Arc::new(AtomicBool::new(false));
        let pending_devices = Arc::new(StdMutex::new((init_mic, init_spk)));
        let (tx_pcm_up, mut rx_pcm_up) = mpsc::channel::<[i16; FRAME_SAMPLES]>(16);
        let neteq = Arc::new(StdMutex::new(create_neteq()));

        #[cfg(alolite_call_native)]
        let mut spawned_threads = if audio_mode == CallAudioMode::System {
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
        let mut spawned_threads: Vec<std::thread::JoinHandle<()>> = {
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
        let mut video = VideoMediaSession::new(
            VideoSessionConfig {
                uid,
                peer_uid,
                audio_mode,
                stop: Arc::clone(&stop_audio_flag),
                srtp_key,
                init_camera,
                init_camera_enabled,
                srtp_drop_count: Arc::clone(&srtp_drop_count),
                video_hub,
            },
            &mut spawned_threads,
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
            let pacer_has_packets = video.has_paced_packets();
            let pacer_wake = pacer_has_packets
                .then(|| video.next_pacer_wake(Instant::now()))
                .flatten();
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
                            video.set_camera_enabled(enabled);
                        }
                        MediaLoopCmd::SetScreenShareEnabled(enabled) => {
                            video.set_screen_share_enabled(enabled);
                        }
                        MediaLoopCmd::SetCameraDevice(camera_id) => {
                            video.set_camera_device(camera_id);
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
                                let Some(ctx) = srtp_tx.as_mut() else {
                                    tx_srtp_err += 1;
                                    if tx_srtp_err == 1 {
                                        alolite_common::logger::log_error(
                                            "call::srtp",
                                            "SRTP context missing; refusing to send plaintext RTP",
                                        );
                                    }
                                    continue;
                                };
                                let wire_rtp = match ctx.protect_rtp(&rtp_pkt) {
                                    Ok(pkt) => pkt,
                                    Err(e) => {
                                        tx_srtp_err += 1;
                                        alolite_common::logger::log_error(
                                            "call::srtp",
                                            &format!("SRTP protect failed, dropping RTP packet: {e}"),
                                        );
                                        continue;
                                    }
                                };
                                tx_rtp += 1;
                                tx_octets = tx_octets.wrapping_add(enc_len as u32);
                                if tx_rtp == 1 {
                                    alolite_common::logger::call_debug(&format!(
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
                            if relay_addr != Some(src) {
                                continue;
                            }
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
                            } else if msg_type == alolite_protocol::call::zrtp::MSG_VIDEO_DOWN {
                                let outcome = video.on_incoming_relay_video(
                                    &payload,
                                    held_flag.load(Ordering::Relaxed),
                                    now_ms(),
                                    &mut p2p,
                                );
                                if outcome.received_valid {
                                    last_rx_at = Instant::now();
                                }
                                if let Some(pli_out) = outcome.pli_outbound {
                                    dispatch_p2p_outbound(&transport, relay_addr, vec![pli_out]).await;
                                }
                            } else {
                                rx_relay_other += 1;
                                if rx_relay_other <= 3 {
                                    alolite_common::logger::call_debug(&format!(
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
                            if !is_allowed_remote_addr(src) {
                                continue;
                            }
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
                                    let outcome = video.on_incoming_video_rtp(
                                        &payload,
                                        held_flag.load(Ordering::Relaxed),
                                        now_ms(),
                                        &mut p2p,
                                    );
                                    if outcome.received_valid {
                                        last_rx_at = Instant::now();
                                    }
                                    if let Some(pli_out) = outcome.pli_outbound {
                                        dispatch_p2p_outbound(&transport, relay_addr, vec![pli_out])
                                            .await;
                                    }
                                }
                                P2pRxOutcome::VideoRtcp(rtcp_payload) => {
                                    last_rx_at = Instant::now();
                                    video.on_rtcp_payload(&rtcp_payload);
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
                            if relay_addr != Some(src) {
                                continue;
                            }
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
                    let vstats = video.stats();
                    alolite_common::logger::call_debug(&format!(
                        "[DEBUG-call] media_stats tx_rtp={tx_rtp} tx_enc_err={tx_enc_err} tx_srtp_err={} rx_udp={rx_udp} rx_relay_aud={rx_relay_audio} rx_relay_oth={rx_relay_other} rx_p2p_aud={rx_p2p_audio} rx_dec_ok={rx_decode_ok} srtp_drop={srtp_drop} neteq_q={nq} neteq_carry={ncarry} p2p_active={} srtp_tx={} srtp_rx={} tx_paced={} tx_pace_drop={} rx_pli={} rx_pli_sup={} ipc_yuv_coal={} ipc_h264_resync={} h264_pt={} v_bps={}",
                        tx_srtp_err + vstats.tx_srtp_err,
                        p2p.active_peer().is_some(),
                        srtp_tx.is_some(),
                        srtp_rx.is_some(),
                        vstats.paced_packets,
                        vstats.dropped_packets,
                        vstats.rx_pli_sent,
                        vstats.rx_pli_suppressed,
                        vstats.hub.yuv_coalesced,
                        vstats.hub.h264_resyncs,
                        vstats.hub.h264_passthrough,
                        vstats.target_bitrate,
                    ));
                }
                _ = video_tick.tick() => {
                    let has_route = relay_addr.is_some() || p2p.active_peer().is_some();
                    if let Some(pli_out) = video.on_video_tick(
                        held_flag.load(Ordering::Relaxed),
                        has_route,
                        now_ms(),
                        &mut p2p,
                    ) {
                        dispatch_p2p_outbound(&transport, relay_addr, vec![pli_out]).await;
                    }
                }
                Some(encoded) = video.recv_encoded() => {
                    let ready = video.on_encoded_frame(
                        encoded,
                        held_flag.load(Ordering::Relaxed),
                        &mut p2p,
                        Instant::now(),
                    );
                    if !ready.is_empty() {
                        dispatch_p2p_outbound(&transport, relay_addr, ready).await;
                    }
                }
                _ = async {
                    if let Some(wake) = pacer_wake {
                        tokio::time::sleep_until(tokio::time::Instant::from_std(wake)).await;
                    } else {
                        std::future::pending::<()>().await;
                    }
                }, if pacer_has_packets => {
                    let ready = video.poll_paced(Instant::now());
                    if !ready.is_empty() {
                        dispatch_p2p_outbound(&transport, relay_addr, ready).await;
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

        stop_audio_flag.store(true, Ordering::Release);
        let video_camera = video.shutdown();
        if video_camera.is_some() || !spawned_threads.is_empty() {
            let _ = tokio::task::spawn_blocking(move || {
                drop(video_camera);
                for jh in spawned_threads {
                    if jh.join().is_err() {
                        alolite_common::logger::log_error("call::audio", "audio thread panicked");
                    }
                }
            })
            .await;
        }
    }
}
