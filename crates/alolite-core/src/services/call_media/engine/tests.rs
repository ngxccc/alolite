use super::rtp::{build_rtcp_pli, decode_video_rtp_packet, is_rtcp_keyframe_request};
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
            is_local,
            width,
            height,
            is_keyframe,
            ..
        } => {
            assert!(!is_local);
            assert_eq!(width, 320);
            assert_eq!(height, 240);
            assert!(is_keyframe);
        }
        other => panic!("unexpected event: {other:?}"),
    }
}
