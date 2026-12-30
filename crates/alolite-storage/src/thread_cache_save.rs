use super::*;

pub fn merge_threads_into_cache(paths: &AppPaths, active_uin: &str, updates: &[Thread]) {
    merge_threads_into_cache_with_policy(
        paths,
        active_uin,
        updates,
        alolite_protocol::messaging::RecallPolicy::Overwrite,
    );
}

pub fn merge_threads_into_cache_with_policy(
    paths: &AppPaths,
    active_uin: &str,
    updates: &[Thread],
    policy: alolite_protocol::messaging::RecallPolicy,
) {
    if updates.is_empty() {
        return;
    }
    with_cache_lock(paths, active_uin, || {
        let mut threads = load_threads_cache_unlocked(paths, active_uin);
        if merge_thread_updates_in_memory_with_policy(&mut threads, updates, policy) {
            save_threads_cache_unlocked(paths, active_uin, &threads);
        }
    });
}

pub fn mark_cached_message_recalled(
    paths: &AppPaths,
    active_uin: &str,
    aliases: &[String],
    msg_id: &str,
    ts: i64,
    policy: alolite_protocol::messaging::RecallPolicy,
) {
    if aliases.is_empty() && msg_id.is_empty() {
        return;
    }
    with_cache_lock(paths, active_uin, || {
        let mut threads = load_threads_cache_unlocked(paths, active_uin);
        let mut changed = false;
        for thread in &mut threads {
            if !aliases.is_empty() && !aliases.iter().any(|a| a == &thread.id) {
                continue;
            }
            let mut thread_changed = false;
            for msg in &mut thread.messages {
                let matched = (!msg_id.is_empty() && msg.id == msg_id)
                    || (msg_id.is_empty() && ts > 0 && msg.ts == ts)
                    || (!msg_id.is_empty() && ts > 0 && msg.id.is_empty() && msg.ts == ts);
                if matched && msg.apply_recall(policy) {
                    thread_changed = true;
                }
            }
            if thread_changed {
                sync_thread_summary(thread, SummarySyncMode::Rebuild);
                changed = true;
            }
        }
        if changed {
            save_threads_cache_unlocked(paths, active_uin, &threads);
        }
    });
}

pub fn remove_cached_thread(paths: &AppPaths, active_uin: &str, aliases: &[String]) {
    if aliases.is_empty() {
        return;
    }
    with_cache_lock(paths, active_uin, || {
        let mut threads = load_threads_cache_unlocked(paths, active_uin);
        let before = threads.len();
        threads.retain(|t| !aliases.iter().any(|alias| alias == &t.id));
        if threads.len() != before {
            save_threads_cache_unlocked(paths, active_uin, &threads);
        }
    });
}

pub(crate) fn rebuild_thread_summary_after_removal(thread: &mut Thread) {
    sync_thread_summary(thread, SummarySyncMode::Rebuild);
}

pub fn strip_message_from_thread(t: &mut Thread, msg_id: &str, ts: i64) -> bool {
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
    with_cache_lock(paths, active_uin, || {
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
    });
}

pub fn save_threads_cache(paths: &AppPaths, active_uin: &str, threads: &[Thread]) {
    let key_store = cache_key_store();
    save_threads_cache_with_keyring(paths, active_uin, threads, &key_store);
}

pub fn save_threads_cache_with_keyring(
    paths: &AppPaths,
    active_uin: &str,
    threads: &[Thread],
    key_store: &MasterKeyStore,
) {
    with_cache_lock(paths, active_uin, || {
        save_threads_cache_unlocked_with_keyring(paths, active_uin, threads, key_store);
    });
}

#[derive(Serialize)]
struct SlimThread<'a> {
    presentation: &'a SidebarPresentation,
    id: &'a str,
    name: &'a str,
    preview: &'a str,
    time: &'a str,
    avatar: &'a Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    phone: &'a Option<String>,
    is_group: bool,
    messages: &'a [ChatMessage],
    pinned_messages: &'a [ChatMessage],
    unread: &'a UnreadState,
}

impl<'a> SlimThread<'a> {
    fn from_thread(thread: &'a Thread, keep: usize) -> Self {
        let Thread {
            presentation,
            id,
            name,
            preview,
            time,
            avatar,
            phone,
            is_group,
            messages,
            pinned_messages,
            unread,
        } = thread;
        let tail_start = messages.len().saturating_sub(keep);
        Self {
            presentation,
            id,
            name,
            preview,
            time,
            avatar,
            phone,
            is_group: *is_group,
            messages: &messages[tail_start..],
            pinned_messages,
            unread,
        }
    }
}

struct SlimThreads<'a>(&'a [Thread], usize);

impl Serialize for SlimThreads<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.collect_seq(self.0.iter().map(|t| SlimThread::from_thread(t, self.1)))
    }
}

fn estimate_cache_bytes(threads: &[Thread], keep: usize) -> usize {
    let msg_count: usize = threads.iter().map(|t| t.messages.len().min(keep)).sum();
    threads
        .len()
        .saturating_mul(384)
        .saturating_add(msg_count.saturating_mul(320))
        .saturating_add(64)
}

pub(super) fn save_threads_cache_unlocked(paths: &AppPaths, active_uin: &str, threads: &[Thread]) {
    let key_store = cache_key_store();
    save_threads_cache_unlocked_with_keyring(paths, active_uin, threads, &key_store);
}

pub(super) fn save_threads_cache_unlocked_with_keyring(
    paths: &AppPaths,
    active_uin: &str,
    threads: &[Thread],
    key_store: &MasterKeyStore,
) {
    let keep = MessageStore::PRELOAD_MSGS;
    let mut buf = Vec::with_capacity(estimate_cache_bytes(threads, keep));
    if serde_json::to_writer(&mut buf, &SlimThreads(threads, keep)).is_ok() {
        let sealed = match key_store.seal_bytes(&buf) {
            Ok(blob) => match serde_json::to_vec(&blob) {
                Ok(v) => v,
                Err(err) => {
                    alolite_common::logger::log_error(
                        "storage::thread_cache",
                        &format!("serialize encrypted cache blob: {err}"),
                    );
                    return;
                }
            },
            Err(err) => {
                // Never fall back to writing plaintext messages outside SQLCipher.
                alolite_common::logger::log_error(
                    "storage::thread_cache",
                    &format!("seal_bytes unavailable; skipping disk thread cache write: {err}"),
                );
                return;
            }
        };
        let dest = cache_file_path(paths, active_uin);
        if alolite_common::data_dir::ensure_parent_dir(&dest).is_ok() {
            if let Err(err) = alolite_common::data_dir::write_private_atomic(&dest, &sealed) {
                alolite_common::logger::log_error(
                    "storage::thread_cache",
                    &format!("write_private_atomic: {err}"),
                );
            }
        }
    }
}
