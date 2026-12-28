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

#[path = "thread_cache_save.rs"]
mod thread_cache_save;
pub use thread_cache_save::*;
use thread_cache_save::{save_threads_cache_unlocked, save_threads_cache_unlocked_with_keyring};

#[cfg(test)]
#[path = "thread_cache_tests.rs"]
mod tests;
