use std::time::Duration;

use crate::common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};
use crate::protocol::wire::{domain_or, error_text, obj, require_login, strip_group_prefix};
use anyhow::Result;
use serde_json::{json, Map, Value};

use super::batch::{CloudMessagesPage, LastMsgsBatch, PollBatch};
use super::state::PollState;
use crate::clock::unix_now;
use crate::protocol::messaging::threads::{deduplicate_threads, Thread};
use crate::protocol::session::{Session, SessionError};
use crate::protocol::social::groups::resolve_thread_names;

pub async fn get_last_msgs(s: &Session, thread_ids: &[String]) -> Result<LastMsgsBatch> {
    require_login(s)?;
    let mut map = Map::new();
    if thread_ids.len() <= 25 {
        for id in thread_ids {
            let clean = id.trim_start_matches("group_").trim_start_matches('g');
            let key = if id.starts_with("group_") || id.starts_with('g') {
                format!("{clean}_1")
            } else {
                format!("{clean}_0")
            };
            map.insert(key, json!("1"));
        }
    }
    let map_str = serde_json::to_string(&map).unwrap_or_else(|_| "{}".into());
    let body = obj(&[
        ("threadIdLocalMsgId", json!(map_str)),
        ("imei", json!(s.imei)),
    ]);
    let raw = s
        .api_get_with_plain_fallback(
            crate::protocol::registry::conv::PRELOAD_GET_LAST_MSGS,
            Some(&body),
            "polling::get_last_msgs::encoded_params",
        )
        .await?;
    Ok(LastMsgsBatch::new(raw))
}

pub async fn get_last_seen(
    s: &Session,
    group_ids: &[String],
    user_ids: &[String],
) -> Result<Value> {
    require_login(s)?;
    if group_ids.is_empty() && user_ids.is_empty() {
        return Ok(json!({}));
    }
    let clean_groups: Vec<&str> = group_ids
        .iter()
        .map(|id| strip_group_prefix(id))
        .filter(|id| !id.is_empty())
        .collect();
    let param = json!({
        "group": clean_groups,
        "oneone": user_ids,
    });
    let param_str = serde_json::to_string(&param).unwrap_or_else(|_| "{}".into());
    let body = obj(&[("param", json!(param_str))]);
    s.api_get_with_plain_fallback(
        crate::protocol::registry::conv::PRELOAD_GET_LAST_SEEN,
        Some(&body),
        "polling::get_last_seen::encoded_params",
    )
    .await
}

/// Fetch cloud/group history; `is_old` requires a non-zero `global_msg_id` cursor.
pub async fn get_cloud_messages(
    s: &Session,
    conv_id: &str,
    global_msg_id: &str,
    is_old: bool,
    count: u32,
) -> Result<CloudMessagesPage> {
    let login = require_login(s)?;
    if is_old && (global_msg_id.is_empty() || global_msg_id == "0") {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidHistoryCursor,
            "getoldv2 requires a valid non-zero globalMsgId cursor",
        )
        .into());
    }
    let clean_id = strip_group_prefix(conv_id);
    let is_send2me = !login.send2me_id.is_empty() && login.send2me_id == clean_id;
    let mut map = Map::new();
    map.insert("groupId".into(), json!(clean_id));
    map.insert(
        "globalMsgId".into(),
        json!(if global_msg_id.is_empty() {
            "0"
        } else {
            global_msg_id
        }),
    );
    map.insert("count".into(), json!(count));
    map.insert("msgIds".into(), json!([]));
    map.insert("imei".into(), json!(s.imei));
    if is_send2me {
        map.insert("isOA".into(), json!(1));
    }
    map.insert("src".into(), json!(-1));
    let body = Value::Object(map);
    let spec = if is_old {
        crate::protocol::registry::cloud::GET_OLD_V2
    } else {
        crate::protocol::registry::cloud::GET_RECENT_V2
    };
    let mut dec = s.api_get_with_query(spec, Some(&body), "nretry=0").await?;
    if let Some(d_str) = dec.get("data").and_then(Value::as_str) {
        let trimmed = d_str.trim();
        if (trimmed.starts_with('{') && trimmed.ends_with('}'))
            || (trimmed.starts_with('[') && trimmed.ends_with(']'))
        {
            if let Ok(parsed_data) = serde_json::from_str::<Value>(trimmed) {
                dec["data"] = parsed_data;
            }
        }
    }
    Ok(CloudMessagesPage::from_wire(dec))
}

pub async fn get_chat_from_polling(s: &Session, state: &mut PollState) -> Result<PollBatch> {
    require_login(s)?;
    // Without the session cookie/AES key the long-poll host answers a bare `HTTP 400`,
    // so skip the round-trip instead of hammering it every tick.
    if !s.has_live_credentials() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::NotLoggedIn,
            CoreErrorReason::SessionMissingCredentials,
            "session missing zpw_sek/secret_key, skipping long-poll",
        )
        .into());
    }
    let host = domain_or(&s.domains.lp_chat, crate::endpoints::LP_CHAT_DEFAULT);
    let ts = unix_now();
    let url = format!(
        "{host}/?{}&params={}&ts={ts}",
        s.common_params(),
        state.encode_params()
    );
    let fut = s.get(&url);
    match tokio::time::timeout(Duration::from_millis(12000), fut).await {
        Ok(Ok(resp)) => {
            let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
            let env = crate::protocol::wire::ErrorEnvelopeWireData::parse(&dec);
            if let Some(code) = env.code_opt() {
                if code != 0 {
                    return Err(SessionError::new(code, error_text(env.message())).into());
                }
            }
            state.update_from_response(&dec);
            Ok(PollBatch::from_wire(dec, ts))
        }
        Ok(Err(e)) => Err(e),
        Err(_) => Ok(PollBatch::from_wire(
            json!({"error_code": 0, "data": {}}),
            ts,
        )),
    }
}

fn newest_numeric_message_id(thread: &Thread) -> Option<String> {
    thread
        .messages
        .iter()
        .filter(|m| !m.id.is_empty() && m.id.bytes().all(|b| b.is_ascii_digit()))
        .max_by(|a, b| {
            crate::protocol::messaging::unread::compare_ids(&a.id, &b.id)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|m| m.id.clone())
}

pub fn snapshot_newest_numeric_ids(
    threads: &[Thread],
) -> std::collections::HashMap<String, String> {
    threads
        .iter()
        .filter_map(|t| newest_numeric_message_id(t).map(|id| (t.id.clone(), id)))
        .collect()
}

pub fn collect_known_preview_ids(threads: &[Thread]) -> Vec<String> {
    threads
        .iter()
        .filter(|t| !t.id.is_empty())
        .map(|t| {
            if t.is_group && !t.id.starts_with('g') && !t.id.starts_with("group_") {
                format!("g{}", t.id)
            } else {
                t.id.clone()
            }
        })
        .collect()
}

pub fn collect_cloud_refresh_group_ids(
    threads: &[Thread],
    saw_reset: bool,
    pre_preview_newest: &std::collections::HashMap<String, String>,
) -> Vec<String> {
    threads
        .iter()
        .filter(|t| {
            if !t.is_group || t.id.is_empty() {
                return false;
            }
            if t.messages.is_empty() {
                return true;
            }
            if !saw_reset {
                return false;
            }
            let Some(prev_id) = pre_preview_newest.get(&t.id) else {
                return true;
            };
            t.messages.iter().any(|m| {
                crate::protocol::messaging::unread::compare_ids(&m.id, prev_id)
                    .is_some_and(|o| o.is_gt())
            })
        })
        .map(|t| t.id.clone())
        .collect()
}

/// Prune empty placeholder threads, deduplicate, anchor initial `last_seen_id`, and observe unreads (`INV-6`).
pub fn finalize_bootstrap_threads(threads: &mut Vec<Thread>, uin: &str) {
    threads.retain(|t| !t.messages.is_empty() || !t.name.starts_with("Người dùng "));
    deduplicate_threads(threads, None);

    // Anchor `last_seen_id` on first-ever bootstrap if the server omitted a read point so
    // historical messages do not fabricate unread badges while future messages still count.
    for t in threads.iter_mut() {
        if t.unread.last_seen_id.is_none() {
            if let Some(newest_id) = newest_numeric_message_id(t) {
                t.unread.advance_seen(&newest_id);
            }
        }
        t.unread.observe_for_account(&t.messages, uin);
    }
}

/// Pure protocol: merges live/preview/cloud updates into `threads` without writing to disk.
pub async fn poll_new_messages(
    s: &Session,
    state: &mut PollState,
    threads: &mut Vec<Thread>,
) -> Result<()> {
    let login = require_login(s)?;
    let mut saw_reset = false;
    for _ in 0..3 {
        let Ok(batch) = get_chat_from_polling(s, state).await else {
            break;
        };
        batch.merge_into(threads);
        batch.merge_read_points_into(threads);
        if batch.has_reset {
            saw_reset = true;
            crate::logger::log_error(
                "polling::poll_new_messages",
                "getChatFromPolling returned has_reset; using preview sync fallback",
            );
        }
        if !batch.more && !batch.has_reset {
            break;
        }
    }
    // Snapshot newest known message IDs before `get_last_msgs` so `has_reset` only pulls
    // cloud history for threads whose server preview is strictly newer than local SQLite.
    let pre_preview_newest = snapshot_newest_numeric_ids(threads);
    if let Ok(preview_batch) = get_last_msgs(s, &[]).await {
        preview_batch.merge_into(threads);
        preview_batch.merge_read_points_into(threads);
    }
    let known_ids = collect_known_preview_ids(threads);
    for chunk in known_ids.chunks(25) {
        if let Ok(preview_batch) = get_last_msgs(s, chunk).await {
            preview_batch.merge_into(threads);
            preview_batch.merge_read_points_into(threads);
        }
    }
    let send2me_id = login.send2me_id.clone();
    if !send2me_id.is_empty()
        && (saw_reset
            || threads
                .iter()
                .find(|t| t.id == send2me_id)
                .is_none_or(|t| t.messages.is_empty()))
    {
        if let Ok(cm_page) = get_cloud_messages(s, &send2me_id, "0", false, 50).await {
            if let Some(t) = threads.iter_mut().find(|t| t.id == send2me_id) {
                cm_page.merge_into_thread(t);
            } else {
                cm_page.merge_into_threads(threads);
            }
        }
    }
    // Only fetch cloud history for groups that have zero local messages, or when `has_reset`
    // occurred and `get_last_msgs` revealed a strictly newer message ID than local SQLite.
    let target_group_ids = collect_cloud_refresh_group_ids(threads, saw_reset, &pre_preview_newest);
    for gid in target_group_ids {
        if let Ok(cm_page) = get_cloud_messages(s, &gid, "0", false, 50).await {
            if let Some(t) = threads.iter_mut().find(|t| t.id == gid) {
                cm_page.merge_into_thread(t);
            }
        }
    }
    resolve_thread_names(s, threads).await;
    finalize_bootstrap_threads(threads, &login.uin);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::session::LoginInfo;

    #[tokio::test]
    async fn long_poll_skips_when_session_credentials_are_missing() {
        let mut s = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        s.login = Some(LoginInfo::default());
        let mut state = PollState::default();

        let err = get_chat_from_polling(&s, &mut state).await.unwrap_err();
        assert!(err.to_string().contains("zpw_sek/secret_key"));
    }

    #[tokio::test]
    async fn get_last_msgs_and_get_cloud_messages_fail_over_and_preserve_wire_format() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::time::Duration;

        let spawn = |responses: Vec<(u16, String)>| {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let host = format!("http://{}", listener.local_addr().unwrap());
            let h = std::thread::spawn(move || {
                let mut targets = Vec::new();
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
                    targets.push(target);
                    let reason = if status == 404 { "Not Found" } else { "OK" };
                    write!(
                        stream,
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
                        body.len(),
                        body
                    )
                    .unwrap();
                }
                targets
            });
            (host, h)
        };

        let key = b"1234567890123456".to_vec();
        let last_msgs_ok = r#"{"error_code":0,"data":{"msgs":[]}}"#.to_string();
        let cloud_enc = serde_json::json!({
            "error_code": 0,
            "data": crate::crypto::encode_aes(
                &key,
                r#"{"error_code":0,"data":{"msgs":[]}}"#
            ).unwrap()
        })
        .to_string();

        let (bad_conv, bad_ch) = spawn(vec![(404, "missing".into())]);
        let (good_conv, good_ch) = spawn(vec![(200, last_msgs_ok)]);
        let (bad_cloud, bad_clh) = spawn(vec![(404, "missing".into())]);
        let (good_cloud, good_clh) = spawn(vec![(200, cloud_enc)]);

        let mut s = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        s.login = Some(LoginInfo::default());
        s.domains.skip_builtin_candidates = true;
        s.domains.convers_api = bad_conv;
        s.domains
            .service_map_candidates
            .insert("conversation".into(), vec![good_conv]);
        s.domains.cloud_msg = bad_cloud;
        s.domains
            .service_map_candidates
            .insert("group_cloud_message".into(), vec![good_cloud]);

        let batch = get_last_msgs(&s, &["123".into()]).await.unwrap();
        assert_eq!(batch.raw_value()["error_code"], 0);

        s.secret_key = Some(key);
        let page = get_cloud_messages(&s, "g99", "0", false, 20).await.unwrap();
        assert!(!page.has_more);
        assert_eq!(page.raw_value()["error_code"], 0);

        let _ = bad_ch.join().unwrap();
        let _ = bad_clh.join().unwrap();
        let conv_targets = good_ch.join().unwrap();
        let cloud_targets = good_clh.join().unwrap();
        assert!(conv_targets[0].starts_with("/api/preloadconvers/get-last-msgs?"));
        assert!(cloud_targets[0].starts_with("/api/cm/getrecentv2?"));
        assert!(cloud_targets[0].ends_with("&nretry=0"));
    }
}
