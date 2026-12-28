//! Group-call SFU RTP receive helper (`srtpNoSeq` + per-SSRC PCM mixer, Refs #366).

use std::io::ErrorKind;
use std::net::SocketAddr;

use alolite_call_media::audio_mixer::PeerAudioMixer;
use alolite_protocol::call::srtp::{extract_rtp_payload, SrtpContext};
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, watch};

/// Minimum length of a standard RTP header (without CSRC list or extensions).
const RTP_HEADER_LEN: usize = 12;
/// Maximum UDP datagram size for incoming SFU RTP packets.
const MAX_UDP_PACKET_LEN: usize = 2048;

/// Returns `true` when `packet` looks like an RTPv2 packet and not STUN or muxed RTCP.
fn is_rtp_packet(packet: &[u8]) -> bool {
    if packet.len() < RTP_HEADER_LEN {
        return false;
    }
    let version = packet[0] >> 6;
    if version != 2 {
        return false;
    }
    // RFC 5761: RTCP packets have PT in 200..=204 (or 72..=76 with M-bit masked).
    let pt = packet[1] & 0x7f;
    !(72..=76).contains(&pt)
}

/// Unprotects an incoming SFU `srtpNoSeq` RTP packet and returns `(ssrc, payload)`.
///
/// Returns `None` if the packet is not RTPv2 (e.g., STUN/RTCP), is truncated, or fails decryption.
pub fn unprotect_sfu_rtp_packet(srtp: &SrtpContext, packet: &[u8]) -> Option<(u32, Vec<u8>)> {
    if !is_rtp_packet(packet) {
        return None;
    }
    let ssrc = u32::from_be_bytes([packet[8], packet[9], packet[10], packet[11]]);
    let rtp = srtp.unprotect_rtp_no_seq(packet).ok()?;
    let (_seq, payload) = extract_rtp_payload(&rtp).ok()?;
    Some((ssrc, payload.to_vec()))
}

/// Pushes a decoded PCM frame for `ssrc` into the shared group-call mixer.
pub fn push_sfu_pcm_frame(mixer: &mut PeerAudioMixer, ssrc: u32, pcm: Vec<i16>) {
    mixer.push_peer_frame(ssrc, pcm);
}

/// Receives incoming UDP packets from `sfu_addr` and forwards unprotected
/// `(ssrc, payload)` frames onto `tx` until `shutdown` fires.
pub async fn run_sfu_recv_loop(
    socket: UdpSocket,
    sfu_addr: SocketAddr,
    srtp: SrtpContext,
    tx: mpsc::Sender<(u32, Vec<u8>)>,
    mut shutdown: watch::Receiver<bool>,
) -> std::io::Result<()> {
    let mut buf = [0u8; MAX_UDP_PACKET_LEN];
    loop {
        if *shutdown.borrow_and_update() {
            break;
        }
        tokio::select! {
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    break;
                }
            }
            res = socket.recv_from(&mut buf) => {
                let (len, from) = match res {
                    Ok(pair) => pair,
                    Err(err) if matches!(
                        err.kind(),
                        ErrorKind::ConnectionReset | ErrorKind::Interrupted | ErrorKind::WouldBlock
                    ) => {
                        continue;
                    }
                    Err(err) => return Err(err),
                };
                if from != sfu_addr {
                    continue;
                }
                if let Some(frame) = unprotect_sfu_rtp_packet(&srtp, &buf[..len]) {
                    if tx.send(frame).await.is_err() {
                        break;
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unprotect_sfu_rejects_short_stun_and_rtcp_packets() {
        let srtp = SrtpContext::new([0u8; 16], [0u8; 14]);
        assert!(unprotect_sfu_rtp_packet(&srtp, &[0u8; 4]).is_none());

        // STUN binding request starts with 0x00 0x01 (version 0 != 2).
        let mut stun = [0u8; 20];
        stun[1] = 0x01;
        assert!(unprotect_sfu_rtp_packet(&srtp, &stun).is_none());

        // RTCP Sender Report (version 2, PT=200).
        let mut rtcp = [0u8; 24];
        rtcp[0] = 0x80;
        rtcp[1] = 200;
        assert!(unprotect_sfu_rtp_packet(&srtp, &rtcp).is_none());
    }

    #[test]
    fn unprotect_sfu_returns_decrypted_payload_without_rtp_header() {
        let srtp = SrtpContext::new([0x42u8; 16], [0x24u8; 14]);
        let mut plain_rtp = vec![0x80, 111, 0x00, 0x07, 0, 0, 0, 1, 0x11, 0x22, 0x33, 0x44];
        let expected_payload = b"opus-frame-bytes";
        plain_rtp.extend_from_slice(expected_payload);

        // AES-CTR is symmetric, so unprotect_rtp_no_seq also encrypts.
        let encrypted = srtp.unprotect_rtp_no_seq(&plain_rtp).unwrap();
        let (ssrc, payload) = unprotect_sfu_rtp_packet(&srtp, &encrypted).unwrap();
        assert_eq!(ssrc, 0x1122_3344);
        assert_eq!(payload, expected_payload);
    }

    #[test]
    fn push_sfu_pcm_frame_mixes_into_output() {
        let mut mixer = PeerAudioMixer::new();
        push_sfu_pcm_frame(&mut mixer, 101, vec![100, 200]);
        push_sfu_pcm_frame(&mut mixer, 202, vec![50, -50]);
        let mut out = [0_i16; 2];
        mixer.drain_mixed(&mut out);
        assert_eq!(out, [150, 150]);
    }

    #[tokio::test]
    async fn run_sfu_recv_loop_exits_on_shutdown_and_pre_signaled_shutdown() {
        let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let addr = socket.local_addr().unwrap();
        let (tx, _rx) = mpsc::channel(4);
        let (_shutdown_tx, shutdown_rx) = watch::channel(true);
        run_sfu_recv_loop(
            socket,
            addr,
            SrtpContext::new([0u8; 16], [0u8; 14]),
            tx,
            shutdown_rx,
        )
        .await
        .unwrap();
    }
}
