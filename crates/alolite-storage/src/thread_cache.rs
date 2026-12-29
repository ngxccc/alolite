use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, Weak};

use super::hydration::{
    merge_unread_monotonic, sort_messages_by_ts, sync_thread_summary, SummarySyncMode,
};
use super::models::MessageStore;
use serde::{Serialize, Serializer};

use alolite_common::data_dir::AppPaths;
use alolite_common::keyring_store::{EncryptedBlob, MasterKeyStore};
use alolite_protocol::messaging::threads::{
    deduplicate_threads, ChatMessage, SidebarPresentation, Thread,
};
use alolite_protocol::messaging::unread::UnreadState;

// Per-path lock registry serializing read-modify-write cycles on each thread cache file
// across concurrent `spawn_blocking` tasks without cross-account contention or holding locks across `.await`.
static CACHE_LOCKS: LazyLock<Mutex<HashMap<PathBuf, Weak<Mutex<()>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn cache_file_path(paths: &AppPaths, active_uin: &str) -> PathBuf {
    if !active_uin.is_empty() {
        paths.account_threads_cache_file(active_uin)
    } else {
        paths.threads_cache_file()
    }
}

fn canonical_lock_key(path: &Path) -> PathBuf {
    let mut existing = path;
    let mut tail = Vec::new();
    while !existing.exists() {
        let Some(parent) = existing.parent() else {
            break;
        };
        if let Some(name) = existing.file_name() {
            tail.push(name.to_os_string());
        }
        if parent.as_os_str().is_empty() {
            existing = Path::new(".");
            break;
        }
        existing = parent;
    }
    let mut base = std::fs::canonicalize(existing).unwrap_or_else(|_| existing.to_path_buf());
    for seg in tail.into_iter().rev() {
        base.push(seg);
    }
    let mut normalized = PathBuf::new();
    for comp in base.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

fn cache_lock_for(paths: &AppPaths, active_uin: &str) -> Arc<Mutex<()>> {
    let key = canonical_lock_key(&cache_file_path(paths, active_uin));
    let mut map = CACHE_LOCKS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = map.get(&key).and_then(Weak::upgrade) {
        return existing;
    }
    if map.len() > 64 {
        map.retain(|_, weak| weak.strong_count() > 0);
    }
    let lock = Arc::new(Mutex::new(()));
    map.insert(key, Arc::downgrade(&lock));
    lock
}

fn with_cache_lock<T, F>(paths: &AppPaths, active_uin: &str, f: F) -> T
where
    F: FnOnce() -> T,
{
    let lock = cache_lock_for(paths, active_uin);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    f()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadPresentationPatch {
    pub thread_id: String,
    pub is_group: bool,
    pub pinned: Option<bool>,
    pub muted: Option<(bool, Option<i64>)>,
    pub hidden: Option<bool>,
    pub archived: Option<bool>,
}

impl ThreadPresentationPatch {
    pub fn pinned(thread_id: impl Into<String>, is_group: bool, pinned: bool) -> Self {
        Self {
            thread_id: thread_id.into(),
            is_group,
            pinned: Some(pinned),
            muted: None,
            hidden: None,
            archived: None,
        }
    }

    pub fn muted(
        thread_id: impl Into<String>,
        is_group: bool,
        muted: bool,
        muted_until: Option<i64>,
    ) -> Self {
        Self {
            thread_id: thread_id.into(),
            is_group,
            pinned: None,
            muted: Some((muted, muted_until)),
            hidden: None,
            archived: None,
        }
    }

    pub fn hidden(thread_id: impl Into<String>, is_group: bool, hidden: bool) -> Self {
        Self {
            thread_id: thread_id.into(),
            is_group,
            pinned: None,
            muted: None,
            hidden: Some(hidden),
            archived: None,
        }
    }

    pub fn archived(thread_id: impl Into<String>, is_group: bool, archived: bool) -> Self {
        Self {
            thread_id: thread_id.into(),
            is_group,
            pinned: None,
            muted: None,
            hidden: None,
            archived: Some(archived),
        }
    }
}

pub fn load_threads_cache(paths: &AppPaths, active_uin: &str) -> Vec<Thread> {
    let key_store = cache_key_store();
    load_threads_cache_with_keyring(paths, active_uin, &key_store)
}

pub fn load_threads_cache_with_keyring(
    paths: &AppPaths,
    active_uin: &str,
    key_store: &MasterKeyStore,
) -> Vec<Thread> {
    with_cache_lock(paths, active_uin, || {
        load_threads_cache_unlocked_with_keyring(paths, active_uin, key_store)
    })
}

fn cache_key_store() -> MasterKeyStore {
    #[cfg(test)]
    {
        static TEST_BACKEND: LazyLock<Arc<dyn alolite_common::keyring_store::MasterKeyBackend>> =
            LazyLock::new(|| {
                Arc::new(alolite_common::keyring_store::InMemoryKeyringBackend::default())
            });
        MasterKeyStore::with_backend(Arc::clone(&*TEST_BACKEND))
    }
    #[cfg(not(test))]
    {
        MasterKeyStore::default()
    }
}

fn decode_threads_cache_bytes(
    bytes: &[u8],
    paths: &AppPaths,
    active_uin: &str,
    key_store: &MasterKeyStore,
) -> Option<Vec<Thread>> {
    if let Ok(blob) = serde_json::from_slice::<EncryptedBlob>(bytes) {
        if let Ok(plain) = key_store.open_bytes(&blob) {
            if let Ok(mut threads) = serde_json::from_slice::<Vec<Thread>>(&plain) {
                deduplicate_threads(&mut threads, None);
                return Some(threads);
            }
        }
        return None;
    }
    // Legacy plaintext migration: read once and immediately re-seal encrypted on disk.
    if let Ok(mut threads) = serde_json::from_slice::<Vec<Thread>>(bytes) {
        deduplicate_threads(&mut threads, None);
        save_threads_cache_unlocked_with_keyring(paths, active_uin, &threads, key_store);
        return Some(threads);
    }
    None
}

fn load_threads_cache_unlocked(paths: &AppPaths, active_uin: &str) -> Vec<Thread> {
    let key_store = cache_key_store();
    load_threads_cache_unlocked_with_keyring(paths, active_uin, &key_store)
}

fn load_threads_cache_unlocked_with_keyring(
    paths: &AppPaths,
    active_uin: &str,
    key_store: &MasterKeyStore,
) -> Vec<Thread> {
    if !active_uin.is_empty() {
        let acc_path = paths.account_threads_cache_file(active_uin);
        if let Ok(bytes) = std::fs::read(&acc_path) {
            if let Some(threads) = decode_threads_cache_bytes(&bytes, paths, active_uin, key_store)
            {
                return threads;
            }
        }
        // When an active account UIN is known, never fall back to global `threads_cache.json`
        // to prevent cross-account unread badge or thread leakage.
        return Vec::new();
    }
    if paths.session_file().exists() {
        if let Ok(bytes) = std::fs::read(paths.threads_cache_file()) {
            if let Some(threads) = decode_threads_cache_bytes(&bytes, paths, active_uin, key_store)
            {
                return threads;
            }
        }
    }
    Vec::new()
}

pub fn update_cached_thread_reactions_seen(
    paths: &AppPaths,
    active_uin: &str,
    thread_id: &str,
    last_react_id: &str,
) {
    if thread_id.is_empty() || last_react_id.is_empty() {
        return;
    }
    with_cache_lock(paths, active_uin, || {
        let mut threads = load_threads_cache_unlocked(paths, active_uin);
        if let Some(t) = threads.iter_mut().find(|t| t.id == thread_id) {
            let prev_seen = t.unread.last_seen_react_id.clone();
            let prev_cand = t.unread.unread_reaction.clone();
            t.unread.advance_seen_react(last_react_id);
            if t.unread.last_seen_react_id != prev_seen || t.unread.unread_reaction != prev_cand {
                save_threads_cache_unlocked(paths, active_uin, &threads);
            }
        }
    });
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
    with_cache_lock(paths, active_uin, || {
        let mut threads = load_threads_cache_unlocked(paths, active_uin);
        if let Some(t) = threads.iter_mut().find(|t| t.id == thread_id) {
            let mut changed = false;
            if let Some(msg_id) = last_msg_id {
                if !msg_id.is_empty() {
                    let prev_seen = t.unread.last_seen_id.as_deref().map(str::to_owned);
                    t.unread.advance_seen(msg_id);
                    if t.unread.last_seen_id != prev_seen {
                        changed = true;
                    }
                }
                if !t.unread.unread_ids.is_empty() {
                    t.unread.unread_ids.clear();
                    changed = true;
                }
                if !t.unread.mention_ids.is_empty() {
                    t.unread.mention_ids.clear();
                    changed = true;
                }
            }
            if let Some(mu) = marked_unread {
                if t.unread.marked_unread != mu {
                    t.unread.marked_unread = mu;
                    changed = true;
                }
            }
            if changed {
                save_threads_cache_unlocked(paths, active_uin, &threads);
            }
        }
    });
}

/// Applies a batch of thread presentation patches under a single per-path cache lock RMW cycle.
/// Returns `true` when at least one cached thread changed and a save was attempted.
pub fn apply_cached_thread_presentation_patches(
    paths: &AppPaths,
    active_uin: &str,
    patches: &[ThreadPresentationPatch],
) -> bool {
    if patches.is_empty() || patches.iter().all(|p| p.thread_id.is_empty()) {
        return false;
    }
    with_cache_lock(paths, active_uin, || {
        let mut threads = load_threads_cache_unlocked(paths, active_uin);
        let mut changed = false;
        for patch in patches {
            if patch.thread_id.is_empty() {
                continue;
            }
            let clean = alolite_protocol::wire::strip_group_prefix(&patch.thread_id).trim();
            for t in threads.iter_mut() {
                let matches = t.id == patch.thread_id
                    || (patch.is_group
                        && t.is_group
                        && alolite_protocol::wire::strip_group_prefix(&t.id).trim() == clean);
                if !matches {
                    continue;
                }
                if let Some(p) = patch.pinned {
                    if t.presentation.pinned != p {
                        t.presentation.pinned = p;
                        changed = true;
                    }
                }
                if let Some((m, until)) = patch.muted {
                    if t.presentation.muted != m
                        || t.unread.muted != m
                        || t.unread.muted_until != until
                    {
                        t.presentation.muted = m;
                        t.unread.muted = m;
                        t.unread.muted_until = until;
                        changed = true;
                    }
                }
                if let Some(h) = patch.hidden {
                    if t.presentation.hidden != h {
                        t.presentation.hidden = h;
                        changed = true;
                    }
                }
                if let Some(a) = patch.archived {
                    if t.presentation.archived != a {
                        t.presentation.archived = a;
                        changed = true;
                    }
                }
            }
        }
        if changed {
            save_threads_cache_unlocked(paths, active_uin, &threads);
        }
        changed
    })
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
    let patch = ThreadPresentationPatch {
        thread_id: thread_id.to_string(),
        is_group,
        pinned,
        muted,
        hidden,
        archived: None,
    };
    apply_cached_thread_presentation_patches(paths, active_uin, &[patch]);
}

pub(crate) fn merge_thread_updates_in_memory(
    threads: &mut Vec<Thread>,
    updates: &[Thread],
) -> bool {
    merge_thread_updates_in_memory_with_policy(
        threads,
        updates,
        alolite_protocol::messaging::RecallPolicy::Overwrite,
    )
}

pub(crate) fn merge_thread_updates_in_memory_with_policy(
    threads: &mut Vec<Thread>,
    updates: &[Thread],
    policy: alolite_protocol::messaging::RecallPolicy,
) -> bool {
    let mut changed = false;
    for inc in updates {
        if inc.id.is_empty() || inc.id == "0" {
            continue;
        }
        if let Some(existing) = threads.iter_mut().find(|t| t.id == inc.id) {
            if !inc.name.is_empty()
                && existing.name != inc.name
                && (!alolite_protocol::messaging::threads::is_generic_thread_name(&inc.name)
                    || alolite_protocol::messaging::threads::is_generic_thread_name(&existing.name))
            {
                existing.name = inc.name.clone();
                changed = true;
            }
            if inc.avatar.is_some() && existing.avatar != inc.avatar {
                existing.avatar = inc.avatar.clone();
                changed = true;
            }
            if inc.presentation.member_count.is_some()
                && existing.presentation.member_count != inc.presentation.member_count
            {
                existing.presentation.member_count = inc.presentation.member_count;
                changed = true;
            }
            if !inc.presentation.members.is_empty()
                && existing.presentation.members != inc.presentation.members
            {
                existing.presentation.members = inc.presentation.members.clone();
                changed = true;
            }
            if inc.is_group && !existing.is_group {
                existing.is_group = true;
                changed = true;
            }
            if merge_unread_monotonic(&mut existing.unread, &inc.unread) {
                changed = true;
            }
            let mut added_msg = false;
            let mut recalled_msg = false;
            for m in &inc.messages {
                let inc_recalled = m.is_recalled_message();
                if !m.id.is_empty() || (inc_recalled && !m.client_message_id.is_empty()) {
                    if let Some(em) = existing.messages.iter_mut().find(|em| {
                        (!m.id.is_empty()
                            && (em.id == m.id || (inc_recalled && em.client_message_id == m.id)))
                            || (inc_recalled
                                && !m.client_message_id.is_empty()
                                && (em.client_message_id == m.client_message_id
                                    || em.id == m.client_message_id))
                    }) {
                        if m.is_recalled_message() {
                            let before = (em.is_recalled, em.text.clone(), em.kind);
                            em.reconcile_incoming_with_policy(m.clone(), false, policy);
                            if before != (em.is_recalled, em.text.clone(), em.kind) {
                                recalled_msg = true;
                            }
                        }
                        continue;
                    }
                }
                existing.messages.push(m.clone());
                added_msg = true;
            }
            if added_msg || recalled_msg {
                changed = true;
            }
            if existing.messages.is_empty() {
                if !inc.preview.is_empty() && existing.preview != inc.preview {
                    existing.preview = inc.preview.clone();
                    changed = true;
                }
                if !inc.time.is_empty() && existing.time != inc.time {
                    existing.time = inc.time.clone();
                    changed = true;
                }
            } else if recalled_msg {
                sync_thread_summary(existing, SummarySyncMode::Rebuild);
            } else if added_msg {
                sort_messages_by_ts(&mut existing.messages);
                sync_thread_summary(existing, SummarySyncMode::Monotonic);
            }
        } else {
            let mut cloned = inc.clone();
            if !cloned.messages.is_empty() {
                sort_messages_by_ts(&mut cloned.messages);
                sync_thread_summary(&mut cloned, SummarySyncMode::Monotonic);
            }
            threads.push(cloned);
            changed = true;
        }
    }
    changed
}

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

fn save_threads_cache_unlocked(paths: &AppPaths, active_uin: &str, threads: &[Thread]) {
    let key_store = cache_key_store();
    save_threads_cache_unlocked_with_keyring(paths, active_uin, threads, &key_store);
}

fn save_threads_cache_unlocked_with_keyring(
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

#[cfg(test)]
mod tests {
    use super::*;
    use alolite_protocol::messaging::threads::ChatMessage;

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
        let db_path = paths.account_history_db("111").unwrap();
        alolite_common::data_dir::ensure_parent_dir(&db_path).unwrap();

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
            .upsert_thread(&crate::models::StoredThread {
                thread_id: thread.id.clone(),
                name: thread.name.clone(),
                is_group: thread.is_group,
                last_ts: 1_700_000_300_000,
            })
            .unwrap();
        for m in &thread.messages {
            let mut sm = crate::models::StoredMessage::from(m);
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

    #[test]
    fn apply_cached_thread_presentation_patches_batches_and_composes_updates() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        let uin = "9001";
        let initial = vec![
            Thread {
                id: "u1".into(),
                name: "Alice".into(),
                is_group: false,
                ..Default::default()
            },
            Thread {
                id: "g555".into(),
                name: "Core".into(),
                is_group: true,
                ..Default::default()
            },
        ];
        save_threads_cache(&paths, uin, &initial);

        assert!(!apply_cached_thread_presentation_patches(&paths, uin, &[]));

        let patches = vec![
            ThreadPresentationPatch::pinned("u1", false, true),
            ThreadPresentationPatch::hidden("u1", false, true),
            ThreadPresentationPatch::muted("group_555", true, true, Some(1_900_000_000)),
        ];
        assert!(apply_cached_thread_presentation_patches(
            &paths, uin, &patches
        ));

        let loaded = load_threads_cache(&paths, uin);
        let u1 = loaded.iter().find(|t| t.id == "u1").unwrap();
        assert!(u1.presentation.pinned);
        assert!(u1.presentation.hidden);

        let grp = loaded.iter().find(|t| t.id == "g555").unwrap();
        assert!(grp.presentation.muted);
        assert!(grp.unread.muted);
        assert_eq!(grp.unread.muted_until, Some(1_900_000_000));
    }

    #[test]
    fn per_path_cache_lock_isolates_accounts_and_stays_stable_across_creation() {
        let dir_a = tempfile::tempdir().unwrap();
        let dir_b = tempfile::tempdir().unwrap();
        let paths_a = AppPaths::new(dir_a.path());
        let paths_b = AppPaths::new(dir_b.path());

        let lock_a1_before = cache_lock_for(&paths_a, "111");
        let lock_a2 = cache_lock_for(&paths_a, "222");
        let lock_b1 = cache_lock_for(&paths_b, "111");

        assert!(!Arc::ptr_eq(&lock_a1_before, &lock_a2));
        assert!(!Arc::ptr_eq(&lock_a1_before, &lock_b1));

        save_threads_cache(&paths_a, "111", &[]);
        let lock_a1_after = cache_lock_for(&paths_a, "111");
        assert!(Arc::ptr_eq(&lock_a1_before, &lock_a1_after));
    }

    #[test]
    fn save_threads_cache_streaming_roundtrips_and_trims_to_preload_limit() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        let total_msgs = MessageStore::PRELOAD_MSGS + 7;
        let messages: Vec<ChatMessage> = (0..total_msgs)
            .map(|i| ChatMessage {
                id: format!("m_{i:03}"),
                sender: "Alice".into(),
                text: format!("Message {i}"),
                time: "10:00".into(),
                ts: 1_700_000_000_000 + i as i64,
                is_outgoing: i % 2 == 0,
                ..Default::default()
            })
            .collect();
        let thread = Thread {
            id: "u_stream".into(),
            name: "Alice".into(),
            preview: "Message last".into(),
            time: "10:00".into(),
            avatar: Some("https://example.invalid/a.jpg".into()),
            is_group: false,
            messages,
            ..Default::default()
        };

        save_threads_cache(&paths, "stream_uin", &[thread]);
        let loaded = load_threads_cache(&paths, "stream_uin");
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].id, "u_stream");
        assert_eq!(loaded[0].messages.len(), MessageStore::PRELOAD_MSGS);
        assert_eq!(loaded[0].messages[0].id, "m_007");
        assert_eq!(
            loaded[0].messages.last().map(|m| m.id.as_str()),
            Some("m_026")
        );
    }

    #[test]
    fn noop_cache_updates_skip_file_rewrite() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        let uin = "dirty_check_uin";
        let mut initial = Thread {
            id: "u1".into(),
            name: "Alice".into(),
            preview: "Hello".into(),
            time: "10:00".into(),
            is_group: false,
            messages: vec![ChatMessage {
                id: "500".into(),
                sender: "Alice".into(),
                text: "Hello".into(),
                time: "10:00".into(),
                ts: 1_700_000_000_000,
                is_outgoing: false,
                ..Default::default()
            }],
            ..Default::default()
        };
        initial.presentation.pinned = true;
        initial.presentation.muted = true;
        initial.presentation.hidden = false;
        initial.presentation.last_message_id = "500".into();
        initial.presentation.last_message_ts = 1_700_000_000_000;
        initial.presentation.last_sender = "Alice".into();
        initial.unread.last_seen_id = Some("500".into());
        initial.unread.muted = true;
        initial.unread.muted_until = Some(1_900_000_000);
        initial.unread.marked_unread = false;

        save_threads_cache(&paths, uin, &[initial.clone()]);
        let cache_path = paths.account_threads_cache_file(uin);
        assert!(cache_path.is_file());

        #[cfg(unix)]
        let ino_before =
            std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(&cache_path).unwrap());

        // Identical presentation patch returns false and skips rewrite.
        assert!(!apply_cached_thread_presentation_patches(
            &paths,
            uin,
            &[
                ThreadPresentationPatch::pinned("u1", false, true),
                ThreadPresentationPatch::muted("u1", false, true, Some(1_900_000_000)),
                ThreadPresentationPatch::hidden("u1", false, false),
            ],
        ));
        update_cached_thread_presentation(
            &paths,
            uin,
            "u1",
            false,
            Some(true),
            Some((true, Some(1_900_000_000))),
            Some(false),
        );

        // Identical unread update (same or older seen ID, already empty unread/mention sets) skips rewrite.
        update_cached_thread_unread(&paths, uin, "u1", Some("500"), Some(false));
        update_cached_thread_unread(&paths, uin, "u1", Some("400"), Some(false));

        // Identical merge update skips rewrite.
        let mut mem = vec![initial.clone()];
        assert!(!merge_thread_updates_in_memory(
            &mut mem,
            &[initial.clone()]
        ));
        merge_threads_into_cache(&paths, uin, &[initial]);

        #[cfg(unix)]
        {
            let ino_after =
                std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(&cache_path).unwrap());
            assert_eq!(
                ino_after, ino_before,
                "no-op cache updates must not rewrite the cache file"
            );
        }
    }

    #[test]
    fn merge_thread_updates_with_policy_handles_preserve_and_overwrite_recalls() {
        use alolite_protocol::messaging::{MessageKind, RecallPolicy, RECALLED_PLACEHOLDER};

        let make_initial = || {
            vec![Thread {
                id: "t1".into(),
                name: "Alice".into(),
                preview: "Original text".into(),
                time: "10:00".into(),
                messages: vec![ChatMessage {
                    id: "m1".into(),
                    kind: MessageKind::Text,
                    sender: "Alice".into(),
                    text: "Original text".into(),
                    time: "10:00".into(),
                    ts: 1_000,
                    ..Default::default()
                }],
                ..Default::default()
            }]
        };
        let recall_update = vec![Thread {
            id: "t1".into(),
            messages: vec![ChatMessage {
                id: "m1".into(),
                kind: MessageKind::Recall,
                text: RECALLED_PLACEHOLDER.into(),
                ts: 5_000,
                is_recalled: true,
                ..Default::default()
            }],
            ..Default::default()
        }];

        let mut preserved = make_initial();
        assert!(merge_thread_updates_in_memory_with_policy(
            &mut preserved,
            &recall_update,
            RecallPolicy::Preserve,
        ));
        assert!(preserved[0].messages[0].is_recalled);
        assert_eq!(preserved[0].messages[0].text, "Original text");
        assert_eq!(preserved[0].messages[0].ts, 1_000);
        // Repeat recall delivery is idempotent (INV-4, INV-R1).
        assert!(!merge_thread_updates_in_memory_with_policy(
            &mut preserved,
            &recall_update,
            RecallPolicy::Preserve,
        ));

        let mut overwritten = make_initial();
        assert!(merge_thread_updates_in_memory_with_policy(
            &mut overwritten,
            &recall_update,
            RecallPolicy::Overwrite,
        ));
        assert!(overwritten[0].messages[0].is_recalled);
        assert_eq!(overwritten[0].messages[0].text, RECALLED_PLACEHOLDER);
    }

    #[test]
    fn threads_cache_is_encrypted_at_rest_and_roundtrips() {
        let dir = std::env::temp_dir().join(format!(
            "alolite_thread_cache_enc_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let paths = AppPaths::new(dir.clone());
        let secret_text = "SUPER_SECRET_MESSAGE_CONTENT_98765";
        let thread = Thread {
            id: "1001".into(),
            name: "Secret Contact".into(),
            preview: secret_text.into(),
            ..Thread::default()
        };
        save_threads_cache(&paths, "u123", &[thread]);

        let raw_bytes = std::fs::read(paths.account_threads_cache_file("u123")).unwrap();
        let raw_str = String::from_utf8_lossy(&raw_bytes);
        assert!(
            !raw_str.contains(secret_text),
            "threads_cache must not store plaintext message content on disk"
        );
        assert!(
            !raw_str.contains("Secret Contact"),
            "threads_cache must not store plaintext thread names on disk"
        );

        let loaded = load_threads_cache(&paths, "u123");
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].preview, secret_text);
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort test temp dir cleanup"
        )]
        let _ = std::fs::remove_dir_all(&dir);
    }
}
