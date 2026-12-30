#![allow(
    clippy::let_underscore_must_use,
    reason = "Real-time audio/RTP loop ignores dropped channel/UDP sends"
)]

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use tokio::sync::mpsc;

use alolite_common::clock::now_ms;
use alolite_protocol::call::zrtp::{ControlBody, MSG_AUDIO_RTP_DOWN};
use alolite_protocol::call::{
    P2pController, P2pRxOutcome, RelayServerAddr, ReqForwardSubCmd, SrtpContext, ZRTPPacket,
    ZrtpCmd,
};

use crate::neteq::NetEq;
use crate::opus_codec::{OpusDecoderBackend, OpusEncoderBackend};
use crate::FRAME_SAMPLES;

use super::audio::{create_neteq, create_opus_encoder};
#[cfg(alolite_call_native)]
use super::audio::{spawn_audio_threads, AudioThreadsConfig};
use super::rtp::{
    build_audio_rtcp_sr_sdes, build_minimal_rtp, decode_and_queue_audio, dispatch_p2p_outbound,
    is_allowed_remote_addr, is_init_response_ok, parse_init_response_public_addr, probe_local_ipv4,
    select_relay_with_echo,
};
use super::video_session::{VideoMediaSession, VideoSessionConfig};
use super::{
    CallAudioLevelState, CallAudioMode, CallMediaConfig, MediaLoopCmd, MediaLoopEvent,
    MediaTransport,
};

struct HandshakeResult {
    relay_addr: Option<SocketAddr>,
    server_token: u32,
    zrtp_ready: bool,
}

#[allow(
    clippy::too_many_arguments,
    reason = "initial relay echo and ZRTP init_call handshake"
)]
async fn handshake_relay<T: MediaTransport>(
    transport: &T,
    relays: &[RelayServerAddr],
    call_id: u32,
    sess_id: &str,
    is_caller: bool,
    uid: u32,
    peer_uid: u32,
    echo_timeout: Duration,
    event_tx: &mpsc::UnboundedSender<MediaLoopEvent>,
) -> HandshakeResult {
    let relay_addr: Option<SocketAddr> = if relays.is_empty() {
        None
    } else {
        select_relay_with_echo(transport, relays, uid, echo_timeout).await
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
            ZRTPPacket::init_call(is_caller, 0, uid, call_id, peer_uid, sess_id.to_string());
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
                if cmd != ZrtpCmd::InitCallCaller as u16 && cmd != ZrtpCmd::InitCallCallee as u16 {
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
    HandshakeResult {
        relay_addr,
        server_token,
        zrtp_ready,
    }
}

struct MediaLoopRunner<T: MediaTransport> {
    call_id: u32,
    sess_id: String,
    uid: u32,
    relay_addr: Option<SocketAddr>,
    server_token: u32,
    audio_mode: CallAudioMode,
    watchdog_timeout: Duration,
    levels: CallAudioLevelState,
    srtp_drop_count: Arc<AtomicU64>,
    muted_flag: Arc<AtomicBool>,
    held_flag: Arc<AtomicBool>,
    reopen_mic_flag: Arc<AtomicBool>,
    reopen_spk_flag: Arc<AtomicBool>,
    pending_devices: Arc<StdMutex<(Option<String>, Option<String>)>>,
    neteq: Arc<StdMutex<NetEq<Box<dyn OpusDecoderBackend>>>>,
    srtp_tx: Option<SrtpContext>,
    srtp_rx: Option<SrtpContext>,
    video: VideoMediaSession,
    encoder: Box<dyn OpusEncoderBackend>,
    opus_out_buf: [u8; 512],
    p2p: P2pController,
    transport: T,
    event_tx: mpsc::UnboundedSender<MediaLoopEvent>,
    rtp_seq: u16,
    tx_octets: u32,
    last_rx_at: Instant,
    tx_rtp: u64,
    tx_enc_err: u64,
    tx_srtp_err: u64,
    rx_udp: u64,
    rx_relay_audio: u64,
    rx_relay_other: u64,
    rx_p2p_audio: u64,
    rx_decode_ok: u64,
}

impl<T: MediaTransport> MediaLoopRunner<T> {
    async fn handle_cmd(&mut self, cmd: MediaLoopCmd) -> bool {
        match cmd {
            MediaLoopCmd::SetMuted(m) => self.muted_flag.store(m, Ordering::Relaxed),
            MediaLoopCmd::SetHeld(h) => self.held_flag.store(h, Ordering::Relaxed),
            MediaLoopCmd::SetCameraEnabled(enabled) => self.video.set_camera_enabled(enabled),
            MediaLoopCmd::SetScreenShareEnabled(enabled) => {
                self.video.set_screen_share_enabled(enabled);
            }
            MediaLoopCmd::SetCameraDevice(camera_id) => self.video.set_camera_device(camera_id),
            MediaLoopCmd::SetDevices { mic_id, speaker_id } => {
                let (mic_changed, spk_changed) = {
                    let mut dev_g = self
                        .pending_devices
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    let mc = dev_g.0 != mic_id;
                    let sc = dev_g.1 != speaker_id;
                    *dev_g = (mic_id, speaker_id);
                    (mc, sc)
                };
                if mic_changed {
                    self.reopen_mic_flag.store(true, Ordering::Release);
                }
                if spk_changed {
                    self.reopen_spk_flag.store(true, Ordering::Release);
                }
            }
            MediaLoopCmd::Stop { send_end_call_pkt } => {
                if send_end_call_pkt {
                    if let Some(target) = self.relay_addr {
                        let end_pkt =
                            ZRTPPacket::end_call(2, self.uid, self.server_token, self.call_id);
                        let _ = self.transport.send_to(&end_pkt.encode(), target).await;
                    }
                }
                return true;
            }
        }
        false
    }

    async fn handle_uplink_pcm(&mut self, pcm: [i16; FRAME_SAMPLES]) {
        if (self.relay_addr.is_none() && self.p2p.active_peer().is_none())
            || self.held_flag.load(Ordering::Relaxed)
        {
            return;
        }
        let effective_pcm = if self.muted_flag.load(Ordering::Relaxed) {
            [0i16; FRAME_SAMPLES]
        } else {
            pcm
        };
        match self.encoder.encode(&effective_pcm, &mut self.opus_out_buf) {
            Ok(enc_len) if enc_len > 0 => {
                let rtp_pkt =
                    build_minimal_rtp(self.rtp_seq, self.uid, &self.opus_out_buf[..enc_len]);
                self.rtp_seq = self.rtp_seq.wrapping_add(1);
                let Some(ctx) = self.srtp_tx.as_mut() else {
                    self.tx_srtp_err += 1;
                    if self.tx_srtp_err == 1 {
                        alolite_common::logger::log_error(
                            "call::srtp",
                            "SRTP context missing; refusing to send plaintext RTP",
                        );
                    }
                    return;
                };
                let wire_rtp = match ctx.protect_rtp(&rtp_pkt) {
                    Ok(pkt) => pkt,
                    Err(e) => {
                        self.tx_srtp_err += 1;
                        alolite_common::logger::log_error(
                            "call::srtp",
                            &format!("SRTP protect failed, dropping RTP packet: {e}"),
                        );
                        return;
                    }
                };
                self.tx_rtp += 1;
                self.tx_octets = self.tx_octets.wrapping_add(enc_len as u32);
                if self.tx_rtp == 1 {
                    alolite_common::logger::call_debug(&format!(
                        "[DEBUG-call] first_tx_rtp seq={} ssrc={} has_token={} opus_len={enc_len} wire_len={}",
                        self.rtp_seq,
                        self.uid,
                        self.server_token != 0,
                        wire_rtp.len(),
                    ));
                }
                let outbound = self.p2p.build_outbound_audio(wire_rtp);
                dispatch_p2p_outbound(&self.transport, self.relay_addr, vec![outbound]).await;
            }
            Ok(_) => {}
            Err(_) => self.tx_enc_err += 1,
        }
    }

    async fn handle_udp_packet(&mut self, bytes: &[u8], src: SocketAddr) {
        self.rx_udp += 1;
        match ZRTPPacket::decode(bytes) {
            Ok(ZRTPPacket::RelayMediaDown { msg_type, payload }) => {
                if self.relay_addr != Some(src) {
                    return;
                }
                if msg_type == MSG_AUDIO_RTP_DOWN {
                    self.rx_relay_audio += 1;
                    if !self.held_flag.load(Ordering::Relaxed)
                        && decode_and_queue_audio(
                            &payload,
                            self.srtp_rx.as_mut(),
                            &self.neteq,
                            &self.srtp_drop_count,
                        )
                    {
                        self.rx_decode_ok += 1;
                        self.last_rx_at = Instant::now();
                        self.p2p.on_relay_audio_received(now_ms());
                    }
                } else if msg_type == alolite_protocol::call::zrtp::MSG_VIDEO_DOWN {
                    let outcome = self.video.on_incoming_relay_video(
                        &payload,
                        self.held_flag.load(Ordering::Relaxed),
                        now_ms(),
                        &mut self.p2p,
                    );
                    if outcome.received_valid {
                        self.last_rx_at = Instant::now();
                    }
                    if let Some(pli_out) = outcome.pli_outbound {
                        dispatch_p2p_outbound(&self.transport, self.relay_addr, vec![pli_out])
                            .await;
                    }
                } else {
                    self.rx_relay_other += 1;
                    if self.rx_relay_other <= 3 {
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
                    return;
                }
                let (outcome, replies) =
                    self.p2p
                        .handle_p2p_packet(src, sender_role, pkt_call_id, kind, body, now_ms());
                dispatch_p2p_outbound(&self.transport, self.relay_addr, replies).await;
                match outcome {
                    P2pRxOutcome::AudioMedia(payload) => {
                        self.rx_p2p_audio += 1;
                        if !self.held_flag.load(Ordering::Relaxed)
                            && decode_and_queue_audio(
                                &payload,
                                self.srtp_rx.as_mut(),
                                &self.neteq,
                                &self.srtp_drop_count,
                            )
                        {
                            self.rx_decode_ok += 1;
                            self.last_rx_at = Instant::now();
                        }
                    }
                    P2pRxOutcome::VideoMedia(payload) => {
                        let outcome = self.video.on_incoming_video_rtp(
                            &payload,
                            self.held_flag.load(Ordering::Relaxed),
                            now_ms(),
                            &mut self.p2p,
                        );
                        if outcome.received_valid {
                            self.last_rx_at = Instant::now();
                        }
                        if let Some(pli_out) = outcome.pli_outbound {
                            dispatch_p2p_outbound(&self.transport, self.relay_addr, vec![pli_out])
                                .await;
                        }
                    }
                    P2pRxOutcome::VideoRtcp(rtcp_payload) => {
                        self.last_rx_at = Instant::now();
                        self.video.on_rtcp_payload(&rtcp_payload);
                    }
                    P2pRxOutcome::Handled | P2pRxOutcome::AudioRtcp(_) => {
                        self.last_rx_at = Instant::now();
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
                if self.relay_addr != Some(src) {
                    return;
                }
                if is_reply {
                    self.last_rx_at = Instant::now();
                    if token != 0 {
                        self.server_token = token;
                    }
                    self.p2p.on_server_reply(cmd, token);
                } else if cmd == ZrtpCmd::ReqForward as u16 {
                    self.last_rx_at = Instant::now();
                    let replies = self.p2p.on_req_forward(sub_cmd);
                    dispatch_p2p_outbound(&self.transport, self.relay_addr, replies).await;
                }
            }
            _ => {}
        }
    }

    async fn handle_stats_tick(&mut self) {
        if self.tx_rtp > 0 && (self.relay_addr.is_some() || self.p2p.active_peer().is_some()) {
            let rtp_ts = u32::from(self.rtp_seq).wrapping_mul(FRAME_SAMPLES as u32);
            let rtcp = build_audio_rtcp_sr_sdes(
                self.uid,
                now_ms(),
                rtp_ts,
                self.tx_rtp as u32,
                self.tx_octets,
            );
            let outbound = self.p2p.build_outbound_rtcp(rtcp);
            dispatch_p2p_outbound(&self.transport, self.relay_addr, vec![outbound]).await;
        }
        let srtp_drop = self.srtp_drop_count.load(Ordering::Relaxed);
        let (nq, ncarry) = {
            let g = self.neteq.lock().unwrap_or_else(|e| e.into_inner());
            (g.queued_packets(), g.carry_samples())
        };
        let vstats = self.video.stats();
        alolite_common::logger::call_debug(&format!(
            "[DEBUG-call] media_stats tx_rtp={} tx_enc_err={} tx_srtp_err={} rx_udp={} rx_relay_aud={} rx_relay_oth={} rx_p2p_aud={} rx_dec_ok={} srtp_drop={srtp_drop} neteq_q={nq} neteq_carry={ncarry} p2p_active={} srtp_tx={} srtp_rx={} tx_paced={} tx_pace_drop={} rx_pli={} rx_pli_sup={} ipc_yuv_coal={} ipc_h264_resync={} h264_pt={} v_bps={}",
            self.tx_rtp,
            self.tx_enc_err,
            self.tx_srtp_err + vstats.tx_srtp_err,
            self.rx_udp,
            self.rx_relay_audio,
            self.rx_relay_other,
            self.rx_p2p_audio,
            self.rx_decode_ok,
            self.p2p.active_peer().is_some(),
            self.srtp_tx.is_some(),
            self.srtp_rx.is_some(),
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

    async fn run_event_loop(
        &mut self,
        cmd_rx: &mut mpsc::UnboundedReceiver<MediaLoopCmd>,
        rx_pcm_up: &mut mpsc::Receiver<[i16; FRAME_SAMPLES]>,
    ) {
        let mut recv_buf = [0u8; 2048];
        let mut ping_tick = tokio::time::interval(Duration::from_secs(5));
        let mut route_probe_tick = tokio::time::interval(Duration::from_secs(1));
        let mut change_addr_tick = tokio::time::interval(Duration::from_millis(500));
        let mut watchdog_tick = tokio::time::interval(Duration::from_millis(200));
        let mut levels_tick = tokio::time::interval(Duration::from_millis(100));
        let mut stats_tick = tokio::time::interval(Duration::from_secs(1));
        let mut video_tick = tokio::time::interval(Duration::from_millis(42));

        loop {
            let pacer_has_packets = self.video.has_paced_packets();
            let pacer_wake = pacer_has_packets
                .then(|| self.video.next_pacer_wake(Instant::now()))
                .flatten();
            tokio::select! {
                Some(cmd) = cmd_rx.recv() => {
                    if self.handle_cmd(cmd).await {
                        break;
                    }
                }
                Some(pcm) = rx_pcm_up.recv() => {
                    self.handle_uplink_pcm(pcm).await;
                }
                Ok((n, src)) = self.transport.recv_from(&mut recv_buf) => {
                    self.handle_udp_packet(&recv_buf[..n], src).await;
                }
                _ = ping_tick.tick() => {
                    if let Some(target) = self.relay_addr {
                        let ping = ZRTPPacket::ping(0, self.uid, self.server_token, self.sess_id.clone());
                        let _ = self.transport.send_to(&ping.encode(), target).await;
                    }
                }
                _ = route_probe_tick.tick() => {
                    if let Some(ip) = probe_local_ipv4() {
                        let pkts = self.p2p.on_local_ip_probe(ip, now_ms());
                        dispatch_p2p_outbound(&self.transport, self.relay_addr, pkts).await;
                    }
                }
                _ = change_addr_tick.tick() => {
                    let pkts = self.p2p.on_change_address_tick(now_ms());
                    dispatch_p2p_outbound(&self.transport, self.relay_addr, pkts).await;
                }
                _ = levels_tick.tick() => {
                    if self.audio_mode == CallAudioMode::System {
                        let _ = self.event_tx.send(MediaLoopEvent::AudioLevels {
                            mic_level: self.levels.live_mic_level.load(Ordering::Relaxed),
                            speaker_level: self.levels.live_spk_level.load(Ordering::Relaxed),
                            mic_gain_pct: self.levels.live_mic_gain_pct.load(Ordering::Relaxed),
                            speaker_gain_pct: self.levels.live_spk_gain_pct.load(Ordering::Relaxed),
                        });
                    }
                }
                _ = stats_tick.tick() => {
                    self.handle_stats_tick().await;
                }
                _ = video_tick.tick() => {
                    let has_route = self.relay_addr.is_some() || self.p2p.active_peer().is_some();
                    if let Some(pli_out) = self.video.on_video_tick(
                        self.held_flag.load(Ordering::Relaxed),
                        has_route,
                        now_ms(),
                        &mut self.p2p,
                    ) {
                        dispatch_p2p_outbound(&self.transport, self.relay_addr, vec![pli_out]).await;
                    }
                }
                Some(encoded) = self.video.recv_encoded() => {
                    let ready = self.video.on_encoded_frame(
                        encoded,
                        self.held_flag.load(Ordering::Relaxed),
                        &mut self.p2p,
                        Instant::now(),
                    );
                    if !ready.is_empty() {
                        dispatch_p2p_outbound(&self.transport, self.relay_addr, ready).await;
                    }
                }
                _ = async {
                    if let Some(wake) = pacer_wake {
                        tokio::time::sleep_until(tokio::time::Instant::from_std(wake)).await;
                    } else {
                        std::future::pending::<()>().await;
                    }
                }, if pacer_has_packets => {
                    let ready = self.video.poll_paced(Instant::now());
                    if !ready.is_empty() {
                        dispatch_p2p_outbound(&self.transport, self.relay_addr, ready).await;
                    }
                }
                _ = watchdog_tick.tick() => {
                    if self.held_flag.load(Ordering::Relaxed) {
                        self.last_rx_at = Instant::now();
                        continue;
                    }
                    if self.last_rx_at.elapsed() >= self.watchdog_timeout {
                        let _ = self.event_tx.send(MediaLoopEvent::MediaWatchdogTimeout);
                        break;
                    }
                }
            }
        }
    }
}

async fn prime_p2p_and_relay<T: MediaTransport>(
    transport: &T,
    p2p: &mut P2pController,
    p2p_cands: Vec<SocketAddr>,
    relay_addr: Option<SocketAddr>,
    uid: u32,
    server_token: u32,
) {
    if let Some(ip) = probe_local_ipv4() {
        let _ = p2p.on_local_ip_probe(ip, now_ms());
    }
    if !p2p_cands.is_empty() {
        let probes = p2p.add_candidates(p2p_cands);
        dispatch_p2p_outbound(transport, relay_addr, probes).await;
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
}

#[allow(
    clippy::too_many_arguments,
    reason = "starts native audio capture and playback threads when in System mode"
)]
fn maybe_spawn_audio_threads(
    audio_mode: CallAudioMode,
    call_id: u32,
    muted: &Arc<AtomicBool>,
    held: &Arc<AtomicBool>,
    stop: &Arc<AtomicBool>,
    reopen_mic: &Arc<AtomicBool>,
    reopen_spk: &Arc<AtomicBool>,
    pending_devices: &Arc<StdMutex<(Option<String>, Option<String>)>>,
    levels: &CallAudioLevelState,
    tx_pcm_up: mpsc::Sender<[i16; FRAME_SAMPLES]>,
    neteq: &Arc<StdMutex<NetEq<Box<dyn OpusDecoderBackend>>>>,
    dump_dir: &std::path::Path,
    event_tx: &mpsc::UnboundedSender<MediaLoopEvent>,
) -> Vec<std::thread::JoinHandle<()>> {
    #[cfg(alolite_call_native)]
    if audio_mode == CallAudioMode::System {
        let _ = event_tx.send(MediaLoopEvent::AudioDeviceOpened);
        return spawn_audio_threads(AudioThreadsConfig {
            call_id,
            muted: Arc::clone(muted),
            held: Arc::clone(held),
            stop: Arc::clone(stop),
            reopen_mic: Arc::clone(reopen_mic),
            reopen_spk: Arc::clone(reopen_spk),
            pending_devices: Arc::clone(pending_devices),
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
            neteq: Arc::clone(neteq),
            dump_dir: dump_dir.to_path_buf(),
        });
    }
    let _ = (
        audio_mode,
        call_id,
        muted,
        held,
        stop,
        reopen_mic,
        reopen_spk,
        pending_devices,
        levels,
        tx_pcm_up,
        neteq,
        dump_dir,
        event_tx,
    );
    Vec::new()
}

fn filter_allowed_p2p_cands(p2p_cands: Vec<SocketAddr>) -> Vec<SocketAddr> {
    p2p_cands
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
        .collect()
}

async fn shutdown_media_threads(
    stop_audio_flag: &AtomicBool,
    video: &mut VideoMediaSession,
    spawned_threads: Vec<std::thread::JoinHandle<()>>,
) {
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

pub(super) async fn run_media_loop<T: MediaTransport>(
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

    let p2p_cands = filter_allowed_p2p_cands(p2p_cands);

    let handshake = handshake_relay(
        &transport,
        &relays,
        call_id,
        &sess_id,
        is_caller,
        uid,
        peer_uid,
        echo_timeout,
        &event_tx,
    )
    .await;

    if !relays.is_empty() && !handshake.zrtp_ready {
        alolite_common::logger::log_error(
            "call::zrtp",
            "relay Echo or ZRTP InitResponse failed/timed out; ending call",
        );
        let _ = event_tx.send(MediaLoopEvent::MediaWatchdogTimeout);
        return;
    }
    if handshake.zrtp_ready || (relays.is_empty() && !p2p_cands.is_empty()) {
        let _ = event_tx.send(MediaLoopEvent::MediaReady { call_id });
    }

    let muted_flag = Arc::new(AtomicBool::new(false));
    let held_flag = Arc::new(AtomicBool::new(false));
    let reopen_mic_flag = Arc::new(AtomicBool::new(false));
    let reopen_spk_flag = Arc::new(AtomicBool::new(false));
    let pending_devices = Arc::new(StdMutex::new((init_mic, init_spk)));
    let (tx_pcm_up, mut rx_pcm_up) = mpsc::channel::<[i16; FRAME_SAMPLES]>(16);
    let neteq = Arc::new(StdMutex::new(create_neteq()));

    let mut spawned_threads = maybe_spawn_audio_threads(
        audio_mode,
        call_id,
        &muted_flag,
        &held_flag,
        &stop_audio_flag,
        &reopen_mic_flag,
        &reopen_spk_flag,
        &pending_devices,
        &levels,
        tx_pcm_up,
        &neteq,
        &dump_dir,
        &event_tx,
    );

    let srtp_tx = srtp_key
        .as_ref()
        .and_then(|k| SrtpContext::from_combined(k.as_bytes()).ok());
    let srtp_rx = srtp_key
        .as_ref()
        .and_then(|k| SrtpContext::from_combined(k.as_bytes()).ok());
    let video = VideoMediaSession::new(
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

    let mut p2p = P2pController::new(
        is_caller,
        call_id,
        uid,
        handshake.server_token,
        sess_id.clone(),
    );
    prime_p2p_and_relay(
        &transport,
        &mut p2p,
        p2p_cands,
        handshake.relay_addr,
        uid,
        handshake.server_token,
    )
    .await;

    let mut runner = MediaLoopRunner::new(
        call_id,
        sess_id,
        uid,
        handshake,
        audio_mode,
        watchdog_timeout,
        levels,
        srtp_drop_count,
        muted_flag,
        held_flag,
        reopen_mic_flag,
        reopen_spk_flag,
        pending_devices,
        neteq,
        srtp_tx,
        srtp_rx,
        video,
        p2p,
        transport,
        event_tx,
    );
    runner.run_event_loop(&mut cmd_rx, &mut rx_pcm_up).await;
    shutdown_media_threads(&stop_audio_flag, &mut runner.video, spawned_threads).await;
}

impl<T: MediaTransport> MediaLoopRunner<T> {
    #[allow(
        clippy::too_many_arguments,
        reason = "internal constructor assembling media loop runner state"
    )]
    fn new(
        call_id: u32,
        sess_id: String,
        uid: u32,
        handshake: HandshakeResult,
        audio_mode: CallAudioMode,
        watchdog_timeout: Duration,
        levels: CallAudioLevelState,
        srtp_drop_count: Arc<AtomicU64>,
        muted_flag: Arc<AtomicBool>,
        held_flag: Arc<AtomicBool>,
        reopen_mic_flag: Arc<AtomicBool>,
        reopen_spk_flag: Arc<AtomicBool>,
        pending_devices: Arc<StdMutex<(Option<String>, Option<String>)>>,
        neteq: Arc<StdMutex<NetEq<Box<dyn OpusDecoderBackend>>>>,
        srtp_tx: Option<SrtpContext>,
        srtp_rx: Option<SrtpContext>,
        video: VideoMediaSession,
        p2p: P2pController,
        transport: T,
        event_tx: mpsc::UnboundedSender<MediaLoopEvent>,
    ) -> Self {
        Self {
            call_id,
            sess_id,
            uid,
            relay_addr: handshake.relay_addr,
            server_token: handshake.server_token,
            audio_mode,
            watchdog_timeout,
            levels,
            srtp_drop_count,
            muted_flag,
            held_flag,
            reopen_mic_flag,
            reopen_spk_flag,
            pending_devices,
            neteq,
            srtp_tx,
            srtp_rx,
            video,
            encoder: create_opus_encoder(),
            opus_out_buf: [0u8; 512],
            p2p,
            transport,
            event_tx,
            rtp_seq: 1,
            tx_octets: 0,
            last_rx_at: Instant::now(),
            tx_rtp: 0,
            tx_enc_err: 0,
            tx_srtp_err: 0,
            rx_udp: 0,
            rx_relay_audio: 0,
            rx_relay_other: 0,
            rx_p2p_audio: 0,
            rx_decode_ok: 0,
        }
    }
}
