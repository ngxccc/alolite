use std::sync::Mutex;

use crate::common::data_dir::AppPaths;
use crate::protocol::messaging::threads::{deduplicate_threads, Thread};
use crate::storage::models::MessageStore;

// Serializes read-modify-write cycles on `threads_cache.json` / `accounts/{uin}_threads.json`
// across concurrent `spawn_blocking` tasks without holding locks across `.await`.
static CACHE_LOCK: Mutex<()> = Mutex::new(());

pub fn load_threads_cache(paths: &AppPaths, active_uin: &str) -> Vec<Thread> {
    let _guard = CACHE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    load_threads_cache_unlocked(paths, active_uin)
}

fn load_threads_cache_unlocked(paths: &AppPaths, active_uin: &str) -> Vec<Thread> {
    if !active_uin.is_empty() {
        let acc_path = paths.account_threads_cache_file(active_uin);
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
    if paths.session_file().exists() {
        if let Ok(text) = std::fs::read_to_string(paths.threads_cache_file()) {
            if let Ok(mut threads) = serde_json::from_str::<Vec<Thread>>(&text) {
                deduplicate_threads(&mut threads, None);
                return threads;
            }
        }
    }
    Vec::new()
}

pub fn update_cached_thread_unread(
    paths: &AppPaths,
    active_uin: &str,
    thread_id: &str,
    last_msg_id: Option<&str>,
    marked_unread: Option<bool>,
) {
    if thread_id.is_empty() {
        return;
    }
    let _guard = CACHE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut threads = load_threads_cache_unlocked(paths, active_uin);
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
        save_threads_cache_unlocked(paths, active_uin, &threads);
    }
}

pub fn update_cached_thread_presentation(
    paths: &AppPaths,
    active_uin: &str,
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
    let mut threads = load_threads_cache_unlocked(paths, active_uin);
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
        save_threads_cache_unlocked(paths, active_uin, &threads);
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

pub(crate) fn merge_thread_updates_in_memory(threads: &mut Vec<Thread>, updates: &[Thread]) {
    for inc in updates {
        if inc.id.is_empty() || inc.id == "0" {
            continue;
        }
        if let Some(existing) = threads.iter_mut().find(|t| t.id == inc.id) {
            if !inc.name.is_empty()
                && (!crate::protocol::messaging::threads::is_generic_thread_name(&inc.name)
                    || crate::protocol::messaging::threads::is_generic_thread_name(&existing.name))
            {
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

pub fn merge_threads_into_cache(paths: &AppPaths, active_uin: &str, updates: &[Thread]) {
    if updates.is_empty() {
        return;
    }
    let _guard = CACHE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut threads = load_threads_cache_unlocked(paths, active_uin);
    merge_thread_updates_in_memory(&mut threads, updates);
    save_threads_cache_unlocked(paths, active_uin, &threads);
}

pub fn remove_cached_thread(paths: &AppPaths, active_uin: &str, aliases: &[String]) {
    if aliases.is_empty() {
        return;
    }
    let _guard = CACHE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut threads = load_threads_cache_unlocked(paths, active_uin);
    let before = threads.len();
    threads.retain(|t| !aliases.iter().any(|alias| alias == &t.id));
    if threads.len() != before {
        save_threads_cache_unlocked(paths, active_uin, &threads);
    }
}

pub(crate) fn rebuild_thread_summary_after_removal(thread: &mut Thread) {
    thread.messages.sort_by_key(|m| normalize_ts_ms(m.ts));
    if let Some(newest) = thread.messages.last() {
        thread.preview = newest.text.replace('\n', " ");
        thread.time = newest.time.clone();
        thread.presentation.last_message_ts = newest.ts;
        thread.presentation.last_message_id = newest.id.clone();
        thread.presentation.last_sender = newest.sender.clone();
        thread.presentation.last_outgoing = newest.is_outgoing;
    } else {
        thread.preview.clear();
        thread.time.clear();
        thread.presentation.last_message_ts = 0;
        thread.presentation.last_message_id.clear();
        thread.presentation.last_sender.clear();
        thread.presentation.last_outgoing = false;
    }
}

pub(crate) fn strip_message_from_thread(t: &mut Thread, msg_id: &str, ts: i64) -> bool {
    let before = t.messages.len();
    if !msg_id.is_empty() {
        t.messages.retain(|m| m.id != msg_id);
    }
    if t.messages.len() == before && ts > 0 {
        t.messages
            .retain(|m| !(m.ts == ts && (msg_id.is_empty() || m.id.is_empty())));
    }
    let msg_removed = t.messages.len() != before;

    let mut unread_changed = false;
    if !msg_id.is_empty() {
        let u_before = t.unread.unread_ids.len();
        t.unread.unread_ids.retain(|id| id != msg_id);
        let m_before = t.unread.mention_ids.len();
        t.unread.mention_ids.retain(|id| id != msg_id);
        unread_changed =
            t.unread.unread_ids.len() != u_before || t.unread.mention_ids.len() != m_before;
    }

    let summary_stale = (!msg_id.is_empty() && t.presentation.last_message_id == msg_id)
        || (msg_removed
            && (t.messages.is_empty()
                || t.messages
                    .last()
                    .map(|m| {
                        m.id != t.presentation.last_message_id
                            || m.ts != t.presentation.last_message_ts
                    })
                    .unwrap_or(true)));
    if summary_stale {
        rebuild_thread_summary_after_removal(t);
    }

    msg_removed || unread_changed || summary_stale
}

pub fn remove_cached_message(
    paths: &AppPaths,
    active_uin: &str,
    aliases: &[String],
    msg_id: &str,
    ts: i64,
) {
    if aliases.is_empty() || (msg_id.is_empty() && ts <= 0) {
        return;
    }
    let _guard = CACHE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut threads = load_threads_cache_unlocked(paths, active_uin);
    let mut changed = false;
    for t in threads.iter_mut() {
        if !aliases.iter().any(|alias| alias == &t.id) {
            continue;
        }
        if strip_message_from_thread(t, msg_id, ts) {
            changed = true;
        }
    }
    if changed {
        save_threads_cache_unlocked(paths, active_uin, &threads);
    }
}

pub fn save_threads_cache(paths: &AppPaths, active_uin: &str, threads: &[Thread]) {
    let _guard = CACHE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    save_threads_cache_unlocked(paths, active_uin, threads);
}

fn save_threads_cache_unlocked(paths: &AppPaths, active_uin: &str, threads: &[Thread]) {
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
        if !active_uin.is_empty() {
            let dest = paths.account_threads_cache_file(active_uin);
            if crate::common::data_dir::ensure_parent_dir(&dest).is_ok() {
                if let Err(err) =
                    crate::common::data_dir::write_private_atomic(&dest, text.as_bytes())
                {
                    crate::logger::log_error(
                        "storage::thread_cache",
                        &format!("write_private_atomic: {err}"),
                    );
                }
            }
        } else {
            let dest = paths.threads_cache_file();
            if crate::common::data_dir::ensure_parent_dir(&dest).is_ok() {
                if let Err(err) =
                    crate::common::data_dir::write_private_atomic(&dest, text.as_bytes())
                {
                    crate::logger::log_error(
                        "storage::thread_cache",
                        &format!("write_private_atomic: {err}"),
                    );
                }
            }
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

    #[test]
    fn thread_cache_isolates_by_explicit_active_uin_without_session_file() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "alolite-thread-cache-test-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let paths = AppPaths::new(&root);

        save_threads_cache(
            &paths,
            "111",
            &[Thread {
                id: "t-111".into(),
                name: "Account 111".into(),
                ..Default::default()
            }],
        );
        save_threads_cache(
            &paths,
            "222",
            &[Thread {
                id: "t-222".into(),
                name: "Account 222".into(),
                ..Default::default()
            }],
        );

        let loaded_111 = load_threads_cache(&paths, "111");
        let loaded_222 = load_threads_cache(&paths, "222");
        assert_eq!(loaded_111.len(), 1);
        assert_eq!(loaded_111[0].id, "t-111");
        assert_eq!(loaded_222.len(), 1);
        assert_eq!(loaded_222[0].id, "t-222");
        // Without a live `session.json`, empty active_uin must not leak global cache.
        assert!(load_threads_cache(&paths, "").is_empty());

        update_cached_thread_unread(&paths, "111", "t-111", Some("500"), Some(true));
        let updated_111 = load_threads_cache(&paths, "111");
        assert!(updated_111[0].unread.marked_unread);
        assert_eq!(updated_111[0].unread.last_seen_id.as_deref(), Some("500"));

        drop(std::fs::remove_dir_all(&root));
    }

    #[test]
    fn merge_thread_updates_preserves_resolved_name_over_generic_name() {
        let mut threads = vec![Thread {
            id: "10001".into(),
            name: "Alice".into(),
            ..Default::default()
        }];
        let stale_update = vec![Thread {
            id: "10001".into(),
            name: "Người dùng 10001".into(),
            ..Default::default()
        }];

        merge_thread_updates_in_memory(&mut threads, &stale_update);

        assert_eq!(threads[0].name, "Alice");
    }

    #[test]
    fn save_threads_cache_with_active_uin_does_not_write_global_threads_cache() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        save_threads_cache(
            &paths,
            "111",
            &[Thread {
                id: "t-111".into(),
                name: "Account 111".into(),
                ..Default::default()
            }],
        );
        assert!(paths.account_threads_cache_file("111").exists());
        assert!(!paths.threads_cache_file().exists());
    }

    #[test]
    fn remove_cached_thread_drops_matching_aliases_and_preserves_siblings() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        save_threads_cache(
            &paths,
            "111",
            &[
                Thread {
                    id: "g42".into(),
                    name: "Group 42".into(),
                    is_group: true,
                    ..Default::default()
                },
                Thread {
                    id: "u99".into(),
                    name: "Keep".into(),
                    ..Default::default()
                },
            ],
        );

        remove_cached_thread(
            &paths,
            "111",
            &["42".into(), "g42".into(), "group_42".into()],
        );

        let remaining = load_threads_cache(&paths, "111");
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, "u99");
    }

    #[test]
    fn remove_cached_message_updates_summary_unread_and_clears_when_empty() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        let mut thread = Thread {
            id: "g42".into(),
            name: "Group 42".into(),
            is_group: true,
            preview: "Newest msg".into(),
            time: "10:05".into(),
            messages: vec![
                ChatMessage {
                    id: "m1".into(),
                    sender: "Alice".into(),
                    text: "Older msg".into(),
                    time: "10:00".into(),
                    ts: 1_700_000_000_000,
                    is_outgoing: false,
                    ..Default::default()
                },
                ChatMessage {
                    id: "m2".into(),
                    sender: "Bob".into(),
                    text: "Newest msg".into(),
                    time: "10:05".into(),
                    ts: 1_700_000_300_000,
                    is_outgoing: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        thread.presentation.last_message_ts = 1_700_000_300_000;
        thread.presentation.last_message_id = "m2".into();
        thread.presentation.last_sender = "Bob".into();
        thread.presentation.last_outgoing = true;
        thread.unread.unread_ids.insert("m2".into());
        thread.unread.mention_ids.insert("m2".into());

        save_threads_cache(&paths, "111", &[thread]);

        remove_cached_message(
            &paths,
            "111",
            &["42".into(), "g42".into(), "group_42".into()],
            "m2",
            1_700_000_300_000,
        );

        let after_first = load_threads_cache(&paths, "111");
        assert_eq!(after_first[0].messages.len(), 1);
        assert_eq!(after_first[0].messages[0].id, "m1");
        assert_eq!(after_first[0].preview, "Older msg");
        assert_eq!(after_first[0].time, "10:00");
        assert_eq!(after_first[0].presentation.last_message_id, "m1");
        assert_eq!(
            after_first[0].presentation.last_message_ts,
            1_700_000_000_000
        );
        assert_eq!(after_first[0].presentation.last_sender, "Alice");
        assert!(!after_first[0].presentation.last_outgoing);
        assert!(after_first[0].unread.unread_ids.is_empty());
        assert!(after_first[0].unread.mention_ids.is_empty());

        remove_cached_message(&paths, "111", &["g42".into()], "m1", 1_700_000_000_000);
        let after_second = load_threads_cache(&paths, "111");
        assert!(after_second[0].messages.is_empty());
        assert!(after_second[0].preview.is_empty());
        assert!(after_second[0].time.is_empty());
        assert_eq!(after_second[0].presentation.last_message_ts, 0);
        assert!(after_second[0].presentation.last_message_id.is_empty());
    }

    #[test]
    fn delete_message_does_not_resurrect_after_cache_reload_and_hydrate() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        let db_path = paths.account_history_db("111");
        crate::common::data_dir::ensure_parent_dir(&db_path).unwrap();

        let thread = Thread {
            id: "g42".into(),
            name: "Group 42".into(),
            is_group: true,
            preview: "Delete me".into(),
            time: "10:05".into(),
            messages: vec![
                ChatMessage {
                    id: "m1".into(),
                    sender: "Alice".into(),
                    sender_id: Some("1001".into()),
                    text: "Keep me".into(),
                    time: "10:00".into(),
                    ts: 1_700_000_000_000,
                    is_outgoing: false,
                    ..Default::default()
                },
                ChatMessage {
                    id: "m2".into(),
                    sender: "Bob".into(),
                    sender_id: Some("1002".into()),
                    text: "Delete me".into(),
                    time: "10:05".into(),
                    ts: 1_700_000_300_000,
                    is_outgoing: false,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        let mut store = MessageStore::open(&db_path).unwrap();
        store
            .upsert_thread(&crate::storage::models::StoredThread {
                thread_id: thread.id.clone(),
                name: thread.name.clone(),
                is_group: thread.is_group,
                last_ts: 1_700_000_300_000,
            })
            .unwrap();
        for m in &thread.messages {
            let mut sm = crate::storage::models::StoredMessage::from(m);
            sm.thread_id = thread.id.clone();
            store.upsert_message(&sm).unwrap();
        }
        save_threads_cache(&paths, "111", &[thread]);

        let aliases = vec!["42".into(), "g42".into(), "group_42".into()];
        store
            .delete_message_aliases(&aliases, "m2", 1_700_000_300_000)
            .unwrap();
        remove_cached_message(&paths, "111", &aliases, "m2", 1_700_000_300_000);

        // Simulate app restart: load from accounts/111_threads.json then hydrate from SQLite
        let mut restarted = load_threads_cache(&paths, "111");
        store.hydrate_threads(&mut restarted, 20).unwrap();

        assert_eq!(restarted.len(), 1);
        assert_eq!(restarted[0].messages.len(), 1);
        assert_eq!(restarted[0].messages[0].id, "m1");
        assert_eq!(restarted[0].messages[0].sender_id.as_deref(), Some("1001"));
        assert_eq!(restarted[0].preview, "Keep me");

        // Verify SQLite threads.last_ts was rolled back to m1's timestamp
        let stored_threads = store.all_threads().unwrap();
        assert_eq!(stored_threads[0].last_ts, 1_700_000_000_000);
    }
}
