use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::state::numeric_id;
use crate::protocol::messaging::threads::Thread;

use crate::protocol::wire::{opt_str, opt_u64, unwrap_data, WireData};

fn field_string(v: Option<&Value>) -> Option<String> {
    opt_str(v)
        .map(str::to_owned)
        .or_else(|| opt_u64(v).map(|n| n.to_string()))
}

/// Picks the first present cursor key without falling through if its value is not an array.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ReadPointsWireData {
    #[serde(rename = "clearUnreads")]
    pub clear_unreads: Option<Value>,
    #[serde(rename = "clearUnreadInfo")]
    pub clear_unread_info: Option<Value>,
    #[serde(rename = "statusMap")]
    pub status_map: Option<Value>,
}

impl ReadPointsWireData {
    pub fn entries(&self) -> &[Value] {
        self.clear_unreads
            .as_ref()
            .or(self.clear_unread_info.as_ref())
            .or_else(|| self.status_map.as_ref().and_then(|m| m.get("clearUnreads")))
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ReadPointWireData {
    #[serde(rename = "idTo")]
    pub id_to: Option<Value>,
    #[serde(rename = "lastMsgId")]
    pub last_msg_id: Option<Value>,
    #[serde(rename = "isGroup")]
    pub is_group: Option<Value>,
    #[serde(rename = "type")]
    pub entry_type: Option<Value>,
    #[serde(rename = "sct")]
    pub sct: Option<Value>,
}

impl ReadPointWireData {
    pub fn is_ignored_subchat(&self) -> bool {
        self.entry_type.as_ref().and_then(Value::as_i64) == Some(2) && self.sct.is_some()
    }

    pub fn is_reaction_clear(&self) -> bool {
        self.entry_type.as_ref().and_then(Value::as_i64) == Some(1)
    }

    pub fn id_to(&self) -> Option<String> {
        field_string(self.id_to.as_ref())
    }

    pub fn last_msg_id(&self) -> Option<String> {
        field_string(self.last_msg_id.as_ref())
    }

    pub fn is_group(&self) -> bool {
        self.is_group
            .as_ref()
            .is_some_and(|v| v.as_bool() == Some(true) || v.as_i64() == Some(1))
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ManualUnreadSnapshotWireData {
    #[serde(rename = "error_code")]
    pub error_code: Option<Value>,
    #[serde(rename = "convsGroup")]
    pub convs_group: Option<Vec<Value>>,
    #[serde(rename = "convsUser")]
    pub convs_user: Option<Vec<Value>>,
}

impl ManualUnreadSnapshotWireData {
    pub fn check(&self) -> anyhow::Result<()> {
        if let Some(code) = self.error_code.as_ref() {
            if code.as_i64().or_else(|| code.as_str()?.parse().ok()) != Some(0) {
                anyhow::bail!("Manual unread request failed");
            }
        }
        Ok(())
    }

    pub fn rows(&self) -> Option<(&[Value], &[Value])> {
        Some((self.convs_group.as_deref()?, self.convs_user.as_deref()?))
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ManualUnreadRowWireData {
    #[serde(rename = "id")]
    pub id: Option<Value>,
    #[serde(rename = "cliMsgId")]
    pub cli_msg_id: Option<Value>,
    #[serde(rename = "fromUid")]
    pub from_uid: Option<Value>,
}

impl ManualUnreadRowWireData {
    pub fn id(&self) -> Option<String> {
        field_string(self.id.as_ref())
    }

    pub fn cli_msg_id(&self) -> Option<String> {
        field_string(self.cli_msg_id.as_ref())
    }

    pub fn from_uid(&self) -> Option<String> {
        field_string(self.from_uid.as_ref())
    }
}

/// Advances only reaction read points (`last_seen_react_id`), used for `CTRL_PUSH_CLEAR_REACT` (`613`).
pub fn merge_reaction_read_points(threads: &mut [Thread], data: &Value) {
    merge_read_points_inner(threads, data, true);
}

/// Ignores subchat cursors (`type == 2` with `sct` present).
pub fn merge_read_points(threads: &mut [Thread], data: &Value) {
    merge_read_points_inner(threads, data, false);
}

fn merge_read_points_inner(threads: &mut [Thread], data: &Value, reaction_only: bool) {
    if threads.is_empty() {
        return;
    }
    let raw_root = unwrap_data(data);
    let parsed_root;
    let root = match raw_root {
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.starts_with('{') || trimmed.starts_with('[') {
                parsed_root = serde_json::from_str::<Value>(trimmed).unwrap_or(Value::Null);
                &parsed_root
            } else {
                raw_root
            }
        }
        other => other,
    };
    let wire = ReadPointsWireData::from_value(root);
    let wire_entries = wire.entries();
    let entries: &[Value] = if !wire_entries.is_empty() {
        wire_entries
    } else if root.get("idTo").is_some() {
        std::slice::from_ref(root)
    } else {
        return;
    };

    let mut exact_idx: HashMap<String, usize> = HashMap::with_capacity(threads.len());
    let mut group_idx: HashMap<String, usize> = HashMap::new();
    for (idx, t) in threads.iter().enumerate() {
        exact_idx.entry(t.id.clone()).or_insert(idx);
        if t.is_group {
            group_idx
                .entry(t.id.trim_start_matches('g').to_string())
                .or_insert(idx);
        }
    }

    for entry in entries {
        let entry = ReadPointWireData::from_value(entry);
        if entry.is_ignored_subchat() {
            continue;
        }
        let (Some(id), Some(point)) = (entry.id_to(), entry.last_msg_id()) else {
            continue;
        };
        if numeric_id(&point).is_none_or(|id| id == "0") || id.is_empty() || id == "0" {
            continue;
        }
        let group = entry.is_group();
        let found_idx = if group {
            let bare = id.trim_start_matches('g');
            let exact = if id.starts_with('g') {
                exact_idx.get(id.as_str()).copied()
            } else {
                exact_idx.get(&format!("g{bare}")).copied()
            };
            let grp = group_idx.get(bare).copied();
            match (exact, grp) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            }
        } else {
            exact_idx.get(id.as_str()).copied()
        };
        if let Some(idx) = found_idx {
            let thread = &mut threads[idx];
            if reaction_only || entry.is_reaction_clear() {
                thread.unread.advance_seen_react(&point);
            } else {
                thread.unread.advance_seen(&point);
            }
            thread.unread.fresh = true;
        }
    }
}

/// Complete read-only manual-mark snapshot. No conversations are created by this adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualUnreadMark {
    pub thread_id: String,
    pub client_message_id: String,
    pub from_uid: String,
}

pub fn parse_manual_unread_marks(response: &Value) -> anyhow::Result<Vec<ManualUnreadMark>> {
    ManualUnreadSnapshotWireData::from_value(response).check()?;
    let raw = response.get("data").unwrap_or(response);
    let decoded;
    let data = if let Some(text) = raw.as_str() {
        decoded = serde_json::from_str::<Value>(text)
            .map_err(|err| anyhow::anyhow!("Invalid manual unread payload: {err}"))?;
        &decoded
    } else {
        raw
    };
    let snapshot = ManualUnreadSnapshotWireData::from_value(data);
    snapshot.check()?;
    let Some((groups, users)) = snapshot.rows() else {
        anyhow::bail!("Incomplete manual unread snapshot");
    };
    let mut marks = Vec::new();
    for (rows, group) in [(groups, true), (users, false)] {
        for row in rows {
            let row = ManualUnreadRowWireData::from_value(row);
            let id = row
                .id()
                .filter(|id| !id.is_empty() && id != "0")
                .ok_or_else(|| anyhow::anyhow!("Invalid manual unread identity"))?;
            marks.push(ManualUnreadMark {
                thread_id: if group {
                    format!("g{}", id.trim_start_matches('g'))
                } else {
                    id
                },
                client_message_id: row.cli_msg_id().unwrap_or_default(),
                from_uid: row.from_uid().unwrap_or_default(),
            });
        }
    }
    Ok(marks)
}

pub fn merge_manual_unread_marks(threads: &mut [Thread], marks: &[ManualUnreadMark]) {
    let mark_ids: HashSet<&str> = marks.iter().map(|mark| mark.thread_id.as_str()).collect();
    for thread in threads {
        thread.unread.marked_unread = mark_ids.contains(thread.id.as_str());
        thread.unread.settings_fresh = true;
        thread.unread.fresh = true;
    }
}

/// Read-only `getMarkAsUnread` snapshot; does not mutate account state.
pub async fn fetch_manual_unread_marks(
    session: &crate::session::Session,
) -> anyhow::Result<Vec<ManualUnreadMark>> {
    if session.login.is_none() {
        anyhow::bail!("No active session");
    }
    let response = session
        .api_get(
            crate::protocol::registry::conv::GET_UNREAD_MARK,
            Some(&serde_json::json!({})),
        )
        .await?;
    parse_manual_unread_marks(&response)
}

#[derive(Debug, Clone, Default)]
pub struct SeenMessageMeta {
    pub cli_msg_id: Option<String>,
    pub sender_id: Option<String>,
    pub dest_id: Option<String>,
    pub msg_type: Option<String>,
    pub st: Option<i64>,
    pub at: Option<i64>,
    pub cmd: Option<i64>,
    pub ts: Option<i64>,
}

impl SeenMessageMeta {
    pub fn from_stored(msg_type: &str, sender_id: &str, ts: i64, raw_json: &str) -> Self {
        let raw: serde_json::Value = if raw_json.is_empty() {
            serde_json::Value::Null
        } else {
            serde_json::from_str(raw_json).unwrap_or(serde_json::Value::Null)
        };
        let pick_s = |keys: &[&str]| {
            keys.iter().find_map(|k| {
                raw.get(*k).and_then(|v| {
                    v.as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .or_else(|| v.as_i64().map(|n| n.to_string()))
                })
            })
        };
        let pick_i = |keys: &[&str]| {
            keys.iter().find_map(|k| {
                raw.get(*k).and_then(|v| {
                    v.as_i64()
                        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
                })
            })
        };
        Self {
            cli_msg_id: pick_s(&["cliMsgId", "client_message_id"]),
            sender_id: pick_s(&["uidFrom", "fromUid", "senderId", "sender_id"])
                .or_else(|| (!sender_id.is_empty()).then(|| sender_id.to_string())),
            dest_id: pick_s(&["idTo", "toUid"])
                .map(|d| crate::protocol::wire::strip_group_prefix(&d).to_string()),
            msg_type: pick_s(&["originMsgType", "msgType"])
                .or_else(|| (!msg_type.is_empty()).then(|| msg_type.to_string())),
            st: pick_i(&["st"]),
            at: pick_i(&["at"]),
            cmd: pick_i(&["cmd"]),
            ts: pick_i(&["ts", "sendDttm"]).or((ts > 0).then_some(ts)),
        }
    }
}

fn build_ack_v2_body(
    clean_thread_id: &str,
    is_group: bool,
    last_msg_id: &str,
    imei: &str,
    meta: Option<&SeenMessageMeta>,
    include_sender_id: bool,
) -> serde_json::Value {
    let cmi = meta
        .and_then(|m| m.cli_msg_id.as_deref())
        .unwrap_or(last_msg_id);
    let si = meta
        .and_then(|m| m.sender_id.as_deref())
        .unwrap_or(clean_thread_id);
    let di = if is_group {
        clean_thread_id.to_string()
    } else if let Some(dest) = meta.and_then(|m| m.dest_id.as_deref()) {
        if dest != si {
            dest.to_string()
        } else {
            "0".to_string()
        }
    } else {
        "0".to_string()
    };
    let mt = meta
        .and_then(|m| m.msg_type.as_deref())
        .unwrap_or("chat.text");
    let st = meta.and_then(|m| m.st).unwrap_or(-1);
    let at = meta.and_then(|m| m.at).unwrap_or(-1);
    let cmd = meta.and_then(|m| m.cmd).unwrap_or(-1);
    let ts = meta.and_then(|m| m.ts).unwrap_or(-1);

    let item = serde_json::json!({
        "cmi": cmi,
        "gmi": last_msg_id,
        "si": si,
        "di": di,
        "mt": mt,
        "st": st,
        "at": at,
        "cmd": cmd,
        "ts": ts,
    });
    let msg_infos = if is_group {
        serde_json::json!({
            "data": [item],
            "grid": clean_thread_id,
        })
    } else if include_sender_id {
        serde_json::json!({
            "data": [item],
            "senderId": clean_thread_id,
        })
    } else {
        serde_json::json!({
            "data": [item],
        })
    };
    serde_json::json!({
        "msgInfos": msg_infos.to_string(),
        "imei": imei,
    })
}

fn build_seen_v2_body(
    clean_thread_id: &str,
    is_group: bool,
    last_msg_id: &str,
    imei: &str,
    meta: Option<&SeenMessageMeta>,
) -> serde_json::Value {
    build_ack_v2_body(clean_thread_id, is_group, last_msg_id, imei, meta, true)
}

/// Sends `/api/message/deliveredv2` or `/api/group/deliveredv2` (with v1 `/delivered` fallback); no-ops when `block_delivered` is enabled.
pub async fn send_delivered_v2_with_meta(
    s: &crate::protocol::session::Session,
    thread_id: &str,
    is_group: bool,
    last_msg_id: &str,
    meta: Option<&SeenMessageMeta>,
) -> anyhow::Result<crate::protocol::wire::ActionAck> {
    crate::protocol::wire::require_login(s)?;
    if s.privacy.block_delivered() {
        return Ok(crate::protocol::wire::ActionAck::ok());
    }
    let clean = crate::protocol::wire::strip_group_prefix(thread_id)
        .trim_start_matches('u')
        .trim();
    if clean.is_empty() || last_msg_id.trim().is_empty() {
        return Ok(crate::protocol::wire::ActionAck::ok());
    }
    let has_full_meta = meta
        .as_ref()
        .is_some_and(|m| m.cli_msg_id.is_some() && m.sender_id.is_some());
    let spec = if is_group {
        crate::protocol::registry::group::DELIVERED_V2
    } else {
        crate::protocol::registry::message::DELIVERED_V2
    };
    let body = build_ack_v2_body(clean, is_group, last_msg_id, &s.imei, meta, false);
    let dec = s.api_post(spec, Some(&body)).await?;
    let ack = crate::protocol::wire::ActionAck::from_wire(&dec);
    if ack.is_ok() && has_full_meta {
        return Ok(ack);
    }
    let v1_spec = if is_group {
        crate::protocol::registry::group::DELIVERED
    } else {
        crate::protocol::registry::message::DELIVERED
    };
    let msg_id_val: serde_json::Value = last_msg_id
        .trim()
        .parse::<i64>()
        .map(serde_json::Value::from)
        .unwrap_or_else(|_| serde_json::Value::from(last_msg_id.trim()));
    let id_val: serde_json::Value = clean
        .parse::<i64>()
        .map(serde_json::Value::from)
        .unwrap_or_else(|_| serde_json::Value::from(clean));
    let v1_body = if is_group {
        serde_json::json!({ "msg_ids": [msg_id_val], "grid": id_val, "seen": 0 })
    } else {
        serde_json::json!({ "msg_ids": [msg_id_val], "seen": 0 })
    };
    let v1_dec = s.api_post(v1_spec, Some(&v1_body)).await?;
    Ok(crate::protocol::wire::ActionAck::from_wire(&v1_dec))
}

/// No-ops with `ActionAck::ok()` when `block_seen` is enabled in Privacy Guard.
pub async fn send_seen_v2(
    s: &crate::protocol::session::Session,
    thread_id: &str,
    is_group: bool,
    last_msg_id: &str,
) -> anyhow::Result<crate::protocol::wire::ActionAck> {
    send_seen_v2_with_meta(s, thread_id, is_group, last_msg_id, None).await
}

/// Sends `/api/message/seenv2` or `/api/group/seenv2` with full message metadata, falling back to v1 `/seen` on rejection.
pub async fn send_seen_v2_with_meta(
    s: &crate::protocol::session::Session,
    thread_id: &str,
    is_group: bool,
    last_msg_id: &str,
    meta: Option<&SeenMessageMeta>,
) -> anyhow::Result<crate::protocol::wire::ActionAck> {
    crate::protocol::wire::require_login(s)?;
    if s.privacy.block_seen() {
        return Ok(crate::protocol::wire::ActionAck::ok());
    }
    let clean = crate::protocol::wire::strip_group_prefix(thread_id)
        .trim_start_matches('u')
        .trim();
    if clean.is_empty() || last_msg_id.trim().is_empty() {
        return Ok(crate::protocol::wire::ActionAck::ok());
    }
    let has_full_meta = meta
        .as_ref()
        .is_some_and(|m| m.cli_msg_id.is_some() && m.sender_id.is_some());
    let spec = if is_group {
        crate::protocol::registry::group::SEEN_V2
    } else {
        crate::protocol::registry::message::SEEN_V2
    };
    let body = build_seen_v2_body(clean, is_group, last_msg_id, &s.imei, meta);
    let dec = s.api_post(spec, Some(&body)).await?;
    let ack = crate::protocol::wire::ActionAck::from_wire(&dec);
    if ack.is_ok() && has_full_meta {
        return Ok(ack);
    }
    let v1_spec = if is_group {
        crate::protocol::registry::group::SEEN
    } else {
        crate::protocol::registry::message::SEEN
    };
    let msg_id_val: serde_json::Value = last_msg_id
        .trim()
        .parse::<i64>()
        .map(serde_json::Value::from)
        .unwrap_or_else(|_| serde_json::Value::from(last_msg_id.trim()));
    let id_val: serde_json::Value = clean
        .parse::<i64>()
        .map(serde_json::Value::from)
        .unwrap_or_else(|_| serde_json::Value::from(clean));
    let v1_body = if is_group {
        serde_json::json!({ "msg_ids": [msg_id_val], "grid": id_val })
    } else {
        serde_json::json!({ "msg_ids": [msg_id_val], "senderId": id_val })
    };
    let v1_dec = s.api_post(v1_spec, Some(&v1_body)).await?;
    Ok(crate::protocol::wire::ActionAck::from_wire(&v1_dec))
}

pub async fn set_unread_mark(
    s: &crate::protocol::session::Session,
    thread_id: &str,
    is_group: bool,
    unread: bool,
) -> anyhow::Result<crate::protocol::wire::ActionAck> {
    crate::protocol::wire::require_login(s)?;
    let clean = crate::protocol::wire::strip_group_prefix(thread_id).trim();
    let (convs_group, convs_user) = if is_group {
        (vec![clean], Vec::<&str>::new())
    } else {
        (Vec::<&str>::new(), vec![clean])
    };
    let (spec, inner) = if unread {
        (
            crate::protocol::registry::conv::ADD_UNREAD_MARK,
            serde_json::json!({
                "convsGroup": convs_group,
                "convsUser": convs_user,
                "imei": s.imei
            }),
        )
    } else {
        (
            crate::protocol::registry::conv::REMOVE_UNREAD_MARK,
            serde_json::json!({
                "convsGroup": convs_group,
                "convsUser": convs_user,
                "convsGroupData": [],
                "convsUserData": []
            }),
        )
    };
    let outer = serde_json::json!({ "param": inner.to_string() });
    let dec = s.api_post(spec, Some(&outer)).await?;
    Ok(crate::protocol::wire::ActionAck::from_wire(&dec))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unread_zero_and_subchat_cursors_do_not_fabricate_read_points() {
        let mut threads = Vec::new();
        merge_read_points(
            &mut threads,
            &serde_json::json!({"clearUnreads":[{"idTo":"42","lastMsgId":"0","isGroup":0},{"idTo":"43","lastMsgId":"99","isGroup":1,"type":2,"sct":1}]}),
        );
        assert!(threads.is_empty());
    }

    #[tokio::test]
    async fn manual_unread_fetch_and_set_fail_over_on_404_and_decrypt() {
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
        let marks_enc = serde_json::json!({
            "error_code": 0,
            "data": crate::crypto::encode_aes(
                &key,
                r#"{"error_code":0,"data":{"convsGroup":[],"convsUser":[{"id":"42","cliMsgId":"9"}]}}"#
            ).unwrap()
        })
        .to_string();
        let ack_enc = serde_json::json!({
            "error_code": 0,
            "data": crate::crypto::encode_aes(&key, r#"{"error_code":0,"data":{}}"#).unwrap()
        })
        .to_string();

        let (bad_host, bad_h) = spawn(vec![(404, "missing".into())]);
        let (good_host, good_h) = spawn(vec![(200, marks_enc), (200, ack_enc)]);

        let mut s = crate::session::Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        s.login = Some(crate::session::LoginInfo::default());
        s.secret_key = Some(key);
        s.domains.skip_builtin_candidates = true;
        s.domains.convers_api = bad_host;
        s.domains
            .service_map_candidates
            .insert("conversation".into(), vec![good_host]);

        let marks = fetch_manual_unread_marks(&s).await.unwrap();
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].thread_id, "42");
        assert!(set_unread_mark(&s, "42", false, true)
            .await
            .unwrap()
            .is_ok());

        let _ = bad_h.join().unwrap();
        assert_eq!(good_h.join().unwrap().len(), 2);
    }

    #[test]
    fn merge_read_points_type_1_advances_last_seen_react_id_without_changing_message_seen() {
        let mut threads = vec![Thread {
            id: "1001".into(),
            is_group: false,
            unread: crate::protocol::messaging::unread::UnreadState {
                last_seen_id: Some("500".into()),
                last_seen_react_id: Some("100".into()),
                unread_reaction: Some(crate::protocol::messaging::unread::UnreadReactionState {
                    msg_id: "499".into(),
                    client_msg_id: String::new(),
                    reaction_id: "150".into(),
                    react_icon: "/-heart".into(),
                    sender_name: Some("An".into()),
                }),
                ..Default::default()
            },
            ..Default::default()
        }];
        let payload = serde_json::json!({
            "clearUnreads": [{
                "idTo": "1001",
                "lastMsgId": "150",
                "isGroup": false,
                "type": 1
            }]
        });
        merge_read_points(&mut threads, &payload);
        assert_eq!(threads[0].unread.last_seen_id.as_deref(), Some("500"));
        assert_eq!(threads[0].unread.last_seen_react_id.as_deref(), Some("150"));
        assert!(threads[0].unread.unread_reaction.is_none());
    }

    #[test]
    fn merge_reaction_read_points_never_mutates_message_last_seen_id_even_without_type() {
        let mut threads = vec![Thread {
            id: "1001".into(),
            is_group: false,
            unread: crate::protocol::messaging::unread::UnreadState {
                last_seen_id: Some("500".into()),
                last_seen_react_id: Some("100".into()),
                unread_reaction: Some(crate::protocol::messaging::unread::UnreadReactionState {
                    msg_id: "499".into(),
                    client_msg_id: String::new(),
                    reaction_id: "150".into(),
                    react_icon: "/-heart".into(),
                    sender_name: Some("An".into()),
                }),
                ..Default::default()
            },
            ..Default::default()
        }];
        let payload = serde_json::json!({
            "clearUnreads": [{
                "idTo": "1001",
                "lastMsgId": "200",
                "isGroup": false
            }]
        });
        merge_reaction_read_points(&mut threads, &payload);
        assert_eq!(threads[0].unread.last_seen_id.as_deref(), Some("500"));
        assert_eq!(threads[0].unread.last_seen_react_id.as_deref(), Some("200"));
        assert!(threads[0].unread.unread_reaction.is_none());
    }

    #[test]
    fn build_seen_v2_body_includes_zalo_msg_infos_fields() {
        let meta = SeenMessageMeta::from_stored(
            "chat.text",
            "2001",
            1796610000,
            r#"{"cliMsgId":"9001","uidFrom":"2001","idTo":"9999","msgType":"chat.text","st":0,"at":0,"cmd":501,"ts":1796610000}"#,
        );
        let dm = build_seen_v2_body("2001", false, "5001", "imei-1", Some(&meta));
        let dm_infos: serde_json::Value =
            serde_json::from_str(dm["msgInfos"].as_str().unwrap()).unwrap();
        assert_eq!(dm_infos["senderId"], "2001");
        assert_eq!(dm_infos["data"][0]["cmi"], "9001");
        assert_eq!(dm_infos["data"][0]["gmi"], "5001");
        assert_eq!(dm_infos["data"][0]["si"], "2001");
        assert_eq!(dm_infos["data"][0]["di"], "9999");
        assert_eq!(dm_infos["data"][0]["cmd"], 501);

        let grp = build_seen_v2_body("888", true, "5002", "imei-1", Some(&meta));
        let grp_infos: serde_json::Value =
            serde_json::from_str(grp["msgInfos"].as_str().unwrap()).unwrap();
        assert_eq!(grp_infos["grid"], "888");
        assert_eq!(grp_infos["data"][0]["di"], "888");
    }
}
