use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;

use crate::common::data_dir::AppPaths;
use crate::protocol::messaging::{RecallPolicy, Thread};
use crate::storage::thread_cache::merge_threads_into_cache_with_policy;
use crate::storage::{save_threads_cache, MessageStore};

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

    pub(super) fn invalidate(&mut self) {
        self.full_hash = None;
        self.per_thread.clear();
    }

    pub(super) fn invalidate_thread(&mut self, thread_id: &str) {
        self.full_hash = None;
        self.per_thread.remove(thread_id);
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
            self.invalidate();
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
