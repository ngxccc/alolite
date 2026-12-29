#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::let_underscore_must_use,
    clippy::print_stdout,
    reason = "End-to-end integration test suite"
)]

use std::collections::HashSet;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use alolite_call_media::engine::{
    CallAudioLevelState, CallMediaConfig, CallMediaEngine, MediaLoopCmd, MediaLoopEvent,
    UdpMediaTransport,
};
use alolite_call_media::video::{
    encode_video_wire_frame, nal_units, packetize_h264_frame, sps_size, AssembledVideoFrame,
    RtpPacer, VideoAssembler, VideoFrameHub, VideoRtpPacket, VideoWireFormat, VideoWireHeader,
    VideoWireStream, KEYFRAME_INTERVAL_FRAMES, MAX_PACER_FRAGMENTS, VIDEO_KEY_PT,
};
use alolite_core::core::CallAudioMode;
use alolite_protocol::call::zrtp::{
    ControlBody, MSG_AUDIO_RTP_DOWN, MSG_AUDIO_RTP_UP, MSG_VIDEO_DOWN, MSG_VIDEO_RTP_UP,
};
use alolite_protocol::call::{RelayServerAddr, SrtpKeyMaterial, ZRTPPacket, ZrtpCmd};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;

/// Spawns an in-process UDP relay on `127.0.0.1:0` that answers ZRTP Echo/InitCall
/// and forwards audio/video RTP payloads between Caller and Callee over real sockets.
async fn spawn_udp_loopback_relay(
    stop: Arc<AtomicBool>,
) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let addr = sock.local_addr().unwrap();

    let handle = tokio::spawn(async move {
        let mut peers: HashSet<SocketAddr> = HashSet::new();
        let mut buf = vec![0u8; 65_536];
        while !stop.load(Ordering::Relaxed) {
            let recv =
                tokio::time::timeout(Duration::from_millis(25), sock.recv_from(&mut buf)).await;
            let Ok(Ok((n, src))) = recv else {
                continue;
            };
            let Ok(pkt) = ZRTPPacket::decode(&buf[..n]) else {
                continue;
            };
            match pkt {
                ZRTPPacket::Control {
                    is_reply: false,
                    seq,
                    uid,
                    token,
                    cmd,
                    ..
                } => {
                    peers.insert(src);
                    if cmd == ZrtpCmd::Echo as u16 {
                        let reply = ZRTPPacket::Control {
                            is_reply: true,
                            magic: 1,
                            field02: 0,
                            seq,
                            uid,
                            token,
                            cmd,
                            sub_cmd: 0,
                            body: ControlBody::Raw(vec![0, 0, 0, 0]),
                        };
                        let _ = sock.send_to(&reply.encode(), src).await;
                    } else if cmd == ZrtpCmd::InitCallCaller as u16
                        || cmd == ZrtpCmd::InitCallCallee as u16
                    {
                        let mut body = vec![0u8; 12];
                        body[8..12].copy_from_slice(&token.to_le_bytes());
                        let reply = ZRTPPacket::Control {
                            is_reply: true,
                            magic: 1,
                            field02: 0,
                            seq,
                            uid,
                            token,
                            cmd,
                            sub_cmd: 0,
                            body: ControlBody::Raw(body),
                        };
                        let _ = sock.send_to(&reply.encode(), src).await;
                    }
                }
                ZRTPPacket::RelayMediaUp {
                    msg_type, payload, ..
                } => {
                    peers.insert(src);
                    let down_type = match msg_type {
                        MSG_VIDEO_RTP_UP => MSG_VIDEO_DOWN,
                        MSG_AUDIO_RTP_UP => MSG_AUDIO_RTP_DOWN,
                        _ => continue,
                    };
                    for &peer_addr in &peers {
                        if peer_addr == src {
                            continue;
                        }
                        let fwd = ZRTPPacket::RelayMediaDown {
                            msg_type: down_type,
                            payload: payload.clone(),
                        };
                        let _ = sock.send_to(&fwd.encode(), peer_addr).await;
                    }
                }
                _ => {}
            }
        }
    });

    (addr, handle)
}

fn wrap_h264_rtp_packets(
    annex_b: &[u8],
    ts: u32,
    seq: &mut u16,
    max_chunk: usize,
) -> Vec<VideoRtpPacket> {
    let chunks = packetize_h264_frame(annex_b, max_chunk);
    let total = chunks.len();
    chunks
        .into_iter()
        .enumerate()
        .map(|(idx, payload)| {
            let cur_seq = *seq;
            *seq = seq.wrapping_add(1);
            VideoRtpPacket {
                ts,
                pt: VIDEO_KEY_PT,
                marker: idx + 1 == total,
                payload,
                seq: cur_seq,
                roc: 0,
            }
        })
        .collect()
}

#[tokio::test]
async fn e2e_two_engines_udp_loopback_video_passthrough_and_yuv_fallback() {
    let relay_stop = Arc::new(AtomicBool::new(false));
    let (relay_addr, relay_task) = spawn_udp_loopback_relay(Arc::clone(&relay_stop)).await;

    let caller_sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let callee_sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();

    let srtp_key = SrtpKeyMaterial::from_bytes(vec![0x42u8; 30]);

    let caller_hub = Arc::new(VideoFrameHub::new());
    let callee_hub = Arc::new(VideoFrameHub::new());
    let mut caller_sub = caller_hub.subscribe(true);
    let mut callee_sub = callee_hub.subscribe(true);

    let caller_stop = Arc::new(AtomicBool::new(false));
    let callee_stop = Arc::new(AtomicBool::new(false));
    let (caller_cmd_tx, caller_cmd_rx) = mpsc::unbounded_channel::<MediaLoopCmd>();
    let (callee_cmd_tx, callee_cmd_rx) = mpsc::unbounded_channel::<MediaLoopCmd>();
    let (caller_ev_tx, _caller_ev_rx) = mpsc::unbounded_channel::<MediaLoopEvent>();
    let (callee_ev_tx, _callee_ev_rx) = mpsc::unbounded_channel::<MediaLoopEvent>();

    let relay_info = RelayServerAddr {
        ip: relay_addr.ip().to_string(),
        port: relay_addr.port(),
        server_type: 1,
        rtcp_addr: None,
        rtp_ipv6: None,
        rtcp_ipv6: None,
    };

    let caller_cfg = CallMediaConfig {
        call_id: 9001,
        sess_id: "e2e-video-loopback".into(),
        is_caller: true,
        uid: 1001,
        relays: vec![relay_info.clone()],
        p2p_cands: Vec::new(),
        peer_uid: 2002,
        srtp_key: Some(srtp_key.clone()),
        init_mic: None,
        init_spk: None,
        init_camera: None,
        init_camera_enabled: true,
        echo_timeout: Duration::from_secs(2),
        watchdog_timeout: Duration::from_secs(10),
        audio_mode: CallAudioMode::Null,
        levels: CallAudioLevelState::default(),
        srtp_drop_count: Arc::new(AtomicU64::new(0)),
        dump_dir: std::env::temp_dir(),
        video_hub: Arc::clone(&caller_hub),
    };

    let callee_cfg = CallMediaConfig {
        call_id: 9001,
        sess_id: "e2e-video-loopback".into(),
        is_caller: false,
        uid: 2002,
        relays: vec![relay_info],
        p2p_cands: Vec::new(),
        peer_uid: 1001,
        srtp_key: Some(srtp_key),
        init_mic: None,
        init_spk: None,
        init_camera: None,
        init_camera_enabled: false,
        echo_timeout: Duration::from_secs(2),
        watchdog_timeout: Duration::from_secs(10),
        audio_mode: CallAudioMode::Null,
        levels: CallAudioLevelState::default(),
        srtp_drop_count: Arc::new(AtomicU64::new(0)),
        dump_dir: std::env::temp_dir(),
        video_hub: Arc::clone(&callee_hub),
    };

    let caller_task = tokio::spawn(CallMediaEngine::run(
        caller_cfg,
        UdpMediaTransport(caller_sock),
        caller_cmd_rx,
        caller_ev_tx,
        Arc::clone(&caller_stop),
    ));
    let callee_task = tokio::spawn(CallMediaEngine::run(
        callee_cfg,
        UdpMediaTransport(callee_sock),
        callee_cmd_rx,
        callee_ev_tx,
        Arc::clone(&callee_stop),
    ));

    // 1. Caller must emit local YUV preview frames into its binary VideoFrameHub.
    let local_wire = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(frame) = caller_sub.local_yuv.borrow_and_update().clone() {
                return frame;
            }
            caller_sub.local_yuv.changed().await.unwrap();
        }
    })
    .await
    .expect("caller must publish local YUV preview frame within 5s");
    let (local_hdr, local_payload) =
        VideoWireHeader::decode(&local_wire).expect("valid local binary wire frame");
    assert_eq!(local_hdr.stream, VideoWireStream::Local);
    assert!(matches!(
        local_hdr.format,
        VideoWireFormat::I420 | VideoWireFormat::Nv12
    ));
    assert!(local_hdr.width > 0 && local_hdr.height > 0);
    assert!(!local_payload.is_empty());

    // 2. Callee must receive end-to-end SRTP-encrypted remote H.264 Annex-B frames over UDP.
    let h264_wire = tokio::time::timeout(Duration::from_secs(5), callee_sub.remote_h264.recv())
        .await
        .expect("callee must receive remote H.264 passthrough frame within 5s")
        .expect("h264 channel open");
    let (h264_hdr, h264_payload) =
        VideoWireHeader::decode(&h264_wire).expect("valid remote H.264 wire frame");
    assert_eq!(h264_hdr.stream, VideoWireStream::Remote);
    assert_eq!(h264_hdr.format, VideoWireFormat::H264AnnexB);
    assert!(h264_hdr.is_keyframe, "first passthrough frame must be IDR");
    assert!(!h264_payload.is_empty());

    // 3. Runtime WebCodecs fallback: disable passthrough and verify decoded YUV arrives.
    callee_hub.set_h264_passthrough(false);
    let remote_yuv_wire = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(frame) = callee_sub.remote_yuv.borrow_and_update().clone() {
                return frame;
            }
            callee_sub.remote_yuv.changed().await.unwrap();
        }
    })
    .await
    .expect("callee must fall back to decoded remote YUV within 5s");
    let (yuv_hdr, yuv_payload) =
        VideoWireHeader::decode(&remote_yuv_wire).expect("valid remote YUV wire frame");
    assert_eq!(yuv_hdr.stream, VideoWireStream::Remote);
    assert!(matches!(
        yuv_hdr.format,
        VideoWireFormat::I420 | VideoWireFormat::Nv12
    ));
    assert!(!yuv_payload.is_empty());

    // Clean teardown of both engines and UDP relay.
    let _ = caller_cmd_tx.send(MediaLoopCmd::Stop {
        send_end_call_pkt: true,
    });
    let _ = callee_cmd_tx.send(MediaLoopCmd::Stop {
        send_end_call_pkt: true,
    });
    caller_stop.store(true, Ordering::Relaxed);
    callee_stop.store(true, Ordering::Relaxed);
    relay_stop.store(true, Ordering::Relaxed);
    drop(caller_cmd_tx);
    drop(callee_cmd_tx);
    tokio::time::timeout(Duration::from_secs(5), caller_task)
        .await
        .expect("caller teardown")
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), callee_task)
        .await
        .expect("callee teardown")
        .unwrap();
    let _ = tokio::time::timeout(Duration::from_secs(2), relay_task).await;
}

#[test]
fn e2e_video_pacer_packet_loss_and_hub_idr_resync() {
    // Baseline 640x480 SPS + 100 KiB IDR burst followed by delta frames.
    let mut idr = vec![
        0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0xc0, 0x1e, 0xf4, 0x05, 0x01, 0xec, 0x80, 0x00, 0x00,
        0x00, 0x01, 0x68, 0xce, 0x3c, 0x80, 0x00, 0x00, 0x00, 0x01, 0x65, 0x88,
    ];
    idr.resize(100_000, 0xab);

    let start = Instant::now();
    let mut pacer = RtpPacer::new(2_000_000, start);
    let mut seq = 1u16;
    let packets = wrap_h264_rtp_packets(&idr, 90_000, &mut seq, 1_200);
    assert!(packets.len() > 70 && packets.len() < MAX_PACER_FRAGMENTS);

    pacer.enqueue_frame(
        packets.into_iter().map(|pkt| {
            let len = pkt.payload.len();
            (pkt, len)
        }),
        start,
    );

    // Drain paced packets over simulated clock steps and reassemble cleanly.
    let mut now = start;
    let mut assembler = VideoAssembler::new(false);
    let mut assembled_frames: Vec<AssembledVideoFrame> = Vec::new();
    let mut steps = 0usize;
    while pacer.queued_len() > 0 && steps < 200 {
        for pkt in pacer.poll_ready(now) {
            assembled_frames.extend(assembler.push(&pkt, (steps as u64) * 5));
        }
        now += Duration::from_millis(5);
        steps += 1;
    }
    assert_eq!(
        pacer.queued_len(),
        0,
        "all IDR fragments must drain via pacer"
    );
    assert!(
        steps >= 40,
        "100 KB IDR at 2 Mbps must pace across >=200 ms, took {}ms",
        steps * 5
    );
    assert_eq!(assembled_frames.len(), 1);
    let assembled = &assembled_frames[0];
    assert!(assembled.key);
    let dims = nal_units(&assembled.data).into_iter().find_map(sps_size);
    assert_eq!(dims, Some((640, 480)));

    // Verify hub overflow drops orphan delta frames until the next IDR + requests PLI.
    let hub = VideoFrameHub::new();
    let mut sub = hub.subscribe(true);
    let ts_ms = (u64::from(assembled.ts) / 90) as u32;
    assert_eq!(ts_ms, 1000);
    assert!(hub.publish_remote_h264(&assembled.data, true, 640, 480, ts_ms));

    // Overflow the bounded queue (cap = 24) without draining.
    let delta = [0x00, 0x00, 0x00, 0x01, 0x41, 0x9a, 0x01, 0x02];
    let mut overflowed = false;
    for i in 0..40u32 {
        if !hub.publish_remote_h264(&delta, false, 640, 480, 1040 + i * 40) {
            overflowed = true;
            break;
        }
    }
    assert!(overflowed, "bounded H.264 queue must overflow cleanly");
    assert!(hub.take_pli_request(), "overflow must request PLI");

    // Drain queued frames; subsequent deltas must still be gated until a fresh IDR arrives.
    while sub.remote_h264.try_recv().is_ok() {}
    assert!(!hub.publish_remote_h264(&delta, false, 640, 480, 3000));
    assert!(sub.remote_h264.try_recv().is_err());

    // Fresh IDR unlocks the stream and verifies wire header round-trip.
    assert!(hub.publish_remote_h264(&assembled.data, true, 640, 480, 3040));
    let wire = sub.remote_h264.try_recv().expect("resynced IDR frame");
    let (hdr, _) = VideoWireHeader::decode(&wire).expect("valid wire header");
    assert_eq!(hdr.width, 640);
    assert_eq!(hdr.height, 480);
    assert_eq!(hdr.timestamp_ms, 3040);
    assert!(hdr.is_keyframe);
    assert_eq!(KEYFRAME_INTERVAL_FRAMES, 120);

    // Ensure encode_video_wire_frame rejects oversized H.264 dimension metadata symmetrically.
    let bad_hdr = VideoWireHeader { width: 4096, ..hdr };
    assert!(encode_video_wire_frame(bad_hdr, &delta).is_none());
}

/// Local hardware GPU / native codec E2E test (Windows MF HW/SW or Linux OpenH264).
///
/// Run locally on a workstation with:
/// `cargo test --locked -p alolite-core --test video_pipeline_e2e e2e_local_hardware_codec_nv12_720p_roundtrip -- --include-ignored --nocapture`
#[test]
#[ignore = "Local hardware GPU / native codec E2E — run with --include-ignored --nocapture"]
fn e2e_local_hardware_codec_nv12_720p_roundtrip() {
    use alolite_call_media::video::{
        VideoDecoderBackend, VideoEncoderBackend, VideoFrame, VideoPixelFormat,
    };

    const W: u32 = 1280;
    const H: u32 = 720;
    const FRAMES: u32 = 60;

    #[cfg(target_os = "windows")]
    let (mut encoder, mut decoder): (
        Box<dyn VideoEncoderBackend>,
        Box<dyn VideoDecoderBackend>,
    ) = (
        Box::new(
            alolite_call_media::video::MfH264Encoder::new(W, H, 4_000_000, 30)
                .expect("MfH264Encoder::new(1280x720)"),
        ),
        Box::new(alolite_call_media::video::MfH264Decoder::new().expect("MfH264Decoder::new")),
    );

    #[cfg(all(
        not(target_os = "windows"),
        feature = "call",
        any(target_os = "linux", target_os = "windows")
    ))]
    let (mut encoder, mut decoder): (
        Box<dyn VideoEncoderBackend>,
        Box<dyn VideoDecoderBackend>,
    ) = (
        Box::new(
            alolite_call_media::video::OpenH264Encoder::new(W, H, 4_000_000, 30)
                .expect("OpenH264Encoder::new(1280x720)"),
        ),
        Box::new(alolite_call_media::video::OpenH264Decoder::new().expect("OpenH264Decoder::new")),
    );

    #[cfg(all(
        not(target_os = "windows"),
        not(all(feature = "call", any(target_os = "linux", target_os = "windows")))
    ))]
    let (mut encoder, mut decoder): (
        Box<dyn VideoEncoderBackend>,
        Box<dyn VideoDecoderBackend>,
    ) = (
        Box::new(alolite_call_media::video::NullVideoEncoder::default()),
        Box::new(alolite_call_media::video::NullVideoDecoder::default()),
    );

    println!(
        "[local-e2e] encoder={} decoder={} target={}x{}@{}frames",
        encoder.backend_name(),
        decoder.backend_name(),
        W,
        H,
        FRAMES
    );

    let y_len = (W * H) as usize;
    let uv_len = y_len / 2;
    let mut seq = 1u16;
    let mut assembler = VideoAssembler::new(false);
    let mut encoded_count = 0u32;
    let mut decoded_count = 0u32;
    let mut last_decoded: Option<VideoFrame> = None;
    let started = Instant::now();

    for idx in 0..FRAMES {
        if idx == 20 {
            encoder.set_bitrate(6_000_000);
        }
        if idx == 30 {
            encoder.force_keyframe();
        }

        // Split-screen NV12 test pattern: bright left half (Y=230), dark right half (Y=20),
        // plus a moving horizontal band so inter-frame prediction is exercised.
        let mut nv12 = vec![128u8; y_len + uv_len];
        let band_y = ((idx * 10) % (H - 32)) as usize;
        for row in 0..H as usize {
            let row_off = row * (W as usize);
            let is_band = row >= band_y && row < band_y + 32;
            for col in 0..W as usize {
                nv12[row_off + col] = if is_band {
                    140
                } else if col < (W as usize) / 2 {
                    230
                } else {
                    20
                };
            }
        }
        let frame = VideoFrame {
            width: W,
            height: H,
            format: VideoPixelFormat::Nv12,
            data: nv12,
            timestamp_ms: u64::from(idx) * 33,
        };

        if let Some(enc) = encoder.encode_frame(&frame).expect("encode_frame failed") {
            encoded_count += 1;
            let pkts = wrap_h264_rtp_packets(&enc.annex_b, idx * 3000, &mut seq, 1_200);
            for pkt in pkts {
                for assembled in assembler.push(&pkt, u64::from(idx) * 33) {
                    if let Some(dec) = decoder
                        .decode_annex_b_frame(&assembled.data)
                        .expect("decode_annex_b_frame failed")
                    {
                        decoded_count += 1;
                        last_decoded = Some(dec);
                    }
                }
            }
        }
    }

    let elapsed = started.elapsed();
    println!(
        "[local-e2e] encoded={encoded_count}/{FRAMES} decoded={decoded_count} elapsed={:.1}ms ({:.1} fps)",
        elapsed.as_secs_f64() * 1000.0,
        f64::from(FRAMES) / elapsed.as_secs_f64().max(0.001)
    );

    if cfg!(any(
        target_os = "windows",
        all(
            feature = "call",
            any(target_os = "linux", target_os = "windows")
        )
    )) {
        assert!(
            encoded_count >= 50,
            "expected >=50 encoded frames, got {encoded_count}"
        );
        assert!(
            decoded_count >= 45,
            "expected >=45 decoded frames, got {decoded_count}"
        );
        let dec = last_decoded.expect("at least one decoded frame");
        assert_eq!(dec.width, W);
        assert_eq!(dec.height, H);

        // Verify real pixel fidelity: bright left quadrant vs dark right quadrant.
        let mut left_sum = 0u64;
        let mut right_sum = 0u64;
        let mut samples = 0u64;
        for row in (100..600).step_by(20) {
            for col in (100..500).step_by(20) {
                left_sum += u64::from(dec.data[row * (W as usize) + col]);
                right_sum += u64::from(dec.data[row * (W as usize) + (col + 640)]);
                samples += 1;
            }
        }
        let left_avg = left_sum / samples;
        let right_avg = right_sum / samples;
        println!("[local-e2e] decoded luma check: left_avg={left_avg} right_avg={right_avg}");
        assert!(
            left_avg > 170,
            "bright left quadrant should stay bright (got {left_avg})"
        );
        assert!(
            right_avg < 70,
            "dark right quadrant should stay dark (got {right_avg})"
        );
    }
}

/// Tier 1 E2E regression test: verifies Linux VAAPI probe + encoder/decoder constructor
/// fail-safe behavior and software fallback contract without requiring physical GPU hardware.
#[test]
fn e2e_linux_vaapi_probe_and_software_fallback() {
    #[cfg(target_os = "linux")]
    {
        use alolite_call_media::video::vaapi_probe::{probe_linux_vaapi, VideoAccelBackend};
        use alolite_call_media::video::{
            is_vaapi_h264_available, VaapiH264Decoder, VaapiH264Encoder, VideoDecoderBackend,
            VideoEncoderBackend,
        };

        let probe = probe_linux_vaapi();
        if probe.backend == VideoAccelBackend::SoftwareFallback {
            assert!(!is_vaapi_h264_available());
            assert!(VaapiH264Encoder::new(640, 360, 800_000, 15).is_err());
            assert!(VaapiH264Decoder::new().is_err());
        } else if is_vaapi_h264_available() {
            if let Ok(enc) = VaapiH264Encoder::new(640, 360, 800_000, 15) {
                assert_eq!(enc.backend_name(), "vaapi-h264");
            }
            if let Ok(dec) = VaapiH264Decoder::new() {
                assert_eq!(dec.backend_name(), "vaapi-h264");
            }
        }
    }
}

/// Tier 1 E2E regression test: verifies adaptive software video preset transitions
/// (`720p/24 -> 480p/15 -> 360p/15`), aspect-preserving I420 downscaling, and frame pacing.
#[test]
fn e2e_adaptive_software_video_preset_downscale_and_recovery() {
    use alolite_call_media::video::{
        downscale_i420, fit_within_tier_even, AdaptivePresetController, I420Frame,
        DEFAULT_VIDEO_FPS, SOFTWARE_VIDEO_PRESETS,
    };

    let mut ctrl = AdaptivePresetController::new();
    assert_eq!(ctrl.current_tier(), SOFTWARE_VIDEO_PRESETS[0]);
    assert_eq!(ctrl.tier_index(), 0);

    let src = I420Frame::black(1280, 800, 100);
    for _ in 0..15 {
        let _ = ctrl.observe_encode_duration_ms(40);
    }
    let tier_480 = ctrl.current_tier();
    assert_eq!(tier_480, SOFTWARE_VIDEO_PRESETS[1]);
    let (w480, h480) = fit_within_tier_even(src.width, src.height, tier_480.width, tier_480.height);
    assert_eq!((w480, h480), (768, 480));
    let frame_480 = downscale_i420(&src, w480, h480).expect("downscale 16:10 -> 480p");
    assert_eq!((frame_480.width, frame_480.height), (768, 480));

    let kept_of_24 = (0..u64::from(DEFAULT_VIDEO_FPS))
        .filter(|&idx| !ctrl.should_skip_frame(idx, DEFAULT_VIDEO_FPS))
        .count();
    assert_eq!(kept_of_24, 15);

    for _ in 0..15 {
        let _ = ctrl.observe_encode_duration_ms(60);
    }
    let tier_360 = ctrl.current_tier();
    assert_eq!(tier_360, SOFTWARE_VIDEO_PRESETS[2]);
    let (w360, h360) = fit_within_tier_even(src.width, src.height, tier_360.width, tier_360.height);
    let frame_360 = downscale_i420(&src, w360, h360).expect("downscale 16:10 -> 360p");
    assert_eq!((frame_360.width, frame_360.height), (576, 360));

    for _ in 0..90 {
        let _ = ctrl.observe_encode_duration_ms(5);
    }
    assert_eq!(ctrl.current_tier(), SOFTWARE_VIDEO_PRESETS[1]);
}
