//! Tier 1 Rust E2E tests for the live Group SFU call runtime (Refs #366):
//! HTTP/WS signaling -> `GroupCallSession` -> loopback UDP SFU `srtpNoSeq` ->
//! per-SSRC `PeerAudioMixer` -> `CoreEvent::GroupCallStateChanged`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use alolite_call_media::engine::CallAudioMode;
use alolite_core::core::engine::call::group_screen_share::GroupJoinSfuRequest;
use alolite_core::core::engine::call::{
    BoxFuture, CallManager, CallSignalingTransport, DEFAULT_ECHO_PROBE_TIMEOUT,
    DEFAULT_MEDIA_WATCHDOG_TIMEOUT, DEFAULT_RING_TIMEOUT,
};
use alolite_core::core::events::{CoreEvent, CoreEventSink};
use alolite_protocol::call::signaling::{CallSignalCode, CallSignalWireData, ExtendData};
use alolite_protocol::call::srtp::SrtpContext;
use serde_json::json;
use tokio::net::UdpSocket;

#[derive(Default)]
struct RecordingSink {
    events: Mutex<Vec<CoreEvent>>,
}

impl RecordingSink {
    fn snapshot(&self) -> Vec<CoreEvent> {
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl CoreEventSink for RecordingSink {
    fn emit(&self, event: CoreEvent) {
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(event);
    }
}

type GroupRequestRecord = (String, u32, Vec<String>, bool);

#[derive(Default)]
struct RecordingGroupSignaling {
    requests: Mutex<Vec<GroupRequestRecord>>,
    joins: Mutex<Vec<(String, u32)>>,
    ends: Mutex<Vec<(String, u32)>>,
}

impl CallSignalingTransport for RecordingGroupSignaling {
    fn local_uid_u32(&self) -> BoxFuture<'_, u32> {
        Box::pin(async { 10001 })
    }

    fn request_call<'a>(
        &'a self,
        _peer_id: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<CallSignalWireData>> {
        Box::pin(async { Ok(CallSignalWireData::from_value(&json!({}))) })
    }

    fn send_signal<'a>(
        &'a self,
        _sig: CallSignalCode,
        _peer_id: &'a str,
        _call_id: u32,
        _sess_id: &'a str,
        _is_muted: bool,
        _is_camera_enabled: bool,
        _is_ending: bool,
        _ext: ExtendData,
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn reject_busy<'a>(
        &'a self,
        _peer_id: &'a str,
        _call_id: u32,
        _sess_id: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn log_end_call<'a>(
        &'a self,
        _peer_id: &'a str,
        _call_id: u32,
        _sess_id: &'a str,
        _duration_secs: u64,
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn ack_hold<'a>(
        &'a self,
        _hold: bool,
        _peer_id: &'a str,
        _call_id: u32,
        _sess_id: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn group_request<'a>(
        &'a self,
        group_id: &'a str,
        call_id: u32,
        member_ids: &'a [String],
        is_video: bool,
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        self.requests
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((group_id.to_owned(), call_id, member_ids.to_vec(), is_video));
        Box::pin(async { Ok(()) })
    }

    fn group_join_sfu<'a>(
        &'a self,
        user_id: &'a str,
        call_id: u32,
        _host_call: &'a str,
        _status: i32,
        _src_join_call: i32,
        _audio_state: i32,
        _video_state: i32,
        _data: serde_json::Value,
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        self.joins
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((user_id.to_owned(), call_id));
        Box::pin(async { Ok(()) })
    }

    fn group_end_call<'a>(
        &'a self,
        group_id: &'a str,
        call_id: u32,
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        self.ends
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((group_id.to_owned(), call_id));
        Box::pin(async { Ok(()) })
    }
}

fn make_pcm_rtp(seq: u16, ssrc: u32, samples: &[i16]) -> Vec<u8> {
    let mut pkt = Vec::with_capacity(12 + samples.len() * 2);
    pkt.extend_from_slice(&[0x80, 111, (seq >> 8) as u8, (seq & 0xff) as u8, 0, 0, 0, 1]);
    pkt.extend_from_slice(&ssrc.to_be_bytes());
    for &s in samples {
        pkt.extend_from_slice(&s.to_le_bytes());
    }
    pkt
}

#[tokio::test]
async fn group_sfu_full_lifecycle_mixes_two_ssrcs_and_emits_core_events() {
    let sink = Arc::new(RecordingSink::default());
    let signaling = Arc::new(RecordingGroupSignaling::default());
    let mgr = CallManager::with_wiring(
        DEFAULT_RING_TIMEOUT,
        DEFAULT_MEDIA_WATCHDOG_TIMEOUT,
        DEFAULT_ECHO_PROBE_TIMEOUT,
        CallAudioMode::Null,
        signaling.clone(),
        None,
        sink.clone(),
    );

    // 1. Start outgoing group call (12434).
    mgr.start_group_call(
        "g-sfu-42".into(),
        4200,
        vec!["u1".into(), "u2".into()],
        false,
    )
    .await
    .expect("start_group_call should succeed");

    let snap = mgr.group_call_snapshot();
    assert_eq!(snap.phase, "outgoing_ringing");
    assert_eq!(snap.group_id.as_deref(), Some("g-sfu-42"));
    assert_eq!(snap.call_id, Some(4200));
    assert_eq!(snap.participants.len(), 2);

    // 2. Bind loopback UDP sockets (fake SFU + client) and join SFU (12043).
    let fake_sfu = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let sfu_addr = fake_sfu.local_addr().unwrap();
    let client_sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let client_addr = client_sock.local_addr().unwrap();
    let srtp = SrtpContext::new([0x5au8; 16], [0xa5u8; 14]);

    mgr.join_group_call_sfu(
        GroupJoinSfuRequest {
            group_id: "g-sfu-42".into(),
            user_id: "u1".into(),
            call_id: 4200,
            host_call: "u1".into(),
            status: 1,
            src_join_call: 0,
            audio_state: 1,
            video_state: 0,
            data: json!({}),
        },
        client_sock,
        sfu_addr,
        srtp.clone(),
    )
    .await
    .expect("join_group_call_sfu should succeed");

    assert_eq!(mgr.group_call_snapshot().phase, "joined");

    // 3. Apply incoming WS participant join + mute state + screen share events.
    assert!(mgr
        .handle_group_call_ws_value(&json!({
            "act": "join",
            "data": {
                "groupId": "g-sfu-42",
                "callId": 4200,
                "userId": "u3",
                "displayName": "Lan Chi",
                "audiostate": 0,
                "videostate": 0
            }
        }))
        .is_some());

    let joined_snap = mgr.group_call_snapshot();
    assert_eq!(joined_snap.participants.len(), 3);
    let u3 = joined_snap
        .participants
        .iter()
        .find(|p| p.id == "u3")
        .expect("u3 must be present");
    assert_eq!(u3.name, "Lan Chi");
    assert!(u3.muted);

    // 4. Send two distinct-SSRC `srtpNoSeq` RTP packets from the fake SFU and verify mixed PCM.
    let pkt_peer_a = srtp
        .protect_rtp_no_seq(&make_pcm_rtp(1, 0x1111_0001, &[400, -200, 100, 50]))
        .unwrap();
    let pkt_peer_b = srtp
        .protect_rtp_no_seq(&make_pcm_rtp(2, 0x2222_0002, &[300, 500, -100, 25]))
        .unwrap();
    fake_sfu.send_to(&pkt_peer_a, client_addr).await.unwrap();
    fake_sfu.send_to(&pkt_peer_b, client_addr).await.unwrap();

    for _ in 0..40 {
        if mgr.group_sfu_frames_mixed() >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(mgr.group_sfu_frames_received(), 2);
    assert_eq!(mgr.group_sfu_frames_mixed(), 2);

    let mut mixed = [0_i16; 4];
    assert!(mgr.drain_group_sfu_mixed_pcm(&mut mixed));
    assert_eq!(mixed, [700, 300, 0, 75]);

    // 5. Send outbound `srtpNoSeq` RTP packet to the fake SFU and verify decryption.
    let outbound_plain = make_pcm_rtp(9, 0x9999_0009, &[123, -456]);
    mgr.send_group_sfu_rtp(&outbound_plain)
        .await
        .expect("outbound SFU send should succeed");
    let mut recv_buf = [0u8; 256];
    let (n, _) = tokio::time::timeout(Duration::from_secs(2), fake_sfu.recv_from(&mut recv_buf))
        .await
        .expect("fake SFU should receive outbound RTP")
        .unwrap();
    let decrypted = srtp.unprotect_rtp_no_seq(&recv_buf[..n]).unwrap();
    assert_eq!(decrypted, outbound_plain);

    // 5b. Stale WS events from another call/group must not mutate or kill the active call.
    assert!(mgr
        .handle_group_call_ws_value(&json!({
            "act": "join",
            "data": {
                "groupId": "g-other",
                "callId": 9999,
                "userId": "u-stale"
            }
        }))
        .is_some());
    assert_eq!(mgr.group_call_snapshot().participants.len(), 3);
    assert!(mgr
        .handle_group_call_ws_value(&json!({
            "act": "endcall",
            "data": {
                "groupId": "g-sfu-42",
                "callId": 9999
            }
        }))
        .is_some());
    assert_eq!(mgr.group_call_snapshot().phase, "joined");
    assert_eq!(mgr.group_call_snapshot().participants.len(), 3);
    assert!(mgr.drain_group_sfu_mixed_pcm(&mut mixed));

    // 6. Leave group call (12438) and verify state resets + idle event emitted.
    mgr.leave_group_call("g-sfu-42", 4200)
        .await
        .expect("leave_group_call should succeed");

    let idle_snap = mgr.group_call_snapshot();
    assert_eq!(idle_snap.phase, "idle");
    assert!(idle_snap.participants.is_empty());
    assert!(!mgr.drain_group_sfu_mixed_pcm(&mut mixed));

    assert_eq!(signaling.requests.lock().unwrap().len(), 1);
    assert_eq!(signaling.joins.lock().unwrap().len(), 1);
    assert_eq!(signaling.ends.lock().unwrap().len(), 1);

    let events = sink.snapshot();
    assert!(events.iter().any(|ev| matches!(
        ev,
        CoreEvent::GroupCallStateChanged { phase, participants, .. }
            if phase == "joined" && participants.len() == 3
    )));
    assert!(matches!(
        events.iter().rev().find(|ev| matches!(ev, CoreEvent::GroupCallStateChanged { .. })),
        Some(CoreEvent::GroupCallStateChanged { phase, participants, .. })
            if phase == "idle" && participants.is_empty()
    ));
}

#[tokio::test]
async fn group_sfu_ssrc_opus_decoder_map_isolates_peers_and_caps_decoders() {
    use alolite_call_media::NullOpusDecoder;
    use alolite_core::core::engine::call::group_sfu::SsrcOpusDecoderMap;

    let mut map = SsrcOpusDecoderMap::new(|| Box::new(NullOpusDecoder));
    assert!(map.decode_packet(101, &[]).is_none());

    let pcm_a = map
        .decode_packet(101, &[0x01, 0x02])
        .expect("peer 101 decoded");
    let pcm_b = map
        .decode_packet(202, &[0x03, 0x04])
        .expect("peer 202 decoded");
    assert!(!pcm_a.is_empty());
    assert!(!pcm_b.is_empty());
    assert_eq!(map.decoder_count(), 2);

    // Fill up to cap (32) and verify excess SSRCs are safely dropped.
    for ssrc in 1000..1040 {
        let _ignored = map.decode_packet(ssrc, &[0x01]);
    }
    assert_eq!(map.decoder_count(), 32);
}
