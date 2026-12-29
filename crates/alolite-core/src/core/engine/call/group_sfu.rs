//! Group-call SFU RTP receive helper (`srtpNoSeq` + per-SSRC PCM mixer, Refs #366).

use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};

use alolite_call_media::audio_mixer::PeerAudioMixer;
use alolite_call_media::{create_default_opus_decoder, OpusDecoderBackend};
use alolite_protocol::call::srtp::{extract_rtp_payload, SrtpContext};
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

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

/// Protects an outbound SFU RTP packet in `srtpNoSeq` mode.
///
/// Returns `None` if `packet` is not a valid RTPv2 packet or encryption fails.
pub fn protect_sfu_rtp_packet(srtp: &SrtpContext, packet: &[u8]) -> Option<Vec<u8>> {
    if !is_rtp_packet(packet) {
        return None;
    }
    srtp.protect_rtp_no_seq(packet).ok()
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
    shutdown: watch::Receiver<bool>,
) -> std::io::Result<()> {
    run_sfu_recv_loop_shared(Arc::new(socket), sfu_addr, srtp, tx, shutdown).await
}

async fn run_sfu_recv_loop_shared(
    socket: Arc<UdpSocket>,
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

/// Maximum number of concurrent per-SSRC Opus decoders held in one group call.
const MAX_SSRC_DECODERS: usize = 32;
/// Maximum PCM samples decoded from a single Opus packet (120 ms @ 16 kHz).
const MAX_OPUS_FRAME_SAMPLES: usize = 1920;

/// Maintains isolated per-SSRC Opus decoder instances for multi-peer SFU audio.
pub struct SsrcOpusDecoderMap {
    decoders: HashMap<u32, Box<dyn OpusDecoderBackend>>,
    factory: Box<dyn FnMut() -> Box<dyn OpusDecoderBackend> + Send>,
    pcm_buf: Vec<i16>,
    warned_cap: bool,
}

impl Default for SsrcOpusDecoderMap {
    fn default() -> Self {
        Self::new(create_default_opus_decoder)
    }
}

impl SsrcOpusDecoderMap {
    pub fn new<F>(factory: F) -> Self
    where
        F: FnMut() -> Box<dyn OpusDecoderBackend> + Send + 'static,
    {
        Self {
            decoders: HashMap::new(),
            factory: Box::new(factory),
            pcm_buf: vec![0_i16; MAX_OPUS_FRAME_SAMPLES],
            warned_cap: false,
        }
    }

    pub fn decode_packet(&mut self, ssrc: u32, payload: &[u8]) -> Option<Vec<i16>> {
        if payload.is_empty() {
            return None;
        }
        if !self.decoders.contains_key(&ssrc) {
            if self.decoders.len() >= MAX_SSRC_DECODERS {
                if !self.warned_cap {
                    self.warned_cap = true;
                    alolite_common::logger::log_tag(
                        "call::group",
                        alolite_common::logger::LogLevel::Warn,
                        &format!(
                            "SSRC Opus decoder cap ({MAX_SSRC_DECODERS}) reached; dropping new stream {ssrc}"
                        ),
                    );
                }
                return None;
            }
            let dec = (self.factory)();
            self.decoders.insert(ssrc, dec);
        }
        let dec = self.decoders.get_mut(&ssrc)?;
        let n = dec.decode(payload, &mut self.pcm_buf, false).ok()?;
        (n > 0).then(|| self.pcm_buf[..n].to_vec())
    }

    #[must_use]
    pub fn decoder_count(&self) -> usize {
        self.decoders.len()
    }
}

/// Decodes little-endian `S16LE` PCM payloads into `Vec<i16>`.
pub fn decode_pcm16_le_payload(_ssrc: u32, payload: &[u8]) -> Option<Vec<i16>> {
    if payload.is_empty() || !payload.len().is_multiple_of(2) {
        return None;
    }
    let samples = payload
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| i16::from_le_bytes(pair))
        .collect();
    Some(samples)
}

/// Live SFU UDP media runtime for an active group call.
///
/// Owns the shared SFU UDP socket, `run_sfu_recv_loop` task, per-SSRC decode +
/// [`PeerAudioMixer`] task, and outbound `srtpNoSeq` RTP sender.
pub struct GroupSfuMediaRuntime {
    socket: Arc<UdpSocket>,
    sfu_addr: SocketAddr,
    srtp: SrtpContext,
    mixer: Arc<StdMutex<PeerAudioMixer>>,
    frames_received: Arc<AtomicU64>,
    frames_mixed: Arc<AtomicU64>,
    shutdown_tx: watch::Sender<bool>,
    recv_task: JoinHandle<()>,
    mix_task: JoinHandle<()>,
}

impl GroupSfuMediaRuntime {
    /// Starts the SFU receive + per-SSRC decode + [`PeerAudioMixer`] pipeline using
    /// a custom payload decoder.
    pub fn start_with_decoder<F>(
        socket: UdpSocket,
        sfu_addr: SocketAddr,
        srtp: SrtpContext,
        mut decoder: F,
    ) -> Self
    where
        F: FnMut(u32, &[u8]) -> Option<Vec<i16>> + Send + 'static,
    {
        let socket = Arc::new(socket);
        let mixer = Arc::new(StdMutex::new(PeerAudioMixer::new()));
        let frames_received = Arc::new(AtomicU64::new(0));
        let frames_mixed = Arc::new(AtomicU64::new(0));
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let (tx, mut rx) = mpsc::channel::<(u32, Vec<u8>)>(128);

        let recv_socket = Arc::clone(&socket);
        let recv_srtp = srtp.clone();
        let recv_task = tokio::spawn(async move {
            let _res =
                run_sfu_recv_loop_shared(recv_socket, sfu_addr, recv_srtp, tx, shutdown_rx).await;
        });

        let mix_target = Arc::clone(&mixer);
        let rx_counter = Arc::clone(&frames_received);
        let mix_counter = Arc::clone(&frames_mixed);
        let mix_task = tokio::spawn(async move {
            while let Some((ssrc, payload)) = rx.recv().await {
                rx_counter.fetch_add(1, Ordering::Relaxed);
                if let Some(pcm) = decoder(ssrc, &payload) {
                    let mut guard = mix_target
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    push_sfu_pcm_frame(&mut guard, ssrc, pcm);
                    mix_counter.fetch_add(1, Ordering::Relaxed);
                }
            }
        });

        Self {
            socket,
            sfu_addr,
            srtp,
            mixer,
            frames_received,
            frames_mixed,
            shutdown_tx,
            recv_task,
            mix_task,
        }
    }

    /// Starts the SFU media runtime with per-SSRC Opus decoding (native `libopus`
    /// when available, falling back to `NullOpusDecoder`).
    pub fn start_with_opus(socket: UdpSocket, sfu_addr: SocketAddr, srtp: SrtpContext) -> Self {
        let mut decoders = SsrcOpusDecoderMap::default();
        Self::start_with_decoder(socket, sfu_addr, srtp, move |ssrc, payload| {
            decoders.decode_packet(ssrc, payload)
        })
    }

    /// Starts the SFU media runtime with the default `S16LE` PCM payload decoder.
    pub fn start(socket: UdpSocket, sfu_addr: SocketAddr, srtp: SrtpContext) -> Self {
        Self::start_with_decoder(socket, sfu_addr, srtp, decode_pcm16_le_payload)
    }

    /// Encrypts `plain_rtp` in `srtpNoSeq` mode and sends it to the SFU socket.
    pub async fn send_rtp_packet(&self, plain_rtp: &[u8]) -> std::io::Result<usize> {
        let protected = protect_sfu_rtp_packet(&self.srtp, plain_rtp).ok_or_else(|| {
            std::io::Error::new(
                ErrorKind::InvalidInput,
                "invalid RTP packet for SFU srtpNoSeq send",
            )
        })?;
        self.socket.send_to(&protected, self.sfu_addr).await
    }

    /// Drains the next mixed multi-peer PCM frame into `out`.
    pub fn drain_mixed_pcm(&self, out: &mut [i16]) {
        let mut guard = self
            .mixer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.drain_mixed(out);
    }

    #[must_use]
    pub fn frames_received(&self) -> u64 {
        self.frames_received.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn frames_mixed(&self) -> u64 {
        self.frames_mixed.load(Ordering::Relaxed)
    }

    /// Signals shutdown and aborts background SFU tasks immediately, even when
    /// callers still hold cloned `Arc<GroupSfuMediaRuntime>` handles.
    pub fn shutdown(&self) {
        let _ignored = self.shutdown_tx.send(true);
        self.recv_task.abort();
        self.mix_task.abort();
    }
}

impl Drop for GroupSfuMediaRuntime {
    fn drop(&mut self) {
        self.shutdown();
    }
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
