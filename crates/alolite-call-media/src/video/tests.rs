use super::*;

#[test]
fn packetize_and_reassemble_single_and_fragmented_frames() {
    let small = vec![0u8, 0, 0, 1, 0x65, 1, 2, 3];
    let single_pkts = packetize_h264_frame(&small, MAX_VIDEO_CHUNK);
    assert_eq!(single_pkts.len(), 1);
    assert_eq!(single_pkts[0], small);

    let large: Vec<u8> = (0..2_500u32).map(|i| (i % 251) as u8).collect();
    let frags = packetize_h264_frame(&large, MAX_VIDEO_CHUNK);
    assert_eq!(frags.len(), 3);
    assert_eq!(&frags[0][..2], &[0x1c, 0x80]);
    assert_eq!(&frags[1][..2], &[0x1c, 0x00]);
    assert_eq!(&frags[2][..2], &[0x1c, 0x40]);

    let mut asm = VideoAssembler::new(false);
    let mut out = Vec::new();
    for (i, payload) in frags.into_iter().enumerate() {
        let pkt = VideoRtpPacket {
            ts: 90_000,
            pt: VIDEO_KEY_PT,
            marker: i == 2,
            payload,
            seq: (i + 1) as u16,
            roc: 0,
        };
        out.extend(asm.push(&pkt, 100));
    }
    assert_eq!(out.len(), 1);
    assert!(out[0].key);
    assert_eq!(out[0].data, large);
}

#[test]
fn video_assembler_reorders_out_of_order_and_ignores_fec_pt100() {
    let mut asm = VideoAssembler::new(false);

    // FEC PT 100 must be ignored.
    let fec = VideoRtpPacket {
        ts: 1000,
        pt: VIDEO_FEC_PT,
        marker: true,
        payload: vec![1, 2, 3],
        seq: 1,
        roc: 0,
    };
    assert!(asm.push(&fec, 10).is_empty());

    // Delta frame before any key frame is dropped.
    let delta0 = VideoRtpPacket {
        ts: 2000,
        pt: VIDEO_DELTA_PT,
        marker: true,
        payload: vec![0, 0, 0, 1, 0x41, 9],
        seq: 2,
        roc: 0,
    };
    assert!(asm.push(&delta0, 20).is_empty());
    assert_eq!(asm.stats.dropped, 1);

    // Key frame arrives, followed by out-of-order seq 5 then seq 4.
    let key1 = VideoRtpPacket {
        ts: 3000,
        pt: VIDEO_KEY_PT,
        marker: true,
        payload: vec![0, 0, 0, 1, 0x65, 7],
        seq: 3,
        roc: 0,
    };
    let out_key = asm.push(&key1, 30);
    assert_eq!(out_key.len(), 1);
    assert!(out_key[0].key);

    let p5 = VideoRtpPacket {
        ts: 5000,
        pt: VIDEO_DELTA_PT,
        marker: true,
        payload: vec![0, 0, 0, 1, 0x41, 5],
        seq: 5,
        roc: 0,
    };
    assert!(asm.push(&p5, 40).is_empty());

    let p4 = VideoRtpPacket {
        ts: 4000,
        pt: VIDEO_DELTA_PT,
        marker: true,
        payload: vec![0, 0, 0, 1, 0x41, 4],
        seq: 4,
        roc: 0,
    };
    let out_ordered = asm.push(&p4, 50);
    assert_eq!(out_ordered.len(), 2);
    assert_eq!(out_ordered[0].ts, 4000);
    assert_eq!(out_ordered[1].ts, 5000);
    assert!(!asm.gap_detected);
}

#[test]
fn video_assembler_group_strips_svc_nals_and_prepends_cached_sps_pps() {
    let mut asm = VideoAssembler::new(true);
    // Key frame with SPS (7), PPS (8), SVC prefix (14), IDR (5).
    let mut frame1 = Vec::new();
    frame1.extend_from_slice(&[0, 0, 0, 1, 0x67, 0x42, 0x00, 0x1e]); // SPS
    frame1.extend_from_slice(&[0, 0, 0, 1, 0x68, 0xce, 0x3c, 0x80]); // PPS
    frame1.extend_from_slice(&[0, 0, 0, 1, 14, 0x01, 0x02]); // SVC prefix -> stripped
    frame1.extend_from_slice(&[0, 0, 0, 1, 0x65, 0x88, 0x84]); // IDR

    let out1 = asm.push(
        &VideoRtpPacket {
            ts: 1000,
            pt: 96,
            marker: true,
            payload: frame1,
            seq: 1,
            roc: 0,
        },
        10,
    );
    assert_eq!(out1.len(), 1);
    let units1 = nal_units(&out1[0].data);
    assert_eq!(
        units1.iter().map(|u| u[0] & 0x1f).collect::<Vec<_>>(),
        vec![7, 8, 5]
    );

    // Second key frame has only IDR (5); cached SPS/PPS must be prepended.
    let frame2 = vec![0, 0, 0, 1, 0x65, 0x99];
    let out2 = asm.push(
        &VideoRtpPacket {
            ts: 2000,
            pt: 96,
            marker: true,
            payload: frame2,
            seq: 2,
            roc: 0,
        },
        20,
    );
    assert_eq!(out2.len(), 1);
    let units2 = nal_units(&out2[0].data);
    assert_eq!(
        units2.iter().map(|u| u[0] & 0x1f).collect::<Vec<_>>(),
        vec![7, 8, 5]
    );
}

#[test]
fn sps_size_and_avc_codec_string_parse_baseline_640x480() {
    // Baseline 640x480 SPS (40x30 macroblocks, no cropping).
    let annex_b = [
        0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0xc0, 0x1e, 0xf4, 0x05, 0x01, 0xec, 0x80,
    ];
    assert_eq!(avc_codec_string(&annex_b).as_deref(), Some("avc1.42c01e"));
    let units = nal_units(&annex_b);
    assert_eq!(units.len(), 1);
    assert_eq!(sps_size(units[0]), Some((640, 480)));
}

#[test]
fn video_null_backends_packetize_reassemble_and_decode_roundtrip() {
    let mut cam = NullCameraBackend {
        width: 320,
        height: 240,
        frame_index: 0,
    };
    let mut enc = NullVideoEncoder::default();
    let mut dec = NullVideoDecoder {
        width: 320,
        height: 240,
    };
    let mut asm = VideoAssembler::new(false);

    let frame = cam.read_i420_frame().expect("capture").expect("frame");
    let encoded = enc.encode_i420(&frame).expect("encode").expect("encoded");
    let chunks = packetize_h264_frame(&encoded.annex_b, MAX_VIDEO_CHUNK);
    assert_eq!(chunks.len(), 1);

    let pkt = VideoRtpPacket {
        ts: 90_000,
        pt: VIDEO_KEY_PT,
        marker: true,
        payload: chunks.into_iter().next().expect("chunk"),
        seq: 1,
        roc: 0,
    };
    let assembled = asm.push(&pkt, 100);
    assert_eq!(assembled.len(), 1);
    let decoded = dec
        .decode_annex_b(&assembled[0].data)
        .expect("decode")
        .expect("i420");
    assert_eq!(decoded.width, 320);
    assert_eq!(decoded.height, 240);
}

#[test]
fn adaptive_video_ladder_selects_tier_within_bandwidth_and_bounds() {
    let low = compute_target_bitrate(200_000, 15, 120_000, 1_500_000);
    assert_eq!(low, 170_000);
    assert_eq!(select_video_tier(low, 1280, 720, 30).width, 352);

    let mid = compute_target_bitrate(650_000, 15, 120_000, 1_500_000);
    assert_eq!(select_video_tier(mid, 1280, 720, 30).width, 640);

    let high = compute_target_bitrate(1_800_000, 15, 120_000, 1_500_000);
    assert_eq!(high, 1_500_000);
    assert_eq!(select_video_tier(high, 1280, 720, 30).width, 1280);
    // Capped by max_width = 640
    assert_eq!(select_video_tier(high, 640, 480, 30).width, 640);
}

#[test]
fn video_assembler_drops_frame_exceeding_max_parts_oom_guard() {
    let mut asm = VideoAssembler::new(false);
    for i in 0..=MAX_PARTS_PER_FRAME {
        let pkt = VideoRtpPacket {
            ts: 9000,
            pt: VIDEO_KEY_PT,
            marker: i == MAX_PARTS_PER_FRAME,
            payload: vec![0x80, 0x00, 0x00, 0x01, 0x65],
            seq: (i + 1) as u16,
            roc: 0,
        };
        assert!(asm.push(&pkt, 100).is_empty());
    }
    assert!(asm.stats.dropped >= 1);
}

#[test]
fn video_assembler_rejects_invalid_fragment_flags() {
    let mut asm = VideoAssembler::new(false);
    // Prime keyframe first
    let key = VideoRtpPacket {
        ts: 1000,
        pt: VIDEO_KEY_PT,
        marker: true,
        payload: vec![0, 0, 0, 1, 0x65, 0x11],
        seq: 1,
        roc: 0,
    };
    assert_eq!(asm.push(&key, 10).len(), 1);

    // Multi-part frame with invalid flag 0x00 in middle packet (neither 0x80 nor 0x40)
    // when first packet wasn't 0x80.
    let p1 = VideoRtpPacket {
        ts: 2000,
        pt: VIDEO_DELTA_PT,
        marker: false,
        payload: vec![0x80, 0x00, 0x00, 0x00, 0x01, 0x41, 0x22],
        seq: 2,
        roc: 0,
    };
    let p2 = VideoRtpPacket {
        ts: 2000,
        pt: VIDEO_DELTA_PT,
        marker: true,
        payload: vec![0x80, 0x40, 0x33],
        seq: 3,
        roc: 0,
    };
    assert!(asm.push(&p1, 20).is_empty());
    assert!(asm.push(&p2, 20).is_empty());
    assert!(asm.poll_flush(20).is_empty());
}

#[test]
fn video_assembler_infers_roc_on_seq_wraparound() {
    let mut asm = VideoAssembler::new(false);
    let p0 = VideoRtpPacket {
        ts: 1000,
        pt: VIDEO_KEY_PT,
        marker: true,
        payload: vec![0, 0, 0, 1, 0x65, 0x01],
        seq: 65534,
        roc: 0,
    };
    let p1 = VideoRtpPacket {
        ts: 2000,
        pt: VIDEO_DELTA_PT,
        marker: true,
        payload: vec![0, 0, 0, 1, 0x41, 0x02],
        seq: 65535,
        roc: 0,
    };
    let p2 = VideoRtpPacket {
        ts: 3000,
        pt: VIDEO_DELTA_PT,
        marker: true,
        payload: vec![0, 0, 0, 1, 0x41, 0x03],
        seq: 0,
        roc: 0,
    };
    let p3 = VideoRtpPacket {
        ts: 4000,
        pt: VIDEO_DELTA_PT,
        marker: true,
        payload: vec![0, 0, 0, 1, 0x41, 0x04],
        seq: 1,
        roc: 0,
    };
    assert_eq!(asm.push(&p0, 10).len(), 1);
    assert_eq!(asm.push(&p1, 20).len(), 1);
    let out2 = asm.push(&p2, 30);
    let out3 = asm.push(&p3, 40);
    assert_eq!(out2.len(), 1);
    assert_eq!(out2[0].ts, 3000);
    assert_eq!(out3.len(), 1);
    assert_eq!(out3[0].ts, 4000);
    assert!(!asm.gap_detected);
}

#[test]
fn avc_codec_string_and_sps_size_edge_cases() {
    let sps_7 = [0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0x00];
    assert_eq!(avc_codec_string(&sps_7), None);

    // Non-SPS NAL (type 5 IDR) must be rejected by sps_size.
    assert_eq!(sps_size(&[0x65, 0x42, 0xc0, 0x1e]), None);
}

#[test]
fn video_assembler_sps_pps_ordering_and_adapt_quality() {
    let mut asm = VideoAssembler::new(false);
    // First keyframe caches SPS1 + PPS1
    let mut kf1 = Vec::new();
    kf1.extend_from_slice(&[0, 0, 0, 1, 0x67, 0x42, 0x00, 0x1e]);
    kf1.extend_from_slice(&[0, 0, 0, 1, 0x68, 0xce, 0x3c, 0x80]);
    kf1.extend_from_slice(&[0, 0, 0, 1, 0x65, 0x88]);
    let out1 = asm.push(
        &VideoRtpPacket {
            ts: 1000,
            pt: VIDEO_KEY_PT,
            marker: true,
            payload: kf1,
            seq: 1,
            roc: 0,
        },
        10,
    );
    assert_eq!(out1.len(), 1);

    // Second keyframe has only IDR -> cached SPS then PPS prepended in order.
    let out2 = asm.push(
        &VideoRtpPacket {
            ts: 2000,
            pt: VIDEO_KEY_PT,
            marker: true,
            payload: vec![0, 0, 0, 1, 0x65, 0x99],
            seq: 2,
            roc: 0,
        },
        20,
    );
    let units2 = nal_units(&out2[0].data);
    assert_eq!(
        units2.iter().map(|u| u[0] & 0x1f).collect::<Vec<_>>(),
        vec![7, 8, 5]
    );

    let target = compute_target_bitrate(300_000, 15, 120_000, 1_500_000);
    let tier = select_video_tier(target, 1280, 720, 30);
    assert!(tier.target_bitrate_bps >= 120_000 && tier.target_bitrate_bps <= 1_500_000);
}

#[test]
fn bitrate_ladder_scales_through_1080p_and_4k60() {
    assert_eq!(bitrate_for_resolution_fps(640, 480, 30), 2_500_000);
    assert_eq!(bitrate_for_resolution_fps(1280, 720, 30), 4_000_000);
    assert_eq!(bitrate_for_resolution_fps(1920, 1080, 30), 7_000_000);
    assert_eq!(bitrate_for_resolution_fps(1920, 1080, 60), 10_500_000);
    assert_eq!(bitrate_for_resolution_fps(2560, 1440, 30), 10_000_000);
    assert_eq!(bitrate_for_resolution_fps(3840, 2160, 30), 14_000_000);
    assert_eq!(bitrate_for_resolution_fps(3840, 2160, 60), 20_000_000);

    let tier_1080p30 = select_video_tier(7_000_000, 1920, 1080, 30);
    assert_eq!(
        (tier_1080p30.width, tier_1080p30.height, tier_1080p30.fps),
        (1920, 1080, 30)
    );
    let tier_1080p60 = select_video_tier(12_000_000, 1920, 1080, 60);
    assert_eq!(
        (tier_1080p60.width, tier_1080p60.height, tier_1080p60.fps),
        (1920, 1080, 60)
    );
}

#[test]
fn video_frame_converts_between_i420_and_nv12() {
    let i420 = I420Frame::black(4, 4, 42);
    let vf = VideoFrame::from_i420(i420.clone());
    let nv12 = vf.to_nv12_bytes().expect("i420 -> nv12");
    let vf_nv12 = VideoFrame {
        width: 4,
        height: 4,
        format: VideoPixelFormat::Nv12,
        data: nv12,
        timestamp_ms: 42,
    };
    assert_eq!(vf_nv12.into_i420().expect("nv12 -> i420"), i420);
}
