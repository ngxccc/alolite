//! Group-call SFU RTP receive helper (`srtpNoSeq` + per-SSRC PCM mixer, Refs #366).

use alolite_call_media::audio_mixer::PeerAudioMixer;
use alolite_protocol::call::srtp::SrtpContext;

/// Minimum length of a standard RTP header (without CSRC list or extensions).
const RTP_HEADER_LEN: usize = 12;

/// Unprotects an incoming SFU `srtpNoSeq` packet and returns `(ssrc, payload)`.
///
/// Returns `None` if the packet is shorter than an RTP header or fails decryption.
pub fn unprotect_sfu_rtp_packet(srtp: &SrtpContext, packet: &[u8]) -> Option<(u32, Vec<u8>)> {
    if packet.len() < RTP_HEADER_LEN {
        return None;
    }
    let ssrc = u32::from_be_bytes([packet[8], packet[9], packet[10], packet[11]]);
    let payload = srtp.unprotect_rtp_no_seq(packet).ok()?;
    Some((ssrc, payload))
}

/// Pushes a decoded PCM frame for `ssrc` into the shared group-call mixer.
pub fn push_sfu_pcm_frame(mixer: &mut PeerAudioMixer, ssrc: u32, pcm: Vec<i16>) {
    mixer.push_peer_frame(ssrc, pcm);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unprotect_sfu_rejects_short_packet() {
        let srtp = SrtpContext::new([0u8; 16], [0u8; 14]);
        assert!(unprotect_sfu_rtp_packet(&srtp, &[0u8; 4]).is_none());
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
}
