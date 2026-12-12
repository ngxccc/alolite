use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;

use crate::core::engine::threads::prefs::ThreadPresentationPatch;
use alolite_common::data_dir::AppPaths;
use alolite_protocol::messaging::{RecallPolicy, Thread, ThreadKey};
use alolite_storage::thread_cache::{
    mark_cached_message_recalled, merge_threads_into_cache_with_policy, remove_cached_message,
    remove_cached_thread, update_cached_thread_reactions_seen, update_cached_thread_unread,
};
use alolite_storage::{load_threads_cache, save_threads_cache, MessageStore};

#[derive(Debug, Default)]
pub(super) struct CacheWriteTracker {
    uin: String,
    epoch: u64,
    full_hash: Option<u64>,
    per_thread: HashMap<String, u64>,
}

impl CacheWriteTracker {
    pub(super) fn ensure_scope(&mut self, uin: &str, epoch: u64) {
        if self.epoch != epoch || self.uin != uin {
            self.uin.clear();
            self.uin.push_str(uin);
            self.epoch = epoch;
            self.full_hash = None;
            self.per_thread.clear();
        }
    }

    fn invalidate_all(&mut self) {
        self.full_hash = None;
        self.per_thread.clear();
    }

    fn invalidate_thread_key(&mut self, thread_id: &str) {
        self.full_hash = None;
        self.per_thread.remove(thread_id);
    }

    /// Marks cached fingerprints stale after a bulk external write (e.g. phone sync or DB import).
    pub(super) fn record_external_write(&mut self) {
        self.invalidate_all();
    }

    /// Marks a single thread's cached fingerprint stale after a DB-only mutation.
    pub(super) fn record_db_only_thread_mutation(&mut self, thread_id: &str) {
        self.invalidate_thread_key(thread_id);
    }

    pub(super) fn mark_thread_unread(
        &mut self,
        paths: &AppPaths,
        uin: &str,
        thread_id: &str,
        unread: bool,
    ) {
        update_cached_thread_unread(paths, uin, thread_id, None, Some(unread));
        self.invalidate_thread_key(thread_id);
    }

    pub(super) fn mark_thread_seen(
        &mut self,
        paths: &AppPaths,
        uin: &str,
        thread_id: &str,
        last_msg_id: &str,
    ) {
        update_cached_thread_unread(paths, uin, thread_id, Some(last_msg_id), Some(false));
        self.invalidate_thread_key(thread_id);
    }

    pub(super) fn mark_thread_reactions_seen(
        &mut self,
        paths: &AppPaths,
        uin: &str,
        thread_id: &str,
        last_react_id: &str,
    ) {
        update_cached_thread_reactions_seen(paths, uin, thread_id, last_react_id);
        self.invalidate_thread_key(thread_id);
    }

    pub(super) fn mark_message_recalled(
        &mut self,
        paths: &AppPaths,
        uin: &str,
        aliases: &[String],
        msg_id: &str,
        ts: i64,
        policy: RecallPolicy,
    ) {
        mark_cached_message_recalled(paths, uin, aliases, msg_id, ts, policy);
        self.invalidate_all();
    }

    pub(super) fn remove_thread(&mut self, paths: &AppPaths, uin: &str, aliases: &[String]) {
        remove_cached_thread(paths, uin, aliases);
        self.invalidate_all();
    }

    pub(super) fn remove_message(
        &mut self,
        paths: &AppPaths,
        uin: &str,
        aliases: &[String],
        msg_id: &str,
        ts: i64,
    ) {
        remove_cached_message(paths, uin, aliases, msg_id, ts);
        self.invalidate_all();
    }

    pub(super) fn clear_cache(&mut self, paths: &AppPaths, uin: &str) {
        save_threads_cache(paths, uin, &[]);
        self.invalidate_all();
    }

    pub(super) fn apply_presentation_patches(
        &mut self,
        paths: &AppPaths,
        uin: &str,
        epoch: u64,
        patches: &[ThreadPresentationPatch],
    ) -> bool {
        let mut threads = load_threads_cache(paths, uin);
        let mut changed = false;
        for patch in patches {
            let key = ThreadKey::new(&patch.thread_id, patch.is_group);
            for t in threads.iter_mut() {
                let matched = t.id == patch.thread_id || key.matches_thread(&t.id, t.is_group);
                if !matched {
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
            self.save_full_if_changed(paths, uin, epoch, &threads)
        } else {
            false
        }
    }

    pub(super) fn cache_path(paths: &AppPaths, uin: &str) -> PathBuf {
        if !uin.is_empty() {
            paths.account_threads_cache_file(uin)
        } else {
            paths.threads_cache_file()
        }
    }

    pub(super) fn save_full_if_changed(
        &mut self,
        paths: &AppPaths,
        uin: &str,
        epoch: u64,
        threads: &[Thread],
    ) -> bool {
        self.ensure_scope(uin, epoch);
        let (full_hash, per_thread) = snapshot_cache_fingerprint(threads);
        let dest = Self::cache_path(paths, uin);
        if self.full_hash == Some(full_hash) && dest.is_file() {
            return false;
        }
        save_threads_cache(paths, uin, threads);
        self.full_hash = Some(full_hash);
        self.per_thread = per_thread;
        true
    }

    pub(super) fn merge_if_changed(
        &mut self,
        paths: &AppPaths,
        uin: &str,
        epoch: u64,
        updates: &[Thread],
        policy: RecallPolicy,
    ) -> bool {
        if updates.is_empty() {
            return false;
        }
        self.ensure_scope(uin, epoch);
        let dest = Self::cache_path(paths, uin);
        if !dest.is_file() {
            self.invalidate_all();
        }
        let mut changed_indices = Vec::new();
        let mut changed_fps = Vec::new();
        for (idx, t) in updates.iter().enumerate() {
            if t.id.is_empty() || t.id == "0" {
                continue;
            }
            let fp = thread_cache_fingerprint(t);
            if self.per_thread.get(&t.id).copied() != Some(fp) {
                changed_indices.push(idx);
                changed_fps.push(fp);
            }
        }
        if changed_indices.is_empty() {
            return false;
        }
        if changed_indices.len() == updates.len() {
            merge_threads_into_cache_with_policy(paths, uin, updates, policy);
        } else {
            let subset: Vec<Thread> = changed_indices
                .iter()
                .map(|&i| updates[i].clone())
                .collect();
            merge_threads_into_cache_with_policy(paths, uin, &subset, policy);
        }
        self.full_hash = None;
        for (idx, fp) in changed_indices.into_iter().zip(changed_fps) {
            self.per_thread.insert(updates[idx].id.clone(), fp);
        }
        true
    }
}

pub(super) fn thread_cache_fingerprint(t: &Thread) -> u64 {
    let mut h = DefaultHasher::new();
    t.id.hash(&mut h);
    t.name.hash(&mut h);
    t.preview.hash(&mut h);
    t.time.hash(&mut h);
    t.avatar.hash(&mut h);
    t.is_group.hash(&mut h);

    let p = &t.presentation;
    p.pinned.hash(&mut h);
    p.muted.hash(&mut h);
    p.hidden.hash(&mut h);
    p.last_message_id.hash(&mut h);
    p.last_message_ts.hash(&mut h);
    p.last_sender.hash(&mut h);
    p.last_sender_id.hash(&mut h);
    p.last_outgoing.hash(&mut h);
    p.member_count.hash(&mut h);
    p.members.len().hash(&mut h);
    for m in &p.members {
        m.id.hash(&mut h);
        m.name.hash(&mut h);
        m.avatar.hash(&mut h);
    }

    let u = &t.unread;
    u.last_seen_id.hash(&mut h);
    u.marked_unread.hash(&mut h);
    u.muted.hash(&mut h);
    u.muted_until.hash(&mut h);
    u.fresh.hash(&mut h);
    u.unread_ids.hash(&mut h);
    u.mention_ids.hash(&mut h);

    t.pinned_messages.len().hash(&mut h);
    for pm in &t.pinned_messages {
        pm.id.hash(&mut h);
        pm.client_message_id.hash(&mut h);
        pm.ts.hash(&mut h);
        pm.text.hash(&mut h);
    }

    let keep = MessageStore::PRELOAD_MSGS;
    let tail = &t.messages[t.messages.len().saturating_sub(keep)..];
    tail.len().hash(&mut h);
    for msg in tail {
        msg.id.hash(&mut h);
        msg.client_message_id.hash(&mut h);
        msg.ts.hash(&mut h);
        msg.sender.hash(&mut h);
        msg.sender_id.hash(&mut h);
        msg.text.hash(&mut h);
        msg.is_outgoing.hash(&mut h);
        msg.is_pinned.hash(&mut h);
        msg.is_recalled.hash(&mut h);
        msg.reactions.hash(&mut h);
    }
    h.finish()
}

pub(super) fn snapshot_cache_fingerprint(threads: &[Thread]) -> (u64, HashMap<String, u64>) {
    let mut full = DefaultHasher::new();
    let mut per_thread = HashMap::with_capacity(threads.len());
    threads.len().hash(&mut full);
    for t in threads {
        let fp = thread_cache_fingerprint(t);
        t.id.hash(&mut full);
        fp.hash(&mut full);
        if !t.id.is_empty() && t.id != "0" {
            per_thread.insert(t.id.clone(), fp);
        }
    }
    (full.finish(), per_thread)
}
