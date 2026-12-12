#![allow(
    clippy::let_underscore_must_use,
    reason = "Real-time audio/RTP loop ignores dropped channel/UDP sends"
)]

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use super::{CallAudioMode, MediaTransport};
use crate::clock::unix_now;
use crate::protocol::call::zrtp::{ControlBody, ZRTPPacket, ZrtpCmd};
use crate::protocol::call::{extract_rtp_payload, P2pOutbound, RelayServerAddr, SrtpContext};
use crate::services::call_media::{NetEq, OpusDecoderBackend, FRAME_SAMPLES};

pub(super) fn is_init_response_ok(payload: &[u8]) -> bool {
    if payload.len() >= 4 {
        i32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]) == 0
    } else if !payload.is_empty() {
        payload.iter().all(|&b| b == 0)
    } else {
        false
    }
}

pub(super) fn parse_init_response_public_addr(payload: &[u8]) -> Option<String> {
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

pub(super) fn is_allowed_remote_ip(ip: IpAddr, allow_loopback: bool) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            if v4.is_unspecified()
                || v4.octets()[0] == 0
                || v4.is_link_local()
                || v4.is_multicast()
                || v4.is_broadcast()
            {
                return false;
            }
            if v4.is_loopback() && !allow_loopback {
                return false;
            }
            true
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_allowed_remote_ip(IpAddr::V4(v4), allow_loopback);
            }
            let is_link_local = (v6.segments()[0] & 0xffc0) == 0xfe80;
            if v6.is_unspecified() || is_link_local || v6.is_multicast() {
                return false;
            }
            if v6.is_loopback() && !allow_loopback {
                return false;
            }
            true
        }
    }
}

pub(super) fn is_allowed_remote_addr(addr: SocketAddr) -> bool {
    // Allow loopback in unit tests (`cfg(test)`) and dev/integration-test builds
    // (`cfg(debug_assertions)`, since `crates/alolite-core/tests/*` compiles the
    // library without `cfg(test)` and binds local `127.0.0.1` mock relays/peers).
    // Production release builds reject loopback alongside unspecified, link-local,
    // multicast, and broadcast addresses.
    let allow_loopback = cfg!(any(test, debug_assertions));
    addr.port() != 0 && is_allowed_remote_ip(addr.ip(), allow_loopback)
}

pub(super) async fn select_relay_with_echo<T: MediaTransport>(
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
    let mut expected_relays = std::collections::HashSet::new();
    for r in relays {
        let parsed = r
            .ip
            .parse::<IpAddr>()
            .ok()
            .map(|ip| SocketAddr::new(ip, r.port))
            .or_else(|| format!("{}:{}", r.ip, r.port).parse::<SocketAddr>().ok());
        if let Some(addr) = parsed {
            if !is_allowed_remote_addr(addr) {
                crate::logger::log_error(
                    "call::udp",
                    &format!("M-16: rejected unsafe relay candidate address {addr}"),
                );
                continue;
            }
            expected_relays.insert(addr);
            let _ = transport.send_to(&encoded, addr).await;
        }
    }
    if expected_relays.is_empty() {
        return None;
    }

    let mut buf = [0u8; 512];
    let deadline = tokio::time::Instant::now() + timeout;
    while let Ok(Ok((_n, from))) =
        tokio::time::timeout_at(deadline, transport.recv_from(&mut buf)).await
    {
        if expected_relays.contains(&from) {
            return Some(from);
        }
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
pub fn parse_video_rtp(rtp: &[u8]) -> Option<crate::services::call_media::video::VideoRtpPacket> {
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
    Some(crate::services::call_media::video::VideoRtpPacket {
        ts: u32::from_be_bytes([rtp[4], rtp[5], rtp[6], rtp[7]]),
        pt: rtp[1] & 0x7f,
        marker: (rtp[1] & 0x80) != 0,
        payload: rtp[off..end].to_vec(),
        seq: u16::from_be_bytes([rtp[2], rtp[3]]),
        roc: 0,
    })
}

pub(super) struct PliCooldown {
    last_sent_ms: Option<u64>,
    cooldown_ms: u64,
}

impl PliCooldown {
    pub(super) fn new(cooldown_ms: u64) -> Self {
        Self {
            last_sent_ms: None,
            cooldown_ms,
        }
    }

    pub(super) fn try_trigger(&mut self, now_ms: u64) -> bool {
        if let Some(prev) = self.last_sent_ms {
            if now_ms.saturating_sub(prev) < self.cooldown_ms {
                return false;
            }
        }
        self.last_sent_ms = Some(now_ms);
        true
    }
}

pub(super) fn assemble_video_rtp_packet(
    payload: &[u8],
    srtp_rx: Option<&mut SrtpContext>,
    assembler: &mut crate::services::call_media::video::VideoAssembler,
    srtp_drop_count: &AtomicU64,
    now_ms: u64,
) -> Option<Vec<crate::services::call_media::video::AssembledVideoFrame>> {
    let Some(ctx) = srtp_rx else {
        srtp_drop_count.fetch_add(1, Ordering::Relaxed);
        return None;
    };
    let rtp_bytes = match ctx.unprotect_rtp(payload) {
        Ok(plain) => plain,
        Err(_) => {
            srtp_drop_count.fetch_add(1, Ordering::Relaxed);
            return None;
        }
    };
    let pkt = parse_video_rtp(&rtp_bytes)?;
    Some(assembler.push(&pkt, now_ms))
}

pub(super) fn route_assembled_video_frames(
    frames: Vec<crate::services::call_media::video::AssembledVideoFrame>,
    video_hub: &crate::services::call_media::video::VideoFrameHub,
    decode_tx: &std::sync::mpsc::SyncSender<Vec<u8>>,
) {
    for assembled in frames {
        if video_hub.is_h264_passthrough() {
            let (w, h) = crate::services::call_media::video::nal_units(&assembled.data)
                .into_iter()
                .find_map(crate::services::call_media::video::sps_size)
                .unwrap_or((0, 0));
            let timestamp_ms = (u64::from(assembled.ts) / 90) as u32;
            let _ =
                video_hub.publish_remote_h264(&assembled.data, assembled.key, w, h, timestamp_ms);
        } else {
            let _ = decode_tx.try_send(assembled.data);
        }
    }
}

pub(super) fn create_video_decoder(
) -> Box<dyn crate::services::call_media::video::VideoDecoderBackend> {
    #[cfg(target_os = "windows")]
    if let Ok(dec) = crate::services::call_media::video::MfH264Decoder::new() {
        return Box::new(dec);
    }
    #[cfg(alolite_call_native)]
    if crate::services::call_media::video::is_openh264_available() {
        if let Ok(dec) = crate::services::call_media::video::OpenH264Decoder::new() {
            return Box::new(dec);
        }
    }
    Box::new(crate::services::call_media::video::NullVideoDecoder::default())
}

pub(super) fn create_video_encoder_with_size(
    width: u32,
    height: u32,
    bitrate_bps: u32,
) -> Box<dyn crate::services::call_media::video::VideoEncoderBackend> {
    #[cfg(target_os = "windows")]
    if let Ok(enc) = crate::services::call_media::video::MfH264Encoder::new(
        width,
        height,
        bitrate_bps,
        crate::services::call_media::video::DEFAULT_VIDEO_FPS,
    ) {
        return Box::new(enc);
    }
    #[cfg(alolite_call_native)]
    if crate::services::call_media::video::is_openh264_available() {
        if let Ok(enc) = crate::services::call_media::video::OpenH264Encoder::new(
            width,
            height,
            bitrate_bps,
            crate::services::call_media::video::DEFAULT_VIDEO_FPS,
        ) {
            return Box::new(enc);
        }
    }
    let _ = (width, height, bitrate_bps);
    Box::new(crate::services::call_media::video::NullVideoEncoder::default())
}

pub(super) fn create_video_camera(
    audio_mode: CallAudioMode,
    selected_camera_id: Option<&str>,
) -> Box<dyn crate::services::call_media::video::CameraBackend> {
    #[cfg(all(alolite_call_native, target_os = "linux"))]
    if audio_mode == CallAudioMode::System {
        let mut candidates: Vec<String> = Vec::new();
        if let Some(id) = selected_camera_id {
            candidates.push(id.to_string());
        }
        for dev in crate::services::call_media::video::list_camera_devices() {
            if !candidates.iter().any(|c| c == &dev.id) {
                candidates.push(dev.id);
            }
        }
        for dev_id in candidates {
            if let Ok(cam) = crate::services::call_media::video::V4l2FfmpegCamera::open(
                &dev_id,
                crate::services::call_media::video::DEFAULT_VIDEO_WIDTH,
                crate::services::call_media::video::DEFAULT_VIDEO_HEIGHT,
                crate::services::call_media::video::DEFAULT_VIDEO_FPS,
            ) {
                return Box::new(cam);
            }
        }
    }
    #[cfg(target_os = "windows")]
    if audio_mode == CallAudioMode::System {
        let mut candidates: Vec<String> = Vec::new();
        if let Some(id) = selected_camera_id {
            candidates.push(id.to_string());
        }
        for dev in crate::services::call_media::video::list_camera_devices() {
            if !candidates.iter().any(|c| c == &dev.id) {
                candidates.push(dev.id);
            }
        }
        for dev_id in candidates {
            if let Ok(cam) = crate::services::call_media::video::MfCameraBackend::open(
                &dev_id,
                crate::services::call_media::video::DEFAULT_VIDEO_WIDTH,
                crate::services::call_media::video::DEFAULT_VIDEO_HEIGHT,
                crate::services::call_media::video::DEFAULT_VIDEO_FPS,
            ) {
                return Box::new(cam);
            }
        }
    }
    let _ = (audio_mode, selected_camera_id);
    Box::new(crate::services::call_media::video::NullCameraBackend::default())
}

pub(super) fn build_rtcp_pli(sender_ssrc: u32, media_ssrc: u32) -> Vec<u8> {
    let mut pkt = Vec::with_capacity(12);
    pkt.push(0x81); // V=2, FMT=1 (PLI)
    pkt.push(206); // PSFB
    pkt.extend_from_slice(&2u16.to_be_bytes());
    pkt.extend_from_slice(&sender_ssrc.to_be_bytes());
    pkt.extend_from_slice(&media_ssrc.to_be_bytes());
    pkt
}

pub(super) fn is_rtcp_keyframe_request(rtcp: &[u8]) -> bool {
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

pub(super) fn build_audio_rtcp_sr_sdes(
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

pub(super) fn decode_and_queue_audio(
    payload: &[u8],
    srtp_rx: Option<&mut SrtpContext>,
    neteq: &Arc<StdMutex<NetEq<Box<dyn OpusDecoderBackend>>>>,
    srtp_drop_count: &AtomicU64,
) -> bool {
    let Some(ctx) = srtp_rx else {
        srtp_drop_count.fetch_add(1, Ordering::Relaxed);
        return false;
    };
    let plain_rtp = match ctx.unprotect_rtp(payload) {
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

pub(super) async fn dispatch_p2p_outbound<T: MediaTransport>(
    transport: &T,
    relay_addr: Option<SocketAddr>,
    pkts: Vec<P2pOutbound>,
) {
    for item in pkts {
        match item {
            P2pOutbound::ToPeer(addr, pkt) => {
                if !is_allowed_remote_addr(addr) {
                    continue;
                }
                let _ = transport.send_to(&pkt.encode(), addr).await;
            }
            P2pOutbound::ToRelay(pkt) => {
                if let Some(relay) = relay_addr.filter(|a| is_allowed_remote_addr(*a)) {
                    let _ = transport.send_to(&pkt.encode(), relay).await;
                }
            }
        }
    }
}

pub(super) fn probe_local_ipv4() -> Option<Ipv4Addr> {
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:53").ok()?;
    match sock.local_addr().ok()? {
        SocketAddr::V4(v4) => Some(*v4.ip()),
        SocketAddr::V6(_) => None,
    }
}

#[cfg(test)]
mod candidate_filter_tests {
    use super::*;
    use std::net::Ipv6Addr;

    #[test]
    fn rejects_unsafe_remote_candidate_ips() {
        let always_rejected: &[IpAddr] = &[
            IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            IpAddr::V4(Ipv4Addr::new(0, 1, 2, 3)),
            IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254)),
            IpAddr::V4(Ipv4Addr::new(224, 0, 0, 1)),
            IpAddr::V4(Ipv4Addr::BROADCAST),
            IpAddr::V6(Ipv6Addr::UNSPECIFIED),
            IpAddr::V6(Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 1)),
            IpAddr::V6(Ipv6Addr::new(0xfebf, 0, 0, 0, 0, 0, 0, 1)),
            IpAddr::V6(Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 1)),
            IpAddr::V6(Ipv4Addr::UNSPECIFIED.to_ipv6_mapped()),
            IpAddr::V6(Ipv4Addr::new(169, 254, 169, 254).to_ipv6_mapped()),
            IpAddr::V6(Ipv4Addr::new(224, 0, 0, 1).to_ipv6_mapped()),
            IpAddr::V6(Ipv4Addr::BROADCAST.to_ipv6_mapped()),
        ];
        for &ip in always_rejected {
            assert!(!is_allowed_remote_ip(ip, false), "must reject {ip}");
            assert!(!is_allowed_remote_ip(ip, true), "must reject {ip}");
        }

        // Loopback is rejected in production mode, allowed only when explicitly enabled.
        let loopbacks: &[IpAddr] = &[
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V4(Ipv4Addr::new(127, 0, 1, 1)),
            IpAddr::V6(Ipv6Addr::LOCALHOST),
            IpAddr::V6(Ipv4Addr::LOCALHOST.to_ipv6_mapped()),
        ];
        for &ip in loopbacks {
            assert!(
                !is_allowed_remote_ip(ip, false),
                "must reject loopback {ip} in production"
            );
            assert!(
                is_allowed_remote_ip(ip, true),
                "must allow loopback {ip} when enabled for tests"
            );
        }

        // Routable public and LAN unicast candidates remain allowed.
        let allowed: &[IpAddr] = &[
            IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)),
            IpAddr::V4(Ipv4Addr::new(192, 168, 1, 10)),
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)),
            IpAddr::V6(Ipv6Addr::new(0x2001, 0x4860, 0x4860, 0, 0, 0, 0, 0x8888)),
        ];
        for &ip in allowed {
            assert!(is_allowed_remote_ip(ip, false), "must allow {ip}");
        }

        // Port 0 is always rejected.
        assert!(!is_allowed_remote_addr(SocketAddr::new(
            IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)),
            0,
        )));
    }
}
