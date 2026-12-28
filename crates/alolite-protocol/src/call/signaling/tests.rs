use super::*;
use crate::registry::{lookup_command, voice_call};
use serde_json::Value;

#[test]
fn extend_data_defaults_to_srtp_mode_1_and_roundtrips() {
    let ext = ExtendData::default();
    assert_eq!(ext.srtp_mode, 1);
    assert_eq!(ext.max_ft, 60);
    assert_eq!(ext.packet_mode, 2);
    assert_eq!(ext.support_hevc_decode, 0);

    let encoded = ext.to_json_string().unwrap();
    let decoded = ExtendData::from_value(&Value::String(encoded)).unwrap();
    assert_eq!(decoded, ext);
}

#[test]
fn voicecall_registry_commands_11300_to_11311_and_12006_resolve() {
    for id in 11300..=11311 {
        assert!(
            lookup_command(id).is_some(),
            "missing voicecall command {id}"
        );
    }
    assert!(lookup_command(12006).is_some());
    assert_eq!(lookup_command(11300), Some(voice_call::REQUEST_CALL));
    assert_eq!(lookup_command(12006), Some(voice_call::CONF));
}

#[test]
fn signaling_payload_builders_produce_expected_wire_fields() {
    let ext = ExtendData::default();
    let req = build_request_call_params("user-2", 0, &ext).unwrap();
    assert_eq!(req["calleeId"], "user-2");
    assert!(req["callId"].as_u64().unwrap_or(0) >= 100_000_000);
    assert_eq!(req["typeRequest"], 1);
    assert_eq!(req["codec"], "[]");

    let video_req = build_request_call_params("user-2", 1, &ext).unwrap();
    assert_eq!(video_req["typeRequest"], 3);

    let req_init = build_request_params("user-2", 464564007, "sess-1", &ext).unwrap();
    assert_eq!(req_init["callId"], 464564007);
    assert_eq!(req_init["subCommand"], 3);
    let parsed_ext = ExtendData::from_value(&req_init["extendData"]).unwrap();
    assert_eq!(parsed_ext.srtp_mode, 1);

    let ans = build_answer_params("user-1", 464564007, "sess-1", 0, &ext).unwrap();
    assert_eq!(ans["callerId"], "user-1");
    assert_eq!(ans["callId"], 464564007);
    assert_eq!(ans["status"], 0);
    assert_eq!(ans["subCommand"], 3);

    let conf = build_conf_params("user-2", 464564007, false, true, None);
    assert_eq!(conf["calleeId"], "user-2");
    assert_eq!(conf["callId"], 464564007);
    assert_eq!(conf["isOnCam"], 0);
    assert_eq!(conf["isOnMic"], 1);

    let log_end = build_log_end_call_params("user-2", 464564007, "sess-1", 42, 0);
    assert_eq!(log_end["call_id"], 464564007);
    assert_eq!(log_end["partner_id"], "user-2");
    assert_eq!(log_end["duration"], 42);
}

#[test]
fn call_signal_wire_data_parses_401_invite_and_redacts_secrets_in_debug() {
    let raw = serde_json::json!({
        "error_code": 0,
        "data": {
            "cmd": 401,
            "callId": 464564007,
            "sessId": "sess-0001",
            "callerId": "100001",
            "calleeId": "100002",
            "isVideo": 0,
            "rtpIP": "192.0.2.10:4200",
            "srtpKey": "super-secret-master-key",
            "extendData": "{\"srtpMode\":1,\"maxFT\":60}"
        }
    });
    let parsed = CallSignalWireData::from_value(&raw);
    assert_eq!(parsed.signal_code(), Some(CallSignalCode::RequestCall));
    assert_eq!(parsed.call_id_u32(), Some(464564007));
    assert_eq!(parsed.sess_id_str().as_deref(), Some("sess-0001"));
    assert_eq!(parsed.caller_id_str().as_deref(), Some("100001"));
    assert!(!parsed.is_video_call());
    assert_eq!(parsed.parsed_extend_data().srtp_mode, 1);

    let dbg = format!("{parsed:?}");
    assert!(!dbg.contains("super-secret-master-key"));
    assert!(!dbg.contains("192.0.2.10"));

    let relay = RelayServerAddr {
        ip: "198.51.100.42".to_string(),
        port: 4200,
        server_type: 1,
        rtcp_addr: Some("198.51.100.42:4201".to_string()),
        rtp_ipv6: None,
        rtcp_ipv6: None,
    };
    assert!(!format!("{relay:?}").contains("198.51.100.42"));

    let key = SrtpKeyMaterial::from_bytes(vec![0xAA; 30]);
    assert!(!format!("{key:?}").contains("AA"));
}

#[test]
fn call_signal_wire_data_extracts_32bit_media_uids_and_sess_id_srtp_fallback() {
    let sess_154 = "0123456789abcdef0123456789ABCD".to_string() + &"x".repeat(124);
    let resp_11300 = serde_json::json!({
        "error_code": 0,
        "data": {
            "id": 1188977383,
            "fromId": 314159265,
            "toId": 271828182,
            "sessId": sess_154,
            "rtpIP": "198.51.100.10:4200",
            "rtcpIP": "198.51.100.10:4201",
            "servers": [
                {
                    "rtpaddr": "198.51.100.11:4200",
                    "rtcpaddr": "198.51.100.11:4201",
                    "rtpIPv6": "[2001:db8::1]:4200",
                    "rtcpIPv6": "[2001:db8::1]:4201",
                    "spTcp": 0,
                    "bonus": 0
                }
            ]
        }
    });
    let parsed = CallSignalWireData::from_value(&resp_11300);
    assert_eq!(parsed.call_id_u32(), Some(1188977383));
    assert_eq!(parsed.from_media_uid_u32(), Some(314159265));
    assert_eq!(parsed.to_media_uid_u32(), Some(271828182));

    let srtp = parsed
        .srtp_key_material()
        .expect("should fallback to 30-byte sessId prefix");
    assert_eq!(srtp.as_bytes(), b"0123456789abcdef0123456789ABCD");

    let relays = parsed.relay_servers();
    assert_eq!(relays.len(), 2);
    assert_eq!(relays[0].rtp_host_port(), "198.51.100.11:4200");
    assert_eq!(relays[0].rtcp_host_port(), "198.51.100.11:4201");
    assert_eq!(relays[1].rtp_host_port(), "198.51.100.10:4200");
    assert_eq!(relays[1].rtcp_host_port(), "198.51.100.10:4201");
}

#[test]
fn call_signal_wire_data_parses_ws_act_request_envelope_with_nested_params() {
    let ws_control = serde_json::json!({
        "fileType": "voip",
        "act": "request",
        "data": {
            "callId": 1188977383,
            "uidFrom": 314159265,
            "uidTo": 271828182,
            "uidN": "8491234567890123456",
            "session": "0123456789abcdef0123456789ABCDxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
            "rtpAddress": "198.51.100.11:4200",
            "rtcpAddress": "198.51.100.11:4201",
            "params": "{\"id\":1188977383,\"Dname\":\"Caller Name\",\"avatar\":\"https://example.com/a.jpg\",\"extendData\":\"{\\\"srtpMode\\\":1,\\\"maxFT\\\":60}\"}"
        }
    });
    let parsed = CallSignalWireData::from_value(&ws_control);
    assert_eq!(parsed.signal_code(), Some(CallSignalCode::RequestCall));
    assert_eq!(parsed.call_id_u32(), Some(1188977383));
    assert_eq!(
        parsed.caller_id_str().as_deref(),
        Some("8491234567890123456")
    );
    assert_eq!(parsed.from_media_uid_u32(), Some(314159265));
    assert_eq!(parsed.to_media_uid_u32(), Some(271828182));
    assert_eq!(parsed.peer_display_name().as_deref(), Some("Caller Name"));
    assert!(parsed.srtp_key_material().is_some());
}

#[test]
fn p2p_candidates_extracts_ip_pipe_port_and_object_candidates() {
    let raw = serde_json::json!({
        "cmd": 401,
        "callId": 123,
        "extendData": {
            "srtpMode": 1,
            "extraInfo": {
                "p2pAddr": "198.51.100.1|50000,198.51.100.2:50001",
                "p2pCandidates": [
                    { "ip": "198.51.100.3", "port": 50002 }
                ]
            }
        }
    });
    let parsed = CallSignalWireData::from_value(&raw);
    let cands = parsed.p2p_candidates();
    assert_eq!(cands.len(), 3);
    assert_eq!(cands[0], "198.51.100.1:50000".parse().unwrap());
    assert_eq!(cands[1], "198.51.100.2:50001".parse().unwrap());
    assert_eq!(cands[2], "198.51.100.3:50002".parse().unwrap());
}
#[test]
fn call_signal_wire_data_prefers_zrtc_config_srtp_key_over_sess_id_fallback() {
    let sess_154 = "0123456789abcdef0123456789ABCD".to_string() + &"x".repeat(124);
    let zrtc_key = "ZRTC_30BYTE_MASTER_KEY_SALT_01";
    assert_eq!(zrtc_key.len(), 30);
    let resp_11300 = serde_json::json!({
        "error_code": 0,
        "data": {
            "id": 520977790,
            "sessId": sess_154,
            "zrtc_config": {
                "srtpKey": zrtc_key,
                "srtpMode": 1
            }
        }
    });
    let parsed = CallSignalWireData::from_value(&resp_11300);
    let key = parsed.srtp_key_material().expect("zrtc_config srtpKey");
    assert_eq!(key.as_bytes(), zrtc_key.as_bytes());
    assert_eq!(parsed.parsed_extend_data().srtp_mode, 1);
}
#[test]
fn extend_data_with_video_sets_call_type_1_and_h264_codec() {
    let audio_ext = ExtendData::default().with_video(false);
    assert_eq!(audio_ext.call_type, 0);
    assert!(audio_ext.video.is_none());

    let video_ext = ExtendData::default().with_video(true);
    assert_eq!(video_ext.call_type, 1);
    let v: Value = serde_json::from_str(&video_ext.to_json_string().unwrap()).unwrap();
    assert_eq!(v["callType"], 1);
    assert_eq!(v["video"]["codec"][0]["name"], "h264");
    assert_eq!(v["video"]["codec"][0]["payload"], 97);
}
