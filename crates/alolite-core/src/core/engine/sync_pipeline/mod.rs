mod poll;
mod refresh;
mod transport;
mod ws_ingest;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, AtomicU64};
use std::sync::Mutex as StdMutex;

use tokio::sync::Mutex;

use super::store_handle::StoreHandle;
use alolite_protocol::messaging::polling::PollState;
use alolite_protocol::messaging::threads::{
    is_generic_thread_name, ArchivedChatControlEvent, HiddenChatControlEvent, PinnedControlEvent,
    PinnedThreadRef,
};
use alolite_protocol::messaging::unread::{MuteControlEvent, MuteSnapshot, UnreadState};
use alolite_protocol::messaging::{PollRealtimeUpdate, Thread};
use alolite_protocol::sync::MobileSyncControlEvent;

pub(super) use transport::SessionSyncTransport;

pub(super) enum PollTickOutcome {
    Paused,
    StaleEpoch,
    SessionExpired,
    TransientError {
        message: String,
        first_failure: bool,
    },
    Updated {
        threads: Vec<Thread>,
        mute_events: Vec<MuteControlEvent>,
        hidden_chat_events: Vec<HiddenChatControlEvent>,
        pinned_events: Vec<PinnedControlEvent>,
        archived_chat_events: Vec<ArchivedChatControlEvent>,
        poll_updates: Vec<PollRealtimeUpdate>,
        sync_controls: Vec<MobileSyncControlEvent>,
        has_reset: bool,
        has_alias_sync: bool,
        has_label_sync: bool,
    },
}

#[derive(Default)]
pub(super) struct WsIngestOutcome {
    pub(super) threads: Vec<Thread>,
    pub(super) mute_events: Vec<MuteControlEvent>,
    pub(super) mute_control_timestamps_ms: HashMap<String, i64>,
    pub(super) hidden_chat_events: Vec<HiddenChatControlEvent>,
    pub(super) pinned_events: Vec<PinnedControlEvent>,
    pub(super) archived_chat_events: Vec<ArchivedChatControlEvent>,
    pub(super) poll_updates: Vec<PollRealtimeUpdate>,
    pub(super) sync_controls: Vec<MobileSyncControlEvent>,
    pub(super) has_alias_sync: bool,
    pub(super) has_label_sync: bool,
    pub(super) stale_epoch: bool,
}

impl WsIngestOutcome {
    pub(super) fn stale() -> Self {
        Self {
            stale_epoch: true,
            ..Self::default()
        }
    }
}

pub(super) struct RefreshOutcome {
    pub(super) threads: Vec<Thread>,
    pub(super) errors: Vec<String>,
    pub(super) mutes: Option<HashMap<String, i64>>,
    pub(super) mute_snapshot: Option<MuteSnapshot>,
    pub(super) pinned: Option<Vec<PinnedThreadRef>>,
    pub(super) aliases: Option<HashMap<String, String>>,
    pub(super) mute_events: Vec<MuteControlEvent>,
    pub(super) hidden_chat_events: Vec<HiddenChatControlEvent>,
    pub(super) pinned_events: Vec<PinnedControlEvent>,
    pub(super) archived_chat_events: Vec<ArchivedChatControlEvent>,
    pub(super) sync_controls: Vec<MobileSyncControlEvent>,
    pub(super) stale_epoch: bool,
}

pub(super) fn apply_pinned_refs_to_threads(pinned: &[PinnedThreadRef], threads: &mut [Thread]) {
    let mut pinned_aliases = std::collections::HashSet::with_capacity(pinned.len() * 2);
    for p in pinned {
        for alias in super::threads::thread_id_aliases(&p.thread_id, p.is_group) {
            pinned_aliases.insert((p.is_group, alias));
        }
    }
    for t in threads.iter_mut() {
        let aliases = super::threads::thread_id_aliases(&t.id, t.is_group);
        t.presentation.pinned = aliases
            .into_iter()
            .any(|a| pinned_aliases.contains(&(t.is_group, a)));
    }
}

pub(super) fn snapshot_known_threads(
    slot: &StdMutex<Vec<(String, String, bool)>>,
) -> Vec<(String, String, bool)> {
    slot.lock().map(|g| g.clone()).unwrap_or_default()
}

pub(super) fn replace_known_threads(
    slot: &StdMutex<Vec<(String, String, bool)>>,
    threads: &[Thread],
) {
    let next: Vec<(String, String, bool)> = threads
        .iter()
        .filter(|t| !t.id.is_empty() && t.id != "0")
        .map(|t| (t.id.clone(), t.name.clone(), t.is_group))
        .collect();
    if let Ok(mut g) = slot.lock() {
        *g = next;
    }
}

pub(super) fn merge_known_threads(
    slot: &StdMutex<Vec<(String, String, bool)>>,
    updates: &[Thread],
) {
    if updates.is_empty() {
        return;
    }
    if let Ok(mut g) = slot.lock() {
        for t in updates {
            if t.id.is_empty() || t.id == "0" {
                continue;
            }
            if let Some((_, name, is_group)) = g.iter_mut().find(|(id, _, _)| id == &t.id) {
                *is_group |= t.is_group;
                if !t.name.is_empty()
                    && (!is_generic_thread_name(&t.name) || is_generic_thread_name(name))
                {
                    *name = t.name.clone();
                }
            } else {
                g.push((t.id.clone(), t.name.clone(), t.is_group));
            }
        }
    }
}

fn seed_threads_from_known(
    known_threads: Vec<(String, String, bool)>,
    stored_unreads: &HashMap<String, UnreadState>,
    send2me_id: &str,
) -> Vec<Thread> {
    let mut threads: Vec<Thread> = known_threads
        .into_iter()
        .map(|(id, name, is_group)| {
            let unread = stored_unreads.get(&id).cloned().unwrap_or_default();
            Thread {
                id,
                name,
                is_group,
                unread,
                ..Default::default()
            }
        })
        .collect();
    if !send2me_id.is_empty() && !threads.iter().any(|t| t.id == send2me_id) {
        let unread = stored_unreads.get(send2me_id).cloned().unwrap_or_default();
        threads.push(Thread {
            id: send2me_id.to_string(),
            name: "Cloud của tôi (Lưu trữ)".into(),
            unread,
            ..Default::default()
        });
    }
    threads
}

fn hydrate_missing_unreads(threads: &mut [Thread], stored_unreads: &HashMap<String, UnreadState>) {
    for t in threads.iter_mut() {
        if t.unread.last_seen_id.is_none() {
            if let Some(saved) = stored_unreads.get(&t.id) {
                let was_fresh = t.unread.fresh;
                t.unread = saved.clone();
                if was_fresh {
                    t.unread.fresh = true;
                }
            }
        }
    }
}

pub(super) struct SyncPollContext<'a> {
    pub(super) store: &'a StoreHandle,
    pub(super) cursor_gate: &'a Mutex<()>,
    pub(super) poll_state: &'a Mutex<PollState>,
    pub(super) poll_failures: &'a AtomicU32,
    pub(super) poll_paused_until: &'a AtomicU64,
    pub(super) uin: &'a str,
    pub(super) known_threads: &'a StdMutex<Vec<(String, String, bool)>>,
    pub(super) now_secs: u64,
}

pub(super) struct SyncRefreshContext<'a> {
    pub(super) store: &'a StoreHandle,
    pub(super) cursor_gate: &'a Mutex<()>,
    pub(super) poll_state: &'a Mutex<PollState>,
    pub(super) known_threads: &'a StdMutex<Vec<(String, String, bool)>>,
    pub(super) uin: &'a str,
    pub(super) send2me_id: &'a str,
    pub(super) now_unix: i64,
    pub(super) reload_poll_state_always: bool,
}

pub(super) struct MessageSyncPipeline;

impl MessageSyncPipeline {
    // Filters to active/fresh threads and advances each thread's Read point (INV-6).
    pub(super) fn observe_unreads(threads: &mut Vec<Thread>, uin: &str) {
        threads.retain(|t| !t.messages.is_empty() || t.unread.fresh);
        for t in threads.iter_mut() {
            t.unread.observe_for_account(&t.messages, uin);
        }
    }
}
