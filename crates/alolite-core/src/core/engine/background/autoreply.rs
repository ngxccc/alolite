//! Auto-reply rule dispatch and bounded deduplication cache.

use super::super::CoreEngine;
use crate::core::autoreply::match_autoreply_rule;
use crate::core::events::CoreEvent;
use alolite_protocol::messaging::send::{
    send_group_message_with_client_id, send_message_with_client_id,
};
use alolite_protocol::messaging::Thread;
use alolite_protocol::session::Session;
use alolite_protocol::wire::next_client_message_id;

impl CoreEngine {
    pub(in crate::core::engine) fn clear_autoreply_seen(&self) {
        self.autoreply_seen
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    pub(in crate::core::engine) async fn dispatch_autoreplies(
        &self,
        s: &Session,
        threads: &[Thread],
    ) {
        let rules = self.autoreply_rules();
        if !rules.iter().any(|r| r.enabled) {
            return;
        }
        let self_uin = s.login.as_ref().map(|l| l.uin.as_str()).unwrap_or_default();
        let send2me_id = s
            .login
            .as_ref()
            .map(|l| l.send2me_id.as_str())
            .unwrap_or_default();
        for t in threads {
            if (!self_uin.is_empty() && t.id == self_uin)
                || (!send2me_id.is_empty() && t.id == send2me_id)
            {
                continue;
            }
            for m in &t.messages {
                if m.is_outgoing {
                    continue;
                }
                if !self_uin.is_empty() && m.sender_id.as_deref().is_some_and(|sid| sid == self_uin)
                {
                    continue;
                }
                if let Some(matched) = match_autoreply_rule(&rules, &m.text, t.is_group) {
                    let keys = autoreply_dedup_keys(&t.id, m);
                    let now_ms = alolite_common::clock::now_ms() as i64;
                    let claimed = self
                        .autoreply_seen
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .claim_live_for_thread(&t.id, &keys, m.ts, now_ms);
                    if !claimed {
                        continue;
                    }
                    let reply_text = matched.reply_text;
                    let client_id = next_client_message_id();
                    let res = if t.is_group {
                        send_group_message_with_client_id(s, &t.id, &reply_text, client_id).await
                    } else {
                        send_message_with_client_id(s, &t.id, &reply_text, client_id).await
                    };
                    match res {
                        Ok(receipt) if receipt.is_ok() => {
                            self.emit(CoreEvent::MessageSent {
                                client_message_id: client_id.to_string(),
                                thread_id: t.id.clone(),
                                text: reply_text,
                                msg_id: receipt.msg_id,
                            });
                        }
                        Ok(receipt) => {
                            alolite_common::logger::log_error(
                                "autoreply",
                                &format!(
                                    "send failed for thread={} code={} msg={}",
                                    t.id,
                                    receipt.error_code.unwrap_or(-1),
                                    receipt.error_message.as_deref().unwrap_or("")
                                ),
                            );
                        }
                        Err(err) => {
                            alolite_common::logger::log_error(
                                "autoreply",
                                &format!("send failed for thread={}: {err}", t.id),
                            );
                        }
                    }
                }
            }
        }
    }
}

const AUTOREPLY_SEEN_CAPACITY: usize = 1024;
const AUTOREPLY_THREAD_COOLDOWN_MS: i64 = 10_000;

#[derive(Debug)]
pub(in crate::core::engine) struct AutoreplySeenCache {
    capacity: usize,
    started_at_ms: i64,
    set: std::collections::HashSet<String>,
    order: std::collections::VecDeque<String>,
    thread_last_reply_ms: std::collections::HashMap<String, i64>,
}

impl Default for AutoreplySeenCache {
    fn default() -> Self {
        Self::with_capacity_and_start(
            AUTOREPLY_SEEN_CAPACITY,
            alolite_common::clock::now_ms() as i64,
        )
    }
}

impl AutoreplySeenCache {
    pub(super) fn with_capacity_and_start(capacity: usize, started_at_ms: i64) -> Self {
        Self {
            capacity: capacity.max(1),
            started_at_ms,
            set: std::collections::HashSet::new(),
            order: std::collections::VecDeque::new(),
            thread_last_reply_ms: std::collections::HashMap::new(),
        }
    }

    pub(super) fn clear(&mut self) {
        self.started_at_ms = alolite_common::clock::now_ms() as i64;
        self.set.clear();
        self.order.clear();
        self.thread_last_reply_ms.clear();
    }

    /// Atomically rejects pre-startup/historical messages and duplicates, recording all keys when live.
    /// Returns `true` only when the caller should send the auto-reply.
    #[cfg(test)]
    pub(super) fn claim_live(&mut self, keys: &[String], msg_ts: i64) -> bool {
        let ts_ms = alolite_common::clock::normalize_ts_ms(msg_ts);
        if ts_ms <= 0 || ts_ms < self.started_at_ms {
            return false;
        }
        self.claim(keys)
    }

    /// Atomically enforces startup cutoff, per-thread cooldown, and deduplication.
    pub(super) fn claim_live_for_thread(
        &mut self,
        thread_id: &str,
        keys: &[String],
        msg_ts: i64,
        now_ms: i64,
    ) -> bool {
        let ts_ms = alolite_common::clock::normalize_ts_ms(msg_ts);
        if ts_ms <= 0 || ts_ms < self.started_at_ms {
            return false;
        }
        if let Some(&last_ms) = self.thread_last_reply_ms.get(thread_id) {
            if now_ms.saturating_sub(last_ms) < AUTOREPLY_THREAD_COOLDOWN_MS {
                return false;
            }
        }
        if !self.claim(keys) {
            return false;
        }
        if self.thread_last_reply_ms.len() >= self.capacity {
            self.thread_last_reply_ms
                .retain(|_, &mut last| now_ms.saturating_sub(last) < AUTOREPLY_THREAD_COOLDOWN_MS);
        }
        self.thread_last_reply_ms
            .insert(thread_id.to_string(), now_ms);
        true
    }

    pub(super) fn claim(&mut self, keys: &[String]) -> bool {
        if keys.is_empty() {
            return false;
        }
        let already_seen = keys.iter().any(|k| self.set.contains(k));
        for key in keys {
            if self.set.insert(key.clone()) {
                self.order.push_back(key.clone());
            }
        }
        while self.order.len() > self.capacity {
            if let Some(evicted) = self.order.pop_front() {
                self.set.remove(&evicted);
            }
        }
        !already_seen
    }
}

fn wire_id_as_string(val: Option<&serde_json::Value>) -> Option<String> {
    match val? {
        serde_json::Value::String(s) => {
            let trimmed = s.trim();
            (!trimmed.is_empty() && trimmed != "0").then(|| trimmed.to_string())
        }
        serde_json::Value::Number(n) => {
            let s = n.to_string();
            (s != "0").then_some(s)
        }
        _ => None,
    }
}

fn autoreply_dedup_keys(
    thread_id: &str,
    msg: &alolite_protocol::messaging::ChatMessage,
) -> Vec<String> {
    let mut keys = Vec::with_capacity(3);
    let primary_id = msg.id.trim();
    if !primary_id.is_empty() && primary_id != "0" {
        keys.push(format!("{thread_id}:id:{primary_id}"));
    }
    if let Some(server_id) = wire_id_as_string(msg.wire_ref.server_id.as_ref()) {
        let key = format!("{thread_id}:id:{server_id}");
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    if let Some(client_id) = wire_id_as_string(msg.wire_ref.client_id.as_ref()) {
        let key = format!("{thread_id}:cid:{client_id}");
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    if keys.is_empty() {
        keys.push(format!(
            "{thread_id}:ts:{}:{}:{}",
            msg.ts,
            msg.sender_id.as_deref().unwrap_or(""),
            msg.text
        ));
    }
    keys
}

#[cfg(test)]
mod autoreply_dedup_tests {
    use super::*;
    use alolite_protocol::messaging::{ChatMessage, WireMessageRef};
    use serde_json::json;

    #[test]
    fn dedup_rejects_duplicate_ws_and_poll_delivery() {
        let mut cache = AutoreplySeenCache::default();
        let ws_msg = ChatMessage {
            id: "msg-100".into(),
            text: "/ping".into(),
            ts: 1_700_000_000_000,
            wire_ref: WireMessageRef {
                server_id: Some(json!("msg-100")),
                client_id: Some(json!("cli-999")),
                ..Default::default()
            },
            ..Default::default()
        };
        let poll_msg = ChatMessage {
            id: "msg-100".into(),
            text: "/ping".into(),
            ts: 1_700_000_000_000,
            wire_ref: WireMessageRef {
                server_id: Some(json!("msg-100")),
                client_id: None,
                ..Default::default()
            },
            ..Default::default()
        };
        let cli_only_msg = ChatMessage {
            id: String::new(),
            text: "/ping".into(),
            ts: 1_700_000_000_000,
            wire_ref: WireMessageRef {
                server_id: None,
                client_id: Some(json!("cli-999")),
                ..Default::default()
            },
            ..Default::default()
        };

        assert!(cache.claim(&autoreply_dedup_keys("t1", &ws_msg)));
        assert!(!cache.claim(&autoreply_dedup_keys("t1", &poll_msg)));
        assert!(!cache.claim(&autoreply_dedup_keys("t1", &cli_only_msg)));
        // Same message id in a different thread is distinct.
        assert!(cache.claim(&autoreply_dedup_keys("t2", &poll_msg)));

        // Partial key match must still record newly observed alias keys for later deliveries.
        let mut alias_cache = AutoreplySeenCache::default();
        assert!(alias_cache.claim(&autoreply_dedup_keys("t3", &cli_only_msg)));
        assert!(!alias_cache.claim(&autoreply_dedup_keys("t3", &ws_msg)));
        assert!(!alias_cache.claim(&autoreply_dedup_keys("t3", &poll_msg)));
    }

    #[test]
    fn dedup_evicts_oldest_entries_when_over_capacity_and_clears_on_reset() {
        let mut cache = AutoreplySeenCache::with_capacity_and_start(2, 1_700_000_000_000);
        assert!(cache.claim(&["t1:id:1".into()]));
        assert!(cache.claim(&["t1:id:2".into()]));
        assert!(cache.claim(&["t1:id:3".into()]));
        // Entry 1 was evicted, entry 3 remains seen.
        assert!(!cache.claim(&["t1:id:3".into()]));
        assert!(cache.claim(&["t1:id:1".into()]));
        cache.clear();
        assert!(cache.claim(&["t1:id:1".into()]));
    }

    #[test]
    fn dedup_skips_pre_startup_and_missing_ts_messages_on_reopen() {
        let started_at_ms = 1_700_000_100_000;
        let mut cache = AutoreplySeenCache::with_capacity_and_start(16, started_at_ms);
        // Old message replayed after app restart must not trigger auto-reply again.
        assert!(!cache.claim_live(&["t1:id:old-ms".into()], started_at_ms - 1));
        assert!(!cache.claim_live(&["t1:id:old-sec".into()], 1_700_000_050));
        assert!(!cache.claim_live(&["t1:id:zero".into()], 0));
        // Live message arriving at or after startup triggers once, then deduplicates.
        assert!(cache.claim_live(&["t1:id:live".into()], started_at_ms));
        assert!(!cache.claim_live(&["t1:id:live".into()], started_at_ms));
    }

    #[test]
    fn autoreply_per_thread_cooldown_throttles_bursts_per_thread() {
        let started_at_ms = 1_700_000_100_000;
        let mut cache = AutoreplySeenCache::with_capacity_and_start(16, started_at_ms);

        assert!(cache.claim_live_for_thread(
            "t1",
            &["t1:id:m1".into()],
            started_at_ms,
            started_at_ms,
        ));
        // Second distinct message in the same thread within 10s cooldown is throttled.
        assert!(!cache.claim_live_for_thread(
            "t1",
            &["t1:id:m2".into()],
            started_at_ms + 2_000,
            started_at_ms + 2_000,
        ));
        // Different thread is independent and allowed immediately.
        assert!(cache.claim_live_for_thread(
            "t2",
            &["t2:id:m1".into()],
            started_at_ms + 2_000,
            started_at_ms + 2_000,
        ));
        // Once the 10s cooldown elapses, the original thread can auto-reply again.
        assert!(cache.claim_live_for_thread(
            "t1",
            &["t1:id:m3".into()],
            started_at_ms + AUTOREPLY_THREAD_COOLDOWN_MS,
            started_at_ms + AUTOREPLY_THREAD_COOLDOWN_MS,
        ));
    }
}
