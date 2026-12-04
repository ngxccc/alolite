#![allow(
    clippy::let_underscore_must_use,
    reason = "Real-time audio/RTP loop ignores dropped channel/UDP sends"
)]

use std::future::Future;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use tokio::net::UdpSocket;
use tokio::sync::mpsc;

use super::{
    NetEq, NetEqConfig, NullOpusDecoder, NullOpusEncoder, OpusDecoderBackend, OpusEncoderBackend,
    FRAME_SAMPLES,
};
use crate::clock::{now_ms, unix_now};
use crate::protocol::call::zrtp::{ControlBody, MSG_AUDIO_RTP_DOWN};
use crate::protocol::call::{
    extract_rtp_payload, P2pController, P2pOutbound, P2pRxOutcome, RelayServerAddr,
    ReqForwardSubCmd, SrtpContext, SrtpKeyMaterial, ZRTPPacket, ZrtpCmd,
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
        use super::{Apm, AudioLeveler, LevelerConfig, PulseCapture, CHANNELS, SAMPLE_RATE_HZ};
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_worker = Arc::clone(&stop_flag);
        let auto_flag = Arc::clone(&levels.auto_mic_agc);
        let vol_pct = Arc::clone(&levels.mic_volume_pct);
        let spk_gain = Arc::clone(&levels.live_spk_gain_pct);
        let thread = std::thread::Builder::new()
            .name("alolite-mic-test".to_string())
            .spawn(move || {
                let mut cap = match PulseCapture::open(norm_mic.as_deref()) {
                    Ok(c) => c,
                    Err(_) => return,
                };
                let apm = Apm::new(SAMPLE_RATE_HZ as i32, CHANNELS as i32, false, true, true).ok();
                let mut leveler = AudioLeveler::new(LevelerConfig::mic(), None);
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
                    let gain_pct = if auto_flag.load(Ordering::Relaxed) {
                        leveler.process(&mut buf);
                        leveler.gain_pct()
                    } else {
                        let pct = vol_pct.load(Ordering::Relaxed);
                        scale_pcm_pct(&mut buf, pct);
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
        let camera_flag = Arc::new(AtomicBool::new(false));
        let screen_share_flag = Arc::new(AtomicBool::new(false));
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
        let mut video_encoder: Option<Box<dyn super::video::VideoEncoderBackend>> = None;
        let mut video_camera: Option<Box<dyn super::video::CameraBackend>> = None;
        let mut video_tx_seq: u16 = 1;
        let mut video_tx_ts: u32 = 0;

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
                                video_camera = Some(create_video_camera(audio_mode));
                                video_encoder = Some(create_video_encoder());
                            } else if !enabled && prev {
                                video_camera = None;
                                video_encoder = None;
                            }
                        }
                        MediaLoopCmd::SetScreenShareEnabled(enabled) => {
                            screen_share_flag.store(enabled, Ordering::Relaxed);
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
                        if let (Some(cam), Some(enc)) = (video_camera.as_mut(), video_encoder.as_mut()) {
                            if let Ok(Some(frame)) = cam.read_i420_frame() {
                                if let Ok(Some(encoded)) = enc.encode_i420(&frame) {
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

fn is_init_response_ok(payload: &[u8]) -> bool {
    if payload.len() >= 4 {
        i32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]) == 0
    } else if !payload.is_empty() {
        payload.iter().all(|&b| b == 0)
    } else {
        false
    }
}

fn parse_init_response_public_addr(payload: &[u8]) -> Option<String> {
    if payload.len() < 14 {
        return None;
    }
    let len = u16::from_le_bytes([payload[12], payload[13]]) as usize;
    if len == 0 || payload.len() < 14 + len {
        return None;
    }
    std::str::from_utf8(&payload[14..14 + len])
        .ok()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

async fn select_relay_with_echo<T: MediaTransport>(
    transport: &T,
    relays: &[RelayServerAddr],
    _uid: u32,
    timeout: Duration,
) -> Option<SocketAddr> {
    if relays.is_empty() {
        return None;
    }

    // Zalo relay Echo (cmd=5) requires magic fromId=0x003E9765 and callId=0x012F833C.
    let echo_pkt = ZRTPPacket::Control {
        is_reply: false,
        magic: 1,
        field02: 0,
        seq: 0,
        uid: 0x003E_9765,
        token: 0x012F_833C,
        cmd: ZrtpCmd::Echo as u16,
        sub_cmd: 0,
        body: ControlBody::Echo(unix_now().to_string()),
    };
    let encoded = echo_pkt.encode();
    for r in relays {
        if let Ok(addr) = format!("{}:{}", r.ip, r.port).parse::<SocketAddr>() {
            let _ = transport.send_to(&encoded, addr).await;
        }
    }

    let mut buf = [0u8; 512];
    if let Ok(Ok((_n, from))) = tokio::time::timeout(timeout, transport.recv_from(&mut buf)).await {
        return Some(from);
    }
    None
}

#[must_use]
pub fn build_video_rtp(
    seq: u16,
    ts: u32,
    pt: u8,
    marker: bool,
    ssrc: u32,
    payload: &[u8],
) -> Vec<u8> {
    let mut pkt = Vec::with_capacity(12 + payload.len());
    pkt.push(0x80);
    pkt.push((pt & 0x7f) | if marker { 0x80 } else { 0x00 });
    pkt.extend_from_slice(&seq.to_be_bytes());
    pkt.extend_from_slice(&ts.to_be_bytes());
    pkt.extend_from_slice(&ssrc.to_be_bytes());
    pkt.extend_from_slice(payload);
    pkt
}

#[must_use]
pub fn parse_video_rtp(rtp: &[u8]) -> Option<super::video::VideoRtpPacket> {
    if rtp.len() < 12 || (rtp[0] >> 6) != 2 {
        return None;
    }
    let cc = usize::from(rtp[0] & 0x0f);
    let mut off = 12 + cc * 4;
    let has_ext = (rtp[0] & 0x10) != 0;
    if has_ext {
        if rtp.len() < off + 4 {
            return None;
        }
        let ext_words = usize::from(u16::from_be_bytes([rtp[off + 2], rtp[off + 3]]));
        off += 4 + ext_words * 4;
    }
    let mut end = rtp.len();
    if (rtp[0] & 0x20) != 0 {
        if end <= off {
            return None;
        }
        let pad = usize::from(rtp[end - 1]);
        if pad == 0 || end < off + pad {
            return None;
        }
        end -= pad;
    }
    if off > end {
        return None;
    }
    Some(super::video::VideoRtpPacket {
        ts: u32::from_be_bytes([rtp[4], rtp[5], rtp[6], rtp[7]]),
        pt: rtp[1] & 0x7f,
        marker: (rtp[1] & 0x80) != 0,
        payload: rtp[off..end].to_vec(),
        seq: u16::from_be_bytes([rtp[2], rtp[3]]),
        roc: 0,
    })
}

fn decode_video_rtp_packet(
    payload: &[u8],
    srtp_rx: Option<&mut SrtpContext>,
    assembler: &mut super::video::VideoAssembler,
    decoder: &mut dyn super::video::VideoDecoderBackend,
    event_tx: &mpsc::UnboundedSender<MediaLoopEvent>,
    srtp_drop_count: &AtomicU64,
    now_ms: u64,
) -> bool {
    let rtp_bytes = if let Some(ctx) = srtp_rx {
        match ctx.unprotect_rtp(payload) {
            Ok(plain) => plain,
            Err(_) => {
                srtp_drop_count.fetch_add(1, Ordering::Relaxed);
                return false;
            }
        }
    } else {
        payload.to_vec()
    };
    let Some(pkt) = parse_video_rtp(&rtp_bytes) else {
        return false;
    };
    for assembled in assembler.push(&pkt, now_ms) {
        if let Ok(Some(frame)) = decoder.decode_annex_b(&assembled.data) {
            let _ = event_tx.send(MediaLoopEvent::VideoFrame {
                width: frame.width,
                height: frame.height,
                i420: frame.data,
                is_keyframe: assembled.key,
            });
        }
    }
    true
}

fn create_video_decoder() -> Box<dyn super::video::VideoDecoderBackend> {
    #[cfg(alolite_call_native)]
    if super::video::is_openh264_available() {
        if let Ok(dec) = super::video::OpenH264Decoder::new() {
            return Box::new(dec);
        }
    }
    Box::new(super::video::NullVideoDecoder::default())
}

fn create_video_encoder() -> Box<dyn super::video::VideoEncoderBackend> {
    #[cfg(alolite_call_native)]
    if super::video::is_openh264_available() {
        if let Ok(enc) = super::video::OpenH264Encoder::new(
            super::video::DEFAULT_VIDEO_WIDTH,
            super::video::DEFAULT_VIDEO_HEIGHT,
            500_000,
            super::video::DEFAULT_VIDEO_FPS,
        ) {
            return Box::new(enc);
        }
    }
    Box::new(super::video::NullVideoEncoder::default())
}

fn create_video_camera(audio_mode: CallAudioMode) -> Box<dyn super::video::CameraBackend> {
    #[cfg(alolite_call_native)]
    if audio_mode == CallAudioMode::System {
        if let Some(dev) = super::video::list_camera_devices().into_iter().next() {
            if let Ok(cam) = super::video::V4l2FfmpegCamera::open(
                &dev.id,
                super::video::DEFAULT_VIDEO_WIDTH,
                super::video::DEFAULT_VIDEO_HEIGHT,
                super::video::DEFAULT_VIDEO_FPS,
            ) {
                return Box::new(cam);
            }
        }
    }
    let _ = audio_mode;
    Box::new(super::video::NullCameraBackend::default())
}

fn build_rtcp_pli(sender_ssrc: u32, media_ssrc: u32) -> Vec<u8> {
    let mut pkt = Vec::with_capacity(12);
    pkt.push(0x81); // V=2, FMT=1 (PLI)
    pkt.push(206); // PSFB
    pkt.extend_from_slice(&2u16.to_be_bytes());
    pkt.extend_from_slice(&sender_ssrc.to_be_bytes());
    pkt.extend_from_slice(&media_ssrc.to_be_bytes());
    pkt
}

fn is_rtcp_keyframe_request(rtcp: &[u8]) -> bool {
    rtcp.len() >= 8 && (rtcp[0] >> 6) == 2 && rtcp[1] == 206 && matches!(rtcp[0] & 0x1f, 1 | 4)
}

pub fn build_minimal_rtp(seq: u16, ssrc: u32, payload: &[u8]) -> Vec<u8> {
    let effective_ssrc = if ssrc != 0 { ssrc } else { 1 };
    let mut rtp = Vec::with_capacity(20 + payload.len());
    // Match ZaloCall 1-1 audio RTP header: V=2, X=1 (0x90), PT=112 (marker on first packet),
    // 16 kHz timestamp (+320/frame), and RFC 8285 1-byte TWCC extension (id=5, len=2 bytes).
    rtp.push(0x90);
    rtp.push(if seq == 1 { 0x80 | 112 } else { 112 });
    rtp.extend_from_slice(&seq.to_be_bytes());
    rtp.extend_from_slice(&((seq as u32).wrapping_mul(FRAME_SAMPLES as u32)).to_be_bytes());
    rtp.extend_from_slice(&effective_ssrc.to_be_bytes());
    rtp.extend_from_slice(&[0xbe, 0xde, 0x00, 0x01, 0x51]);
    rtp.extend_from_slice(&seq.to_be_bytes());
    rtp.push(0x00);
    rtp.extend_from_slice(payload);
    rtp
}

fn build_audio_rtcp_sr_sdes(
    ssrc: u32,
    now_ms: u64,
    rtp_ts: u32,
    packets: u32,
    octets: u32,
) -> Vec<u8> {
    let effective_ssrc = if ssrc != 0 { ssrc } else { 1 };
    let secs = (now_ms / 1000) + 2_208_988_800;
    let frac = ((now_ms % 1000) << 32) / 1000;
    let mut rtcp = Vec::with_capacity(40);
    rtcp.extend_from_slice(&[0x80, 200, 0x00, 0x06]);
    rtcp.extend_from_slice(&effective_ssrc.to_be_bytes());
    rtcp.extend_from_slice(&(secs as u32).to_be_bytes());
    rtcp.extend_from_slice(&(frac as u32).to_be_bytes());
    rtcp.extend_from_slice(&rtp_ts.to_be_bytes());
    rtcp.extend_from_slice(&packets.to_be_bytes());
    rtcp.extend_from_slice(&octets.to_be_bytes());
    rtcp.extend_from_slice(&[0x81, 202, 0x00, 0x02]);
    rtcp.extend_from_slice(&effective_ssrc.to_be_bytes());
    rtcp.extend_from_slice(&[0x01, 0x00, 0x00, 0x00]);
    rtcp
}

fn decode_and_queue_audio(
    payload: &[u8],
    srtp_rx: Option<&mut SrtpContext>,
    neteq: &Arc<StdMutex<NetEq<Box<dyn OpusDecoderBackend>>>>,
    srtp_drop_count: &AtomicU64,
) -> bool {
    let plain_rtp = if let Some(ctx) = srtp_rx {
        match ctx.unprotect_rtp(payload) {
            Ok(p) => p,
            Err(e) => {
                let count = srtp_drop_count.fetch_add(1, Ordering::Relaxed) + 1;
                if count == 1 || count.is_power_of_two() {
                    crate::logger::call_debug(&format!(
                        "[DEBUG-call] srtp_rx_drop total={count} payload_len={} err={e}",
                        payload.len()
                    ));
                    crate::logger::log_error(
                        "call::srtp",
                        &format!("ADV-3: dropped unauthenticated SRTP packet (total={count})"),
                    );
                }
                return false;
            }
        }
    } else {
        payload.to_vec()
    };
    if let Ok((seq, opus_payload)) = extract_rtp_payload(&plain_rtp) {
        if opus_payload.is_empty() {
            return false;
        }
        let mut g = neteq.lock().unwrap_or_else(|e| e.into_inner());
        g.push(seq, opus_payload.to_vec());
        true
    } else {
        false
    }
}

async fn dispatch_p2p_outbound<T: MediaTransport>(
    transport: &T,
    relay_addr: Option<SocketAddr>,
    pkts: Vec<P2pOutbound>,
) {
    for item in pkts {
        match item {
            P2pOutbound::ToPeer(addr, pkt) => {
                let _ = transport.send_to(&pkt.encode(), addr).await;
            }
            P2pOutbound::ToRelay(pkt) => {
                if let Some(relay) = relay_addr {
                    let _ = transport.send_to(&pkt.encode(), relay).await;
                }
            }
        }
    }
}

fn probe_local_ipv4() -> Option<Ipv4Addr> {
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:53").ok()?;
    match sock.local_addr().ok()? {
        SocketAddr::V4(v4) => Some(*v4.ip()),
        SocketAddr::V6(_) => None,
    }
}

fn create_opus_encoder() -> Box<dyn OpusEncoderBackend> {
    #[cfg(alolite_call_native)]
    if let Ok(enc) = super::LibOpusEncoder::new(24_000) {
        return Box::new(enc);
    }
    Box::new(NullOpusEncoder)
}

fn create_neteq() -> NetEq<Box<dyn OpusDecoderBackend>> {
    let dec: Box<dyn OpusDecoderBackend> = {
        #[cfg(alolite_call_native)]
        {
            match super::LibOpusDecoder::new() {
                Ok(d) => Box::new(d),
                Err(_) => Box::new(NullOpusDecoder),
            }
        }
        #[cfg(not(alolite_call_native))]
        {
            Box::new(NullOpusDecoder)
        }
    };
    NetEq::new(dec, NetEqConfig::default())
}

impl OpusDecoderBackend for Box<dyn OpusDecoderBackend> {
    fn decode(&mut self, packet: &[u8], pcm: &mut [i16], decode_fec: bool) -> Result<usize> {
        (**self).decode(packet, pcm, decode_fec)
    }

    fn decode_plc(&mut self, pcm: &mut [i16], frame_samples: usize) -> Result<usize> {
        (**self).decode_plc(pcm, frame_samples)
    }
}

#[cfg(alolite_call_native)]
pub fn scale_pcm_pct(samples: &mut [i16], pct: u8) {
    if pct == 100 {
        return;
    }
    let factor = f32::from(pct) / 100.0;
    for s in samples.iter_mut() {
        let scaled = (f32::from(*s) * factor).round() as i32;
        *s = scaled.clamp(-32_768, 32_767) as i16;
    }
}

#[cfg(alolite_call_native)]
pub fn pcm_level_pct(samples: &[i16]) -> u8 {
    let db = super::AudioLeveler::compute_level_db(samples);
    let norm = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
    (norm * 100.0).round() as u8
}

#[cfg(alolite_call_native)]
struct AudioThreadsConfig {
    call_id: u32,
    muted: Arc<AtomicBool>,
    held: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    reopen_mic: Arc<AtomicBool>,
    reopen_spk: Arc<AtomicBool>,
    pending_devices: Arc<StdMutex<(Option<String>, Option<String>)>>,
    mic_volume_pct: Arc<AtomicU8>,
    speaker_volume_pct: Arc<AtomicU8>,
    auto_mic_agc: Arc<AtomicBool>,
    auto_speaker_agc: Arc<AtomicBool>,
    live_mic_level: Arc<AtomicU8>,
    live_spk_level: Arc<AtomicU8>,
    live_mic_gain_pct: Arc<AtomicU8>,
    live_spk_gain_pct: Arc<AtomicU8>,
    tx_up: mpsc::Sender<[i16; FRAME_SAMPLES]>,
    neteq: Arc<StdMutex<NetEq<Box<dyn OpusDecoderBackend>>>>,
    dump_dir: std::path::PathBuf,
}

#[cfg(alolite_call_native)]
fn spawn_audio_threads(config: AudioThreadsConfig) -> Vec<std::thread::JoinHandle<()>> {
    use std::sync::atomic::AtomicI32;

    use super::{
        normalize_device_id,
        wav_dump::{self, WavDumpMsg},
        Apm, AudioLeveler, LevelerConfig, PopOutcome, PulseCapture, PulsePlayback, CHANNELS,
        SAMPLE_RATE_HZ,
    };

    let AudioThreadsConfig {
        call_id,
        muted,
        held,
        stop,
        reopen_mic,
        reopen_spk,
        pending_devices,
        mic_volume_pct,
        speaker_volume_pct,
        auto_mic_agc,
        auto_speaker_agc,
        live_mic_level,
        live_spk_level,
        live_mic_gain_pct,
        live_spk_gain_pct,
        tx_up,
        neteq,
        dump_dir,
    } = config;

    let (cap_wav_tx, pb_wav_tx, wav_handle) = match wav_dump::start_from_env(call_id, &dump_dir) {
        Some((c, p, h)) => (Some(c), Some(p), Some(h)),
        None => (None, None, None),
    };

    let apm: Option<Arc<StdMutex<Apm>>> =
        match Apm::new(SAMPLE_RATE_HZ as i32, CHANNELS as i32, true, true, true) {
            Ok(a) => {
                crate::logger::call_debug("[DEBUG-call] webrtc_apm enabled (AEC+NS+HPF+AGC)");
                Some(Arc::new(StdMutex::new(a)))
            }
            Err(e) => {
                crate::logger::call_debug(&format!("[DEBUG-call] webrtc_apm unavailable: {e}"));
                None
            }
        };

    let cap_latency_ms = Arc::new(AtomicI32::new(20));
    let pb_latency_ms = Arc::new(AtomicI32::new(60));
    let far_active = Arc::new(AtomicBool::new(false));

    let (init_mic, init_spk) = pending_devices
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();

    let cap_stop = Arc::clone(&stop);
    let cap_held = Arc::clone(&held);
    let cap_pending = Arc::clone(&pending_devices);
    let cap_apm = apm.as_ref().map(Arc::clone);
    let cap_lat_out = Arc::clone(&cap_latency_ms);
    let cap_far_active = Arc::clone(&far_active);
    let cap_handle = std::thread::spawn(move || {
        let open_cap = |mic: Option<&str>| -> Option<PulseCapture> {
            match PulseCapture::open(normalize_device_id(mic)) {
                Ok(c) => {
                    crate::logger::call_debug(&format!(
                        "[DEBUG-call] capture_open ok mic={:?}",
                        normalize_device_id(mic)
                    ));
                    Some(c)
                }
                Err(e) => {
                    crate::logger::call_debug(&format!(
                        "[DEBUG-call] capture_open FAILED mic={:?} err={e}",
                        normalize_device_id(mic)
                    ));
                    crate::logger::log_error(
                        "call::audio",
                        &format!("PulseCapture open failed: {e}"),
                    );
                    None
                }
            }
        };

        let mut capture = open_cap(init_mic.as_deref());
        let mut mic_leveler =
            AudioLeveler::new(LevelerConfig::mic(), Some(Arc::clone(&cap_far_active)));
        let mut cap_buf = [0i16; FRAME_SAMPLES];
        let silence = [0i16; FRAME_SAMPLES];
        let mut last_stats_at = std::time::Instant::now();
        let mut cap_ok: u64 = 0;
        let mut cap_err: u64 = 0;
        let mut cap_peak: i32 = 0;
        let mut cap_max_ms: u128 = 0;
        let mut tx_up_drop: u64 = 0;

        while !cap_stop.load(Ordering::Relaxed) {
            if reopen_mic.swap(false, Ordering::AcqRel) {
                let mic = cap_pending
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .0
                    .clone();
                drop(capture);
                capture = open_cap(mic.as_deref());
            }

            let t0 = std::time::Instant::now();
            let read_ok = match capture.as_mut() {
                Some(cap) => match cap.read_frame(&mut cap_buf) {
                    Ok(()) => true,
                    Err(e) => {
                        cap_err += 1;
                        if cap_err == 1 {
                            crate::logger::call_debug(&format!(
                                "[DEBUG-call] audio_read_err err={e}"
                            ));
                        }
                        std::thread::sleep(Duration::from_millis(20));
                        false
                    }
                },
                None => {
                    std::thread::sleep(Duration::from_millis(20));
                    cap_buf = silence;
                    true
                }
            };

            if read_ok && !cap_held.load(Ordering::Relaxed) {
                cap_ok += 1;
                cap_max_ms = cap_max_ms.max(t0.elapsed().as_millis());
                let raw_buf = cap_buf;
                if !muted.load(Ordering::Relaxed) {
                    if let Some(ref a) = cap_apm {
                        a.lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .process_capture(&mut cap_buf);
                    }
                    if auto_mic_agc.load(Ordering::Relaxed) {
                        mic_leveler.process(&mut cap_buf);
                        live_mic_gain_pct.store(mic_leveler.gain_pct(), Ordering::Relaxed);
                    } else {
                        let pct = mic_volume_pct.load(Ordering::Relaxed);
                        scale_pcm_pct(&mut cap_buf, pct);
                        live_mic_gain_pct.store(pct, Ordering::Relaxed);
                    }
                    live_mic_level.store(pcm_level_pct(&cap_buf), Ordering::Relaxed);
                    for &s in &cap_buf {
                        cap_peak = cap_peak.max((s as i32).abs());
                    }
                    if let Some(ref tx) = cap_wav_tx {
                        let _ = tx.try_send(WavDumpMsg::Capture {
                            raw: raw_buf,
                            proc: cap_buf,
                        });
                    }
                    if tx_up.try_send(cap_buf).is_err() {
                        tx_up_drop += 1;
                    }
                } else {
                    live_mic_level.store(0, Ordering::Relaxed);
                    if let Some(ref tx) = cap_wav_tx {
                        let _ = tx.try_send(WavDumpMsg::Capture {
                            raw: raw_buf,
                            proc: silence,
                        });
                    }
                    if tx_up.try_send(silence).is_err() {
                        tx_up_drop += 1;
                    }
                }
            }

            if last_stats_at.elapsed() >= Duration::from_secs(1) {
                if let Some(us) = capture.as_ref().and_then(PulseCapture::latency_us) {
                    let ms = i32::try_from((us / 1000).min(200)).unwrap_or(20);
                    cap_lat_out.store(ms, Ordering::Relaxed);
                }
                crate::logger::call_debug(&format!(
                    "[DEBUG-call] capture_stats cap_ok={cap_ok} cap_err={cap_err} cap_peak={cap_peak} cap_max_ms={cap_max_ms} tx_up_drop={tx_up_drop}"
                ));
                last_stats_at = std::time::Instant::now();
                cap_ok = 0;
                cap_err = 0;
                cap_peak = 0;
                cap_max_ms = 0;
                tx_up_drop = 0;
            }
        }
    });

    let pb_pending = Arc::clone(&pending_devices);
    let pb_handle = std::thread::spawn(move || {
        let open_pb = |spk: Option<&str>| -> Option<PulsePlayback> {
            match PulsePlayback::open(normalize_device_id(spk)) {
                Ok(p) => {
                    crate::logger::call_debug(&format!(
                        "[DEBUG-call] playback_open ok spk={:?}",
                        normalize_device_id(spk)
                    ));
                    Some(p)
                }
                Err(e) => {
                    crate::logger::call_debug(&format!(
                        "[DEBUG-call] playback_open FAILED spk={:?} err={e}",
                        normalize_device_id(spk)
                    ));
                    crate::logger::log_error(
                        "call::audio",
                        &format!("PulsePlayback open failed: {e}"),
                    );
                    None
                }
            }
        };

        let mut playback = open_pb(init_spk.as_deref());
        let mut spk_leveler = AudioLeveler::new(LevelerConfig::speaker(), None);
        let mut last_far_speech = std::time::Instant::now()
            .checked_sub(Duration::from_secs(1))
            .unwrap_or_else(std::time::Instant::now);
        let mut play_buf = [0i16; FRAME_SAMPLES];
        let silence = [0i16; FRAME_SAMPLES];
        let mut last_stats_at = std::time::Instant::now();
        let mut play_ok: u64 = 0;
        let mut play_plc: u64 = 0;
        let mut play_buf_wait: u64 = 0;
        let mut play_err: u64 = 0;
        let mut play_peak: i32 = 0;
        let mut play_max_ms: u128 = 0;

        while !stop.load(Ordering::Relaxed) {
            if reopen_spk.swap(false, Ordering::AcqRel) {
                let spk = pb_pending
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .1
                    .clone();
                drop(playback);
                playback = open_pb(spk.as_deref());
            }

            let frame = if held.load(Ordering::Relaxed) {
                far_active.store(false, Ordering::Relaxed);
                live_spk_level.store(0, Ordering::Relaxed);
                silence
            } else {
                let outcome = {
                    let mut g = neteq.lock().unwrap_or_else(|e| e.into_inner());
                    g.pop_frame(&mut play_buf)
                };
                match outcome {
                    Ok(
                        PopOutcome::Decoded { .. } | PopOutcome::Carry | PopOutcome::FecRecovered,
                    ) => {
                        play_ok += 1;
                        if auto_speaker_agc.load(Ordering::Relaxed) {
                            spk_leveler.process(&mut play_buf);
                            live_spk_gain_pct.store(spk_leveler.gain_pct(), Ordering::Relaxed);
                        } else {
                            let pct = speaker_volume_pct.load(Ordering::Relaxed);
                            scale_pcm_pct(&mut play_buf, pct);
                            live_spk_gain_pct.store(pct, Ordering::Relaxed);
                        }
                        live_spk_level.store(pcm_level_pct(&play_buf), Ordering::Relaxed);
                        let sum_sq: i64 =
                            play_buf.iter().map(|&v| i64::from(v) * i64::from(v)).sum();
                        if sum_sq / FRAME_SAMPLES as i64 > 100_000 {
                            last_far_speech = std::time::Instant::now();
                            far_active.store(true, Ordering::Relaxed);
                        } else if last_far_speech.elapsed() >= Duration::from_millis(300) {
                            far_active.store(false, Ordering::Relaxed);
                        }
                        for &s in &play_buf {
                            play_peak = play_peak.max((s as i32).abs());
                        }
                        play_buf
                    }
                    Ok(PopOutcome::Plc) => {
                        play_plc += 1;
                        if auto_speaker_agc.load(Ordering::Relaxed) {
                            spk_leveler.process(&mut play_buf);
                            live_spk_gain_pct.store(spk_leveler.gain_pct(), Ordering::Relaxed);
                        } else {
                            let pct = speaker_volume_pct.load(Ordering::Relaxed);
                            scale_pcm_pct(&mut play_buf, pct);
                            live_spk_gain_pct.store(pct, Ordering::Relaxed);
                        }
                        live_spk_level.store(pcm_level_pct(&play_buf), Ordering::Relaxed);
                        play_buf
                    }
                    Ok(PopOutcome::Buffering) => {
                        play_buf_wait += 1;
                        live_spk_level.store(0, Ordering::Relaxed);
                        if last_far_speech.elapsed() >= Duration::from_millis(300) {
                            far_active.store(false, Ordering::Relaxed);
                        }
                        silence
                    }
                    Err(e) => {
                        play_err += 1;
                        live_spk_level.store(0, Ordering::Relaxed);
                        if play_err == 1 {
                            crate::logger::call_debug(&format!(
                                "[DEBUG-call] neteq_pop_err err={e}"
                            ));
                        }
                        silence
                    }
                }
            };

            if let Some(ref tx) = pb_wav_tx {
                let _ = tx.try_send(WavDumpMsg::Render(frame));
            }
            if let Some(ref a) = apm {
                a.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .process_render(&frame);
            }

            let t1 = std::time::Instant::now();
            match playback.as_mut() {
                Some(pb) => {
                    if let Err(e) = pb.write_frame(&frame) {
                        play_err += 1;
                        if play_err == 1 {
                            crate::logger::call_debug(&format!(
                                "[DEBUG-call] audio_write_err err={e}"
                            ));
                        }
                        std::thread::sleep(Duration::from_millis(20));
                    } else {
                        play_max_ms = play_max_ms.max(t1.elapsed().as_millis());
                    }
                }
                None => {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }

            if last_stats_at.elapsed() >= Duration::from_secs(1) {
                if let Some(us) = playback.as_ref().and_then(PulsePlayback::latency_us) {
                    let ms = i32::try_from((us / 1000).min(200)).unwrap_or(60);
                    pb_latency_ms.store(ms, Ordering::Relaxed);
                }
                let total_delay = (cap_latency_ms.load(Ordering::Relaxed)
                    + pb_latency_ms.load(Ordering::Relaxed))
                .clamp(20, 250);
                if let Some(ref a) = apm {
                    a.lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .set_delay_ms(total_delay);
                }
                crate::logger::call_debug(&format!(
                    "[DEBUG-call] playout_stats play_ok={play_ok} play_plc={play_plc} play_wait={play_buf_wait} play_err={play_err} play_peak={play_peak} play_max_ms={play_max_ms} apm_delay_ms={total_delay}"
                ));
                last_stats_at = std::time::Instant::now();
                play_ok = 0;
                play_plc = 0;
                play_buf_wait = 0;
                play_err = 0;
                play_peak = 0;
                play_max_ms = 0;
            }
        }
    });

    let mut handles = vec![cap_handle, pb_handle];
    if let Some(h) = wav_handle {
        handles.push(h);
    }
    handles
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeMediaTransport {
        rx_rx: tokio::sync::Mutex<mpsc::UnboundedReceiver<(Vec<u8>, SocketAddr)>>,
        sent: StdMutex<Vec<(Vec<u8>, SocketAddr)>>,
    }

    impl FakeMediaTransport {
        fn new() -> (Self, mpsc::UnboundedSender<(Vec<u8>, SocketAddr)>) {
            let (tx, rx) = mpsc::unbounded_channel();
            (
                Self {
                    rx_rx: tokio::sync::Mutex::new(rx),
                    sent: StdMutex::new(Vec::new()),
                },
                tx,
            )
        }
    }

    impl MediaTransport for FakeMediaTransport {
        async fn send_to(&self, buf: &[u8], target: SocketAddr) -> std::io::Result<usize> {
            self.sent.lock().unwrap().push((buf.to_vec(), target));
            Ok(buf.len())
        }

        async fn recv_from<'a>(
            &'a self,
            buf: &'a mut [u8],
        ) -> std::io::Result<(usize, SocketAddr)> {
            let mut rx = self.rx_rx.lock().await;
            match rx.recv().await {
                Some((data, addr)) => {
                    let n = data.len().min(buf.len());
                    buf[..n].copy_from_slice(&data[..n]);
                    Ok((n, addr))
                }
                None => Err(std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    "closed",
                )),
            }
        }
    }

    #[tokio::test]
    async fn media_engine_emits_watchdog_timeout_when_relay_echo_fails() {
        let (transport, _rx_tx) = FakeMediaTransport::new();
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
        let stop = Arc::new(AtomicBool::new(false));

        let config = CallMediaConfig {
            call_id: 42,
            sess_id: "sess".into(),
            is_caller: true,
            uid: 100,
            relays: vec![RelayServerAddr {
                ip: "127.0.0.1".into(),
                port: 9000,
                server_type: 1,
                rtcp_addr: None,
                rtp_ipv6: None,
                rtcp_ipv6: None,
            }],
            p2p_cands: Vec::new(),
            peer_uid: 200,
            srtp_key: None,
            init_mic: None,
            init_spk: None,
            echo_timeout: Duration::from_millis(20),
            watchdog_timeout: Duration::from_millis(50),
            audio_mode: CallAudioMode::Null,
            levels: CallAudioLevelState::default(),
            srtp_drop_count: Arc::new(AtomicU64::new(0)),
            dump_dir: std::env::temp_dir(),
        };

        CallMediaEngine::run(config, transport, cmd_rx, ev_tx, stop).await;
        drop(cmd_tx);

        let ev = ev_rx.recv().await.expect("expected MediaWatchdogTimeout");
        assert!(matches!(ev, MediaLoopEvent::MediaWatchdogTimeout));
    }

    #[tokio::test]
    async fn media_engine_completes_zrtp_handshake_and_stops_cleanly() {
        let (transport, rx_tx) = FakeMediaTransport::new();
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
        let stop = Arc::new(AtomicBool::new(false));

        let relay_addr: SocketAddr = "127.0.0.1:9001".parse().unwrap();
        let echo_reply = ZRTPPacket::Control {
            is_reply: true,
            magic: 1,
            field02: 0,
            seq: 0,
            uid: 100,
            token: 123,
            cmd: ZrtpCmd::Echo as u16,
            sub_cmd: 0,
            body: ControlBody::Raw(vec![0, 0, 0, 0]),
        };
        rx_tx.send((echo_reply.encode(), relay_addr)).unwrap();

        let mut init_body = vec![0u8; 12];
        init_body[8..12].copy_from_slice(&0x1122_3344u32.to_le_bytes());
        let init_reply = ZRTPPacket::Control {
            is_reply: true,
            magic: 1,
            field02: 0,
            seq: 1,
            uid: 100,
            token: 0x1122_3344,
            cmd: ZrtpCmd::InitCallCaller as u16,
            sub_cmd: 0,
            body: ControlBody::Raw(init_body),
        };
        rx_tx.send((init_reply.encode(), relay_addr)).unwrap();

        let config = CallMediaConfig {
            call_id: 77,
            sess_id: "sess77".into(),
            is_caller: true,
            uid: 100,
            relays: vec![RelayServerAddr {
                ip: "127.0.0.1".into(),
                port: 9001,
                server_type: 1,
                rtcp_addr: None,
                rtp_ipv6: None,
                rtcp_ipv6: None,
            }],
            p2p_cands: Vec::new(),
            peer_uid: 200,
            srtp_key: None,
            init_mic: None,
            init_spk: None,
            echo_timeout: Duration::from_millis(200),
            watchdog_timeout: Duration::from_secs(5),
            audio_mode: CallAudioMode::Null,
            levels: CallAudioLevelState::default(),
            srtp_drop_count: Arc::new(AtomicU64::new(0)),
            dump_dir: std::env::temp_dir(),
        };

        let run_task = tokio::spawn(async move {
            CallMediaEngine::run(config, transport, cmd_rx, ev_tx, stop).await;
        });

        let mut saw_relay = false;
        let mut saw_ready = false;
        while let Some(ev) = tokio::time::timeout(Duration::from_millis(300), ev_rx.recv())
            .await
            .ok()
            .flatten()
        {
            match ev {
                MediaLoopEvent::RelaySelected { .. } => saw_relay = true,
                MediaLoopEvent::MediaReady { call_id: 77 } => {
                    saw_ready = true;
                    break;
                }
                _ => {}
            }
        }
        assert!(saw_relay);
        assert!(saw_ready);

        cmd_tx
            .send(MediaLoopCmd::Stop {
                send_end_call_pkt: true,
            })
            .unwrap();
        run_task.await.unwrap();
    }

    #[test]
    fn build_and_parse_video_rtp_roundtrip() {
        let payload = vec![0x00, 0x00, 0x00, 0x01, 0x65, 0x88];
        let rtp = build_video_rtp(
            42,
            90_000,
            super::super::video::VIDEO_KEY_PT,
            true,
            12345,
            &payload,
        );
        let parsed = parse_video_rtp(&rtp).expect("parse video rtp");
        assert_eq!(parsed.seq, 42);
        assert_eq!(parsed.ts, 90_000);
        assert_eq!(parsed.pt, super::super::video::VIDEO_KEY_PT);
        assert!(parsed.marker);
        assert_eq!(parsed.payload, payload);
    }

    #[test]
    fn parse_video_rtp_rejects_invalid_padding() {
        let mut rtp = build_video_rtp(
            1,
            1000,
            super::super::video::VIDEO_KEY_PT,
            true,
            999,
            &[0x00, 0x00, 0x00, 0x01, 0x65],
        );
        // Set P bit (0x20) and bogus padding length = 250 (> payload).
        rtp[0] |= 0x20;
        *rtp.last_mut().unwrap() = 250;
        assert!(parse_video_rtp(&rtp).is_none());

        // Padding length == 0 is also invalid per RFC 3550.
        *rtp.last_mut().unwrap() = 0;
        assert!(parse_video_rtp(&rtp).is_none());
    }

    #[test]
    fn rtcp_pli_roundtrip_and_detection() {
        let pli = build_rtcp_pli(100, 200);
        assert_eq!(pli.len(), 12);
        assert!(is_rtcp_keyframe_request(&pli));
        // Non-PLI RTCP (SR PT=200) must not trigger keyframe request.
        let sr = build_audio_rtcp_sr_sdes(100, 1_700_000_000_000, 160, 1, 50);
        assert!(!is_rtcp_keyframe_request(&sr));
    }

    #[test]
    fn decode_video_rtp_packet_with_srtp_emits_video_frame() {
        let key_bytes = [0x42u8; 30];
        let mut srtp_tx = SrtpContext::from_combined(&key_bytes).unwrap();
        let mut srtp_rx = SrtpContext::from_combined(&key_bytes).unwrap();
        let mut assembler = super::super::video::VideoAssembler::new(false);
        let mut decoder = super::super::video::NullVideoDecoder {
            width: 320,
            height: 240,
        };
        let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
        let drops = AtomicU64::new(0);

        let rtp = build_video_rtp(
            1,
            90_000,
            super::super::video::VIDEO_KEY_PT,
            true,
            1001,
            &[0x00, 0x00, 0x00, 0x01, 0x65, 0x88],
        );
        let protected = srtp_tx.protect_rtp(&rtp).unwrap();
        let ok = decode_video_rtp_packet(
            &protected,
            Some(&mut srtp_rx),
            &mut assembler,
            &mut decoder,
            &ev_tx,
            &drops,
            1000,
        );
        assert!(ok);
        assert_eq!(drops.load(Ordering::Relaxed), 0);
        let ev = ev_rx.try_recv().expect("expected VideoFrame event");
        match ev {
            MediaLoopEvent::VideoFrame {
                width,
                height,
                is_keyframe,
                ..
            } => {
                assert_eq!(width, 320);
                assert_eq!(height, 240);
                assert!(is_keyframe);
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }
}
