use super::rtp::{
    assemble_video_rtp_packet, build_rtcp_pli, is_rtcp_keyframe_request,
    route_assembled_video_frames, PliCooldown,
};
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

    async fn recv_from<'a>(&'a self, buf: &'a mut [u8]) -> std::io::Result<(usize, SocketAddr)> {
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
        init_camera: None,
        init_camera_enabled: false,
        echo_timeout: Duration::from_millis(20),
        watchdog_timeout: Duration::from_millis(50),
        audio_mode: CallAudioMode::Null,
        levels: CallAudioLevelState::default(),
        srtp_drop_count: Arc::new(AtomicU64::new(0)),
        dump_dir: std::env::temp_dir(),
        video_hub: Arc::new(super::super::video::VideoFrameHub::new()),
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
        init_camera: None,
        init_camera_enabled: false,
        echo_timeout: Duration::from_millis(200),
        watchdog_timeout: Duration::from_secs(5),
        audio_mode: CallAudioMode::Null,
        levels: CallAudioLevelState::default(),
        srtp_drop_count: Arc::new(AtomicU64::new(0)),
        dump_dir: std::env::temp_dir(),
        video_hub: Arc::new(super::super::video::VideoFrameHub::new()),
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
fn assemble_video_rtp_packet_routes_to_h264_passthrough_and_decode_worker() {
    let key_bytes = [0x42u8; 30];
    let mut srtp_tx = SrtpContext::from_combined(&key_bytes).unwrap();
    let mut srtp_rx = SrtpContext::from_combined(&key_bytes).unwrap();
    let mut assembler = super::super::video::VideoAssembler::new(false);
    let drops = AtomicU64::new(0);
    let hub = super::super::video::VideoFrameHub::new();
    let mut sub = hub.subscribe(true);
    let (dec_tx, dec_rx) = std::sync::mpsc::sync_channel(4);

    let rtp = build_video_rtp(
        1,
        90_000,
        super::super::video::VIDEO_KEY_PT,
        true,
        1001,
        &[0x00, 0x00, 0x00, 0x01, 0x65, 0x88],
    );
    let protected = srtp_tx.protect_rtp(&rtp).unwrap();
    let frames =
        assemble_video_rtp_packet(&protected, Some(&mut srtp_rx), &mut assembler, &drops, 1000)
            .expect("assembled video frames");
    assert_eq!(drops.load(Ordering::Relaxed), 0);
    route_assembled_video_frames(frames, &hub, &dec_tx);

    let raw = sub
        .remote_h264
        .try_recv()
        .expect("expected H.264 passthrough frame");
    let (hdr, payload) = super::super::video::VideoWireHeader::decode(&raw).expect("wire header");
    assert_eq!(hdr.stream, super::super::video::VideoWireStream::Remote);
    assert_eq!(hdr.format, super::super::video::VideoWireFormat::H264AnnexB);
    assert!(hdr.is_keyframe);
    assert_eq!(payload, &[0x00, 0x00, 0x00, 0x01, 0x65, 0x88]);
    assert!(dec_rx.try_recv().is_err());

    // Flip to Rust decode fallback and confirm frame routes to decode worker.
    hub.set_h264_passthrough(false);
    let rtp2 = build_video_rtp(
        2,
        93_750,
        super::super::video::VIDEO_DELTA_PT,
        true,
        1001,
        &[0x00, 0x00, 0x00, 0x01, 0x41, 0x9a],
    );
    let protected2 = srtp_tx.protect_rtp(&rtp2).unwrap();
    let frames2 = assemble_video_rtp_packet(
        &protected2,
        Some(&mut srtp_rx),
        &mut assembler,
        &drops,
        1040,
    )
    .expect("assembled delta frame");
    route_assembled_video_frames(frames2, &hub, &dec_tx);
    assert_eq!(
        dec_rx.try_recv().expect("decode worker job"),
        vec![0x00, 0x00, 0x00, 0x01, 0x41, 0x9a]
    );
}

#[test]
fn pli_cooldown_suppresses_duplicate_requests_within_window() {
    let mut cooldown = PliCooldown::new(super::super::video::PLI_COOLDOWN_MS);
    assert!(cooldown.try_trigger(1_000));
    assert!(!cooldown.try_trigger(1_200));
    assert!(!cooldown.try_trigger(1_499));
    assert!(cooldown.try_trigger(1_500));
}

#[test]
fn route_assembled_video_frames_parses_annex_b_sps_and_converts_90khz_ts_to_ms() {
    let hub = crate::services::call_media::video::VideoFrameHub::new();
    let mut sub = hub.subscribe(true);
    let (dec_tx, _dec_rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(4);

    // Baseline 640x480 SPS wrapped in Annex-B 4-byte start code + IDR slice.
    let annex_b = vec![
        0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0xc0, 0x1e, 0xf4, 0x05, 0x01, 0xec, 0x80, 0x00, 0x00,
        0x00, 0x01, 0x65, 0x88, 0x84,
    ];
    let frame = crate::services::call_media::video::AssembledVideoFrame {
        data: annex_b,
        key: true,
        ts: 90_000,
    };
    route_assembled_video_frames(vec![frame], &hub, &dec_tx);

    let pkt = sub.remote_h264.try_recv().expect("routed wire frame");
    let (hdr, _) =
        crate::services::call_media::video::VideoWireHeader::decode(&pkt).expect("header");
    assert_eq!(hdr.width, 640);
    assert_eq!(hdr.height, 480);
    assert_eq!(hdr.timestamp_ms, 1000);
    assert!(hdr.is_keyframe);
    assert_eq!(
        crate::services::call_media::video::KEYFRAME_INTERVAL_FRAMES,
        120
    );
}
