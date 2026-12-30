use super::rpc::{build_react_seen_payload, classify_react_seen_ack, send_reaction};
use super::types::ReactSeenOutcome;

#[tokio::test]
async fn send_reaction_fails_over_on_404_and_decrypts() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::Duration;

    let spawn = |responses: Vec<(u16, String)>| {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let h = std::thread::spawn(move || {
            let mut paths = Vec::new();
            for (status, body) in responses {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut raw = Vec::new();
                while !raw.ends_with(b"\r\n\r\n") {
                    let mut b = [0u8];
                    stream.read_exact(&mut b).unwrap();
                    raw.push(b[0]);
                }
                let head = String::from_utf8(raw).unwrap();
                let target = head
                    .lines()
                    .next()
                    .unwrap()
                    .split_whitespace()
                    .nth(1)
                    .unwrap()
                    .to_string();
                let clen: usize = head
                    .lines()
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse().unwrap())
                    })
                    .unwrap_or(0);
                if clen > 0 {
                    let mut buf = vec![0u8; clen];
                    stream.read_exact(&mut buf).unwrap();
                }
                paths.push(target);
                let reason = if status == 404 { "Not Found" } else { "OK" };
                write!(
                    stream,
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                )
                .unwrap();
            }
            paths
        });
        (host, h)
    };

    let key = b"1234567890123456".to_vec();
    let ack_enc = serde_json::json!({
        "error_code": 0,
        "data": crate::crypto::encode_aes(&key, r#"{"error_code":0,"data":{}}"#).unwrap()
    })
    .to_string();

    let (bad_host, bad_h) = spawn(vec![(404, "missing".into())]);
    let (good_host, good_h) = spawn(vec![(200, ack_enc)]);

    let mut s = crate::session::Session::new(
        alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    s.login = Some(crate::session::LoginInfo::default());
    s.secret_key = Some(key);
    s.domains.skip_builtin_candidates = true;
    s.domains
        .service_map_candidates
        .insert("reaction".into(), vec![bad_host, good_host]);

    let msg = super::super::threads::ChatMessage {
        id: "500".into(),
        client_message_id: "100".into(),
        ..Default::default()
    };
    let ack = send_reaction(&s, "u-1", false, &msg, "👍").await.unwrap();
    assert!(ack.is_ok());

    let _ = bad_h.join().unwrap();
    let paths = good_h.join().unwrap();
    assert!(paths[0].starts_with("/api/message/reaction?"));
}

#[test]
fn build_react_seen_payload_and_classify_ack_codes() {
    let dm = build_react_seen_payload("1001", false, &["9001".into()], "imei-1");
    assert_eq!(
        dm,
        serde_json::json!({
            "seenInfos": [{ "uid": "1001", "msgIds": ["9001"] }],
            "imei": "imei-1"
        })
    );

    let grp = build_react_seen_payload("g2002", true, &["9002".into()], "imei-1");
    assert_eq!(
        grp,
        serde_json::json!({
            "seenInfos": [{ "groupId": "2002", "msgIds": ["9002"] }],
            "imei": "imei-1"
        })
    );

    assert_eq!(
        classify_react_seen_ack(&crate::wire::ActionAck::ok()),
        ReactSeenOutcome::Ack
    );
    assert_eq!(
        classify_react_seen_ack(&crate::wire::ActionAck::from_wire(
            &serde_json::json!({"error_code": -69})
        )),
        ReactSeenOutcome::TerminalStop(-69)
    );
    assert_eq!(
        classify_react_seen_ack(&crate::wire::ActionAck::from_wire(
            &serde_json::json!({"error_code": 112})
        )),
        ReactSeenOutcome::Retryable(112)
    );
}
