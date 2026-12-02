//! Fast-first-paint JSON snapshot cache (`threads_cache.json` and `accounts/{uin}_threads.json`).
//!
//! Keeps local disk I/O inside `src/storage/` so `src/protocol/` remains pure protocol & wire logic.

use std::sync::Mutex;

use crate::protocol::messaging::threads::{deduplicate_threads, Thread};
use crate::storage::models::MessageStore;

// Serializes read-modify-write cycles on `threads_cache.json` / `accounts/{uin}_threads.json`
// across concurrent `spawn_blocking` tasks without holding locks across `.await`.
static CACHE_LOCK: Mutex<()> = Mutex::new(());

fn active_uin_from_session() -> Option<String> {
    if let Ok(text) = std::fs::read_to_string("session.json") {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(uin) = val
                .pointer("/login/uin")
                .and_then(serde_json::Value::as_str)
            {
                if !uin.is_empty() {
                    return Some(uin.to_string());
                }
            }
        }
    }
    None
}

/// Load locally cached conversations and message history scoped to the active account.
pub fn load_threads_cache() -> Vec<Thread> {
    let _guard = CACHE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    load_threads_cache_unlocked()
}

fn load_threads_cache_unlocked() -> Vec<Thread> {
    if let Some(uin) = active_uin_from_session() {
        let acc_path = format!("accounts/{uin}_threads.json");
        if let Ok(text) = std::fs::read_to_string(&acc_path) {
            if let Ok(mut threads) = serde_json::from_str::<Vec<Thread>>(&text) {
                deduplicate_threads(&mut threads, None);
                return threads;
            }
        }
        // When an active account UIN is known, never fall back to global `threads_cache.json`
        // to prevent cross-account unread badge or thread leakage.
        return Vec::new();
    }
    if std::path::Path::new("session.json").exists() {
        if let Ok(text) = std::fs::read_to_string("threads_cache.json") {
            if let Ok(mut threads) = serde_json::from_str::<Vec<Thread>>(&text) {
                deduplicate_threads(&mut threads, None);
                return threads;
            }
        }
    }
    Vec::new()
}

/// Update `unread` state for `thread_id` in the active account's fast-paint cache.
pub fn update_cached_thread_unread(
    thread_id: &str,
    last_msg_id: Option<&str>,
    marked_unread: Option<bool>,
) {
    if thread_id.is_empty() {
        return;
    }
    let _guard = CACHE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut threads = load_threads_cache_unlocked();
    if let Some(t) = threads.iter_mut().find(|t| t.id == thread_id) {
        if let Some(msg_id) = last_msg_id {
            if !msg_id.is_empty() {
                t.unread.advance_seen(msg_id);
            }
            t.unread.unread_ids.clear();
            t.unread.mention_ids.clear();
        }
        if let Some(mu) = marked_unread {
            t.unread.marked_unread = mu;
        }
        save_threads_cache_unlocked(&threads);
    }
}

/// Update `presentation` (`pinned`, `muted`, `hidden`) and `unread` mute fields for `thread_id`
/// in the active account's fast-paint cache (`threads_cache.json`).
pub fn update_cached_thread_presentation(
    thread_id: &str,
    is_group: bool,
    pinned: Option<bool>,
    muted: Option<(bool, Option<i64>)>,
    hidden: Option<bool>,
) {
    if thread_id.is_empty() {
        return;
    }
    let clean = crate::protocol::wire::strip_group_prefix(thread_id).trim();
    let _guard = CACHE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut threads = load_threads_cache_unlocked();
    let mut changed = false;
    for t in threads.iter_mut() {
        let matches = t.id == thread_id
            || (is_group
                && t.is_group
                && crate::protocol::wire::strip_group_prefix(&t.id).trim() == clean);
        if !matches {
            continue;
        }
        if let Some(p) = pinned {
            t.presentation.pinned = p;
        }
        if let Some((m, until)) = muted {
            t.presentation.muted = m;
            t.unread.muted = m;
            t.unread.muted_until = until;
        }
        if let Some(h) = hidden {
            t.presentation.hidden = h;
        }
        changed = true;
    }
    if changed {
        save_threads_cache_unlocked(&threads);
    }
}

fn normalize_ts_ms(ts: i64) -> i64 {
    if ts > 0 && ts < 10_000_000_000 {
        ts.saturating_mul(1000)
    } else {
        ts
    }
}

fn sync_thread_summary_from_newest(thread: &mut Thread) {
    let Some(newest) = thread.messages.last() else {
        return;
    };
    if !newest.text.is_empty() {
        thread.preview = newest.text.replace('\n', " ");
    }
    if !newest.time.is_empty() {
        thread.time = newest.time.clone();
    }
    if normalize_ts_ms(newest.ts) >= normalize_ts_ms(thread.presentation.last_message_ts) {
        thread.presentation.last_message_ts = newest.ts;
        if !newest.id.is_empty() {
            thread.presentation.last_message_id = newest.id.clone();
        }
        if !newest.sender.is_empty() {
            thread.presentation.last_sender = newest.sender.clone();
        }
        thread.presentation.last_outgoing = newest.is_outgoing;
    }
}

/// Merge delta `updates` into an in-memory thread list without clobbering newer previews or times.
pub(crate) fn merge_thread_updates_in_memory(threads: &mut Vec<Thread>, updates: &[Thread]) {
    for inc in updates {
        if inc.id.is_empty() || inc.id == "0" {
            continue;
        }
        if let Some(existing) = threads.iter_mut().find(|t| t.id == inc.id) {
            if !inc.name.is_empty() {
                existing.name = inc.name.clone();
            }
            if inc.avatar.is_some() {
                existing.avatar = inc.avatar.clone();
            }
            if inc.presentation.member_count.is_some() {
                existing.presentation.member_count = inc.presentation.member_count;
            }
            if !inc.presentation.members.is_empty() {
                existing.presentation.members = inc.presentation.members.clone();
            }
            existing.is_group = existing.is_group || inc.is_group;
            crate::storage::threads::merge_unread_monotonic(&mut existing.unread, &inc.unread);
            for m in &inc.messages {
                if !existing
                    .messages
                    .iter()
                    .any(|em| !m.id.is_empty() && em.id == m.id)
                {
                    existing.messages.push(m.clone());
                }
            }
            if existing.messages.is_empty() {
                if !inc.preview.is_empty() {
                    existing.preview = inc.preview.clone();
                }
                if !inc.time.is_empty() {
                    existing.time = inc.time.clone();
                }
            } else {
                existing.messages.sort_by_key(|m| normalize_ts_ms(m.ts));
                sync_thread_summary_from_newest(existing);
            }
        } else {
            let mut cloned = inc.clone();
            if !cloned.messages.is_empty() {
                cloned.messages.sort_by_key(|m| normalize_ts_ms(m.ts));
                sync_thread_summary_from_newest(&mut cloned);
            }
            threads.push(cloned);
        }
    }
}

/// Merge delta `updates` into the active account's fast-paint cache without wiping other threads.
pub fn merge_threads_into_cache(updates: &[Thread]) {
    if updates.is_empty() {
        return;
    }
    let _guard = CACHE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut threads = load_threads_cache_unlocked();
    merge_thread_updates_in_memory(&mut threads, updates);
    save_threads_cache_unlocked(&threads);
}

/// Persist a slim snapshot (`PRELOAD_MSGS` newest messages per thread) for instant UI startup.
pub fn save_threads_cache(threads: &[Thread]) {
    let _guard = CACHE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    save_threads_cache_unlocked(threads);
}

fn save_threads_cache_unlocked(threads: &[Thread]) {
    let keep = MessageStore::PRELOAD_MSGS;
    let slim: Vec<Thread> = threads
        .iter()
        .map(|t| Thread {
            presentation: t.presentation.clone(),
            unread: t.unread.clone(),
            id: t.id.clone(),
            name: t.name.clone(),
            preview: t.preview.clone(),
            time: t.time.clone(),
            avatar: t.avatar.clone(),
            is_group: t.is_group,
            messages: t.messages[t.messages.len().saturating_sub(keep)..].to_vec(),
            pinned_messages: t.pinned_messages.clone(),
        })
        .collect();
    if let Ok(text) = serde_json::to_string(&slim) {
        let _ = std::fs::write("threads_cache.json", &text);
        if let Some(uin) = active_uin_from_session() {
            let _ = std::fs::create_dir_all("accounts");
            let _ = std::fs::write(format!("accounts/{uin}_threads.json"), text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::messaging::threads::ChatMessage;

    #[test]
    fn merge_thread_updates_preserves_newest_preview_and_time_when_older_batch_arrives() {
        let mut threads = vec![Thread {
            id: "grp-1".into(),
            name: "Group 1".into(),
            preview: "[Hình ảnh]".into(),
            time: "22:33".into(),
            is_group: true,
            messages: vec![ChatMessage {
                id: "8551018856434".into(),
                sender: "Tôi".into(),
                text: "[Hình ảnh]".into(),
                time: "22:33".into(),
                is_outgoing: true,
                ts: 1_796_139_231_165,
                link_src: Some("Hình ảnh Zalo".into()),
                ..Default::default()
            }],
            ..Default::default()
        }];
        threads[0].presentation.last_message_ts = 1_796_139_231_165;
        threads[0].presentation.last_outgoing = true;

        let older_batch = vec![Thread {
            id: "grp-1".into(),
            name: "Group 1".into(),
            preview: "@User old msg".into(),
            time: "23:24".into(),
            is_group: true,
            messages: vec![ChatMessage {
                id: "8504410877945".into(),
                sender: "User".into(),
                text: "@User old msg".into(),
                time: "23:24".into(),
                is_outgoing: false,
                ts: 1_795_019_063_228,
                ..Default::default()
            }],
            ..Default::default()
        }];

        merge_thread_updates_in_memory(&mut threads, &older_batch);

        assert_eq!(threads[0].preview, "[Hình ảnh]");
        assert_eq!(threads[0].time, "22:33");
        assert!(threads[0].presentation.last_outgoing);
        assert_eq!(
            threads[0].messages.last().map(|m| m.id.as_str()),
            Some("8551018856434")
        );
    }
}
