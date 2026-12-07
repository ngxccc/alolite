use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex as StdMutex;

use tokio::sync::Mutex;

use super::merge_thread_headers;
use super::store_handle::{StoreError, StoreHandle};
use crate::protocol::messaging::polling::{
    collect_cloud_refresh_group_ids, collect_known_preview_ids, finalize_bootstrap_threads,
    get_chat_from_polling, get_cloud_messages, get_last_msgs, get_last_seen,
    snapshot_newest_numeric_ids, CloudMessagesPage, PollBatch, PollState,
};
use crate::protocol::messaging::threads::ArchivedChatControlEvent;
use crate::protocol::messaging::threads::{
    get_pinned_refs, is_generic_thread_name, HiddenChatControlEvent, PinnedControlEvent,
    PinnedThreadRef,
};
use crate::protocol::messaging::unread::{
    get_mute_snapshot, merge_read_points, MuteControlEvent, MuteSnapshot, UnreadState,
};
use crate::protocol::messaging::{PollRealtimeUpdate, Thread};
use crate::protocol::session::{Session, SessionStatus};
use crate::protocol::social::friends::get_friends;
use crate::protocol::social::groups::{get_groups, resolve_thread_names};
use crate::protocol::socket::WsEvent;
use crate::protocol::sync::MobileSyncControlEvent;
use crate::protocol::LastMsgsBatch;

pub(super) trait SyncTransport: Send + Sync {
    fn get_chat_from_polling(
        &self,
        ps: &mut PollState,
    ) -> impl Future<Output = anyhow::Result<PollBatch>> + Send;

    fn get_last_msgs(
        &self,
        thread_ids: &[String],
    ) -> impl Future<Output = anyhow::Result<LastMsgsBatch>> + Send;

    fn get_last_seen(
        &self,
        group_ids: &[String],
        user_ids: &[String],
    ) -> impl Future<Output = anyhow::Result<serde_json::Value>> + Send;

    fn resolve_thread_names(&self, threads: &mut [Thread]) -> impl Future<Output = ()> + Send;

    fn get_friends(&self) -> impl Future<Output = anyhow::Result<Vec<Thread>>> + Send;

    fn get_groups(&self) -> impl Future<Output = anyhow::Result<Vec<Thread>>> + Send;

    fn get_cloud_messages(
        &self,
        conv_id: &str,
        global_msg_id: &str,
        is_old: bool,
        count: u32,
    ) -> impl Future<Output = anyhow::Result<CloudMessagesPage>> + Send;

    fn get_mute_snapshot(
        &self,
        now_unix: i64,
    ) -> impl Future<Output = anyhow::Result<MuteSnapshot>> + Send;

    fn get_pinned_refs(&self) -> impl Future<Output = anyhow::Result<Vec<PinnedThreadRef>>> + Send;

    fn get_contact_aliases(
        &self,
    ) -> impl Future<Output = anyhow::Result<HashMap<String, String>>> + Send;
}

pub(super) struct SessionSyncTransport<'a>(pub(super) &'a Session);

impl SyncTransport for SessionSyncTransport<'_> {
    fn get_chat_from_polling(
        &self,
        ps: &mut PollState,
    ) -> impl Future<Output = anyhow::Result<PollBatch>> + Send {
        get_chat_from_polling(self.0, ps)
    }

    fn get_last_msgs(
        &self,
        thread_ids: &[String],
    ) -> impl Future<Output = anyhow::Result<LastMsgsBatch>> + Send {
        get_last_msgs(self.0, thread_ids)
    }

    fn get_last_seen(
        &self,
        group_ids: &[String],
        user_ids: &[String],
    ) -> impl Future<Output = anyhow::Result<serde_json::Value>> + Send {
        get_last_seen(self.0, group_ids, user_ids)
    }

    fn resolve_thread_names(&self, threads: &mut [Thread]) -> impl Future<Output = ()> + Send {
        resolve_thread_names(self.0, threads)
    }

    fn get_friends(&self) -> impl Future<Output = anyhow::Result<Vec<Thread>>> + Send {
        get_friends(self.0)
    }

    fn get_groups(&self) -> impl Future<Output = anyhow::Result<Vec<Thread>>> + Send {
        get_groups(self.0)
    }

    fn get_cloud_messages(
        &self,
        conv_id: &str,
        global_msg_id: &str,
        is_old: bool,
        count: u32,
    ) -> impl Future<Output = anyhow::Result<CloudMessagesPage>> + Send {
        get_cloud_messages(self.0, conv_id, global_msg_id, is_old, count)
    }

    fn get_mute_snapshot(
        &self,
        now_unix: i64,
    ) -> impl Future<Output = anyhow::Result<MuteSnapshot>> + Send {
        get_mute_snapshot(self.0, now_unix)
    }

    fn get_pinned_refs(&self) -> impl Future<Output = anyhow::Result<Vec<PinnedThreadRef>>> + Send {
        get_pinned_refs(self.0)
    }

    fn get_contact_aliases(
        &self,
    ) -> impl Future<Output = anyhow::Result<HashMap<String, String>>> + Send {
        crate::protocol::social::aliases::fetch_contact_aliases(self.0, 7)
    }
}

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
    pub(super) async fn poll_tick<T: SyncTransport>(
        transport: &T,
        ctx: SyncPollContext<'_>,
    ) -> PollTickOutcome {
        let SyncPollContext {
            store,
            cursor_gate,
            poll_state,
            poll_failures,
            poll_paused_until,
            uin,
            known_threads,
            now_secs,
        } = ctx;
        if now_secs < poll_paused_until.load(Ordering::Relaxed) {
            return PollTickOutcome::Paused;
        }

        let epoch = store.current_epoch();
        if !store.matches_account_epoch(uin, epoch) {
            return PollTickOutcome::StaleEpoch;
        }
        let stored_unreads = store.load_thread_unreads_for(uin).await;
        let mut temp_threads =
            seed_threads_from_known(snapshot_known_threads(known_threads), &stored_unreads, "");

        let mut poll_err: Option<anyhow::Error> = None;
        let mut saw_reset = false;
        let mut has_alias_sync = false;
        let mut has_label_sync = false;
        let mut sync_controls = Vec::new();
        let mut mute_events = Vec::new();
        let mut hidden_chat_events = Vec::new();
        let mut pinned_events = Vec::new();
        let mut archived_chat_events = Vec::new();
        let mut poll_updates = Vec::new();

        // Narrow cursor gate: serialize only `get_chat_from_polling` + monotonic `PollState` commit
        // so slow preview/name-resolution catch-up never starves concurrent polls (INV-6).
        {
            let _cursor_guard = cursor_gate.lock().await;
            for _ in 0..3 {
                if !store.matches_account_epoch(uin, epoch) {
                    return PollTickOutcome::StaleEpoch;
                }
                let mut ps_local = poll_state.lock().await.clone();
                let poll_res = transport.get_chat_from_polling(&mut ps_local).await;
                if poll_res.is_ok() && store.matches_account_epoch(uin, epoch) {
                    poll_state.lock().await.merge_monotonic(&ps_local);
                }
                match poll_res {
                    Ok(batch) => {
                        batch.merge_into(&mut temp_threads);
                        hydrate_missing_unreads(&mut temp_threads, &stored_unreads);
                        batch.merge_read_points_into(&mut temp_threads);
                        if batch.has_reset {
                            saw_reset = true;
                            crate::logger::log_error(
                                "core::poll_once",
                                "getChatFromPolling returned has_reset; running preview sync",
                            );
                        }
                        has_alias_sync |= batch.has_alias_sync;
                        has_label_sync |= batch.has_label_sync;
                        sync_controls.extend(batch.sync_controls);
                        mute_events.extend(batch.mute_events);
                        hidden_chat_events.extend(batch.hidden_chat_events);
                        pinned_events.extend(batch.pinned_events);
                        archived_chat_events.extend(batch.archived_chat_events);
                        poll_updates.extend(batch.poll_updates);
                        if !batch.more && !batch.has_reset {
                            break;
                        }
                    }
                    Err(e) => {
                        poll_err = Some(e);
                        break;
                    }
                }
            }
        }

        if poll_err.is_none() && saw_reset {
            if let Ok(preview_batch) = transport.get_last_msgs(&[]).await {
                preview_batch.merge_into(&mut temp_threads);
                hydrate_missing_unreads(&mut temp_threads, &stored_unreads);
                preview_batch.merge_read_points_into(&mut temp_threads);
            }
        }

        match poll_err {
            Some(e) => {
                if SessionStatus::from_error(&e) == SessionStatus::Expired {
                    poll_failures.store(0, Ordering::Relaxed);
                    poll_paused_until.store(0, Ordering::Relaxed);
                    PollTickOutcome::SessionExpired
                } else {
                    let failures = poll_failures.fetch_add(1, Ordering::Relaxed) + 1;
                    let msg = e.to_string();
                    crate::logger::log_error("core::poll_messages", &msg);
                    if failures >= 3 {
                        let backoff_secs = 5u64 << (failures.saturating_sub(3)).min(1);
                        let pause_until = now_secs + backoff_secs.min(10);
                        poll_paused_until.store(pause_until, Ordering::Relaxed);
                    }
                    PollTickOutcome::TransientError {
                        message: msg,
                        first_failure: failures == 1,
                    }
                }
            }
            None => {
                poll_failures.store(0, Ordering::Relaxed);
                poll_paused_until.store(0, Ordering::Relaxed);
                Self::observe_unreads(&mut temp_threads, uin);
                if !temp_threads.is_empty() {
                    transport.resolve_thread_names(&mut temp_threads).await;
                }
                let ps_snap = poll_state.lock().await.clone();
                let temp_threads = match store
                    .persist_poll_batch_for(uin, epoch, temp_threads, ps_snap)
                    .await
                {
                    Ok(returned) => returned,
                    Err(StoreError::StaleEpoch) => return PollTickOutcome::StaleEpoch,
                    Err(StoreError::Storage(_)) => Vec::new(),
                };
                merge_known_threads(known_threads, &temp_threads);
                PollTickOutcome::Updated {
                    threads: temp_threads,
                    mute_events,
                    hidden_chat_events,
                    pinned_events,
                    archived_chat_events,
                    poll_updates,
                    sync_controls,
                    has_reset: saw_reset,
                    has_alias_sync,
                    has_label_sync,
                }
            }
        }
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "forwards WS ingest epoch, store, and transport state without bundling"
    )]
    pub(super) async fn ingest_ws_event<T: SyncTransport>(
        transport: &T,
        store: &StoreHandle,
        known_threads: &StdMutex<Vec<(String, String, bool)>>,
        uin: &str,
        expected_epoch: u64,
        send2me_id: &str,
        ev: &WsEvent,
        now_unix: i64,
    ) -> WsIngestOutcome {
        if !store.matches_account_epoch(uin, expected_epoch) {
            return WsIngestOutcome {
                threads: Vec::new(),
                mute_events: Vec::new(),
                mute_control_timestamps_ms: HashMap::new(),
                hidden_chat_events: Vec::new(),
                pinned_events: Vec::new(),
                archived_chat_events: Vec::new(),
                poll_updates: Vec::new(),
                sync_controls: Vec::new(),
                has_alias_sync: false,
                has_label_sync: false,
                stale_epoch: true,
            };
        }
        let batch = PollBatch::from_wire(ev.payload.clone(), now_unix);
        let has_more = batch.more;
        let epoch = expected_epoch;
        let mut temp_threads = Vec::new();

        if ev.is_reaction_event() {
            let stored_unreads = store.load_thread_unreads_for(uin).await;
            let mut seeded = seed_threads_from_known(
                snapshot_known_threads(known_threads),
                &stored_unreads,
                send2me_id,
            );
            let mut touched_ids = std::collections::HashSet::new();
            let mut data_node = ev.payload.get("data").unwrap_or(&ev.payload);
            if let Some(inner) = data_node.get("data").filter(|v| v.is_object()) {
                data_node = inner;
            }
            if ev.cmd == crate::protocol::registry::ws::CTRL_PUSH_CLEAR_REACT {
                crate::protocol::messaging::unread::merge_reaction_read_points(
                    &mut seeded,
                    data_node,
                );
                for t in &seeded {
                    if t.unread.fresh {
                        touched_ids.insert(t.id.clone());
                    }
                }
            } else {
                let is_live_push = ev.cmd == crate::protocol::registry::ws::CTRL_PUSH_REACT;
                for react_ev in
                    crate::protocol::messaging::reactions::parse_reaction_events(data_node)
                {
                    let sender = react_ev.sender_id.trim();
                    let remove = react_ev.r_type < 0;
                    let react_icon = if remove {
                        String::new()
                    } else if !react_ev.emoji.trim().is_empty() {
                        react_ev.emoji.trim().to_string()
                    } else {
                        crate::protocol::messaging::reactions::emoji_for_type(react_ev.r_type)
                            .to_string()
                    };
                    let mut target_tid = react_ev.thread_id.trim().to_string();
                    if !target_tid.starts_with('g')
                        && (target_tid.is_empty() || target_tid == "0" || target_tid == uin)
                        && !sender.is_empty()
                        && sender != "0"
                    {
                        target_tid = sender.to_string();
                    }
                    let target_bare = crate::protocol::wire::strip_group_prefix(&target_tid);
                    for t in seeded.iter_mut() {
                        let matched = t.id == target_tid
                            || (t.is_group
                                && crate::protocol::wire::strip_group_prefix(&t.id) == target_bare);
                        if !matched {
                            continue;
                        }
                        let mut resolved_msg_id = react_ev.message_id.clone();
                        match store
                            .apply_incoming_reaction_for(
                                uin,
                                epoch,
                                &t.id,
                                &react_ev.message_id,
                                &react_ev.client_message_id,
                                &react_icon,
                                remove,
                            )
                            .await
                        {
                            Ok(Some(updated_msg)) => {
                                if resolved_msg_id.trim().is_empty() && !updated_msg.id.is_empty() {
                                    resolved_msg_id = updated_msg.id.clone();
                                }
                                if let Some(existing) =
                                    t.messages.iter_mut().find(|m| m.id == updated_msg.id)
                                {
                                    *existing = updated_msg;
                                } else {
                                    t.messages.push(updated_msg);
                                }
                                touched_ids.insert(t.id.clone());
                            }
                            Ok(None) => {}
                            Err(StoreError::StaleEpoch) => {
                                return WsIngestOutcome {
                                    threads: Vec::new(),
                                    mute_events: Vec::new(),
                                    mute_control_timestamps_ms: HashMap::new(),
                                    hidden_chat_events: Vec::new(),
                                    pinned_events: Vec::new(),
                                    archived_chat_events: Vec::new(),
                                    poll_updates: Vec::new(),
                                    sync_controls: Vec::new(),
                                    has_alias_sync: false,
                                    has_label_sync: false,
                                    stale_epoch: true,
                                };
                            }
                            Err(StoreError::Storage(_)) => {}
                        }

                        let ev_ts_secs = if react_ev.ts > 10_000_000_000 {
                            react_ev.ts / 1000
                        } else {
                            react_ev.ts
                        };
                        let is_recent_pull =
                            ev_ts_secs > 0 && now_unix.saturating_sub(ev_ts_secs) <= 300;
                        if (!is_live_push && !is_recent_pull)
                            || remove
                            || sender.is_empty()
                            || sender == "0"
                            || sender == uin
                        {
                            continue;
                        }
                        let is_valid_numeric_id = |s: &str| {
                            let trimmed = s.trim();
                            !trimmed.is_empty()
                                && trimmed != "0"
                                && trimmed.bytes().all(|b| b.is_ascii_digit())
                        };
                        let reaction_id = if is_valid_numeric_id(&react_ev.event_id) {
                            react_ev.event_id.trim().to_string()
                        } else if is_valid_numeric_id(&react_ev.client_event_id) {
                            react_ev.client_event_id.trim().to_string()
                        } else if react_ev.ts > 0 {
                            react_ev.ts.to_string()
                        } else {
                            continue;
                        };
                        let candidate = crate::protocol::messaging::unread::UnreadReactionState {
                            msg_id: resolved_msg_id,
                            client_msg_id: react_ev.client_message_id.clone(),
                            reaction_id,
                            react_icon: react_icon.clone(),
                            sender_name: None,
                        };
                        if t.unread.record_unread_reaction(candidate) {
                            touched_ids.insert(t.id.clone());
                        }
                    }
                }
            }
            if !touched_ids.is_empty() {
                temp_threads = seeded
                    .into_iter()
                    .filter(|t| touched_ids.contains(&t.id))
                    .collect();
                if let Err(StoreError::StaleEpoch) = store
                    .persist_ws_batch_for(
                        uin,
                        epoch,
                        temp_threads.clone(),
                        ev.ws_cursor_snapshot.clone(),
                    )
                    .await
                {
                    return WsIngestOutcome {
                        threads: Vec::new(),
                        mute_events: Vec::new(),
                        mute_control_timestamps_ms: HashMap::new(),
                        hidden_chat_events: Vec::new(),
                        pinned_events: Vec::new(),
                        archived_chat_events: Vec::new(),
                        poll_updates: Vec::new(),
                        sync_controls: Vec::new(),
                        has_alias_sync: false,
                        has_label_sync: false,
                        stale_epoch: true,
                    };
                }
            } else if ev.ws_cursor_snapshot.is_some()
                && !has_more
                && matches!(
                    store
                        .persist_ws_batch_for(
                            uin,
                            epoch,
                            Vec::new(),
                            ev.ws_cursor_snapshot.clone(),
                        )
                        .await,
                    Err(StoreError::StaleEpoch)
                )
            {
                return WsIngestOutcome {
                    threads: Vec::new(),
                    mute_events: Vec::new(),
                    mute_control_timestamps_ms: HashMap::new(),
                    hidden_chat_events: Vec::new(),
                    pinned_events: Vec::new(),
                    archived_chat_events: Vec::new(),
                    poll_updates: Vec::new(),
                    sync_controls: Vec::new(),
                    has_alias_sync: false,
                    has_label_sync: false,
                    stale_epoch: true,
                };
            }
        } else if ev.is_chat_ish() {
            let stored_unreads = store.load_thread_unreads_for(uin).await;
            temp_threads = seed_threads_from_known(
                snapshot_known_threads(known_threads),
                &stored_unreads,
                send2me_id,
            );
            batch.merge_into(&mut temp_threads);
            hydrate_missing_unreads(&mut temp_threads, &stored_unreads);
            batch.merge_read_points_into(&mut temp_threads);
            Self::observe_unreads(&mut temp_threads, uin);

            if !temp_threads.is_empty() {
                transport.resolve_thread_names(&mut temp_threads).await;
                temp_threads = match store
                    .persist_ws_batch_for(uin, epoch, temp_threads, ev.ws_cursor_snapshot.clone())
                    .await
                {
                    Ok(returned) => returned,
                    Err(StoreError::StaleEpoch) => {
                        return WsIngestOutcome {
                            threads: Vec::new(),
                            mute_events: Vec::new(),
                            mute_control_timestamps_ms: HashMap::new(),
                            hidden_chat_events: Vec::new(),
                            pinned_events: Vec::new(),
                            archived_chat_events: Vec::new(),
                            poll_updates: Vec::new(),
                            sync_controls: Vec::new(),
                            has_alias_sync: false,
                            has_label_sync: false,
                            stale_epoch: true,
                        };
                    }
                    Err(StoreError::Storage(_)) => Vec::new(),
                };
                merge_known_threads(known_threads, &temp_threads);
            } else if ev.ws_cursor_snapshot.is_some()
                && !has_more
                && matches!(
                    store
                        .persist_ws_batch_for(
                            uin,
                            epoch,
                            Vec::new(),
                            ev.ws_cursor_snapshot.clone(),
                        )
                        .await,
                    Err(StoreError::StaleEpoch)
                )
            {
                return WsIngestOutcome {
                    threads: Vec::new(),
                    mute_events: Vec::new(),
                    mute_control_timestamps_ms: HashMap::new(),
                    hidden_chat_events: Vec::new(),
                    pinned_events: Vec::new(),
                    archived_chat_events: Vec::new(),
                    poll_updates: Vec::new(),
                    sync_controls: Vec::new(),
                    has_alias_sync: false,
                    has_label_sync: false,
                    stale_epoch: true,
                };
            }
        } else if ev.ws_cursor_snapshot.is_some()
            && !has_more
            && matches!(
                store
                    .persist_ws_batch_for(uin, epoch, Vec::new(), ev.ws_cursor_snapshot.clone())
                    .await,
                Err(StoreError::StaleEpoch)
            )
        {
            return WsIngestOutcome {
                threads: Vec::new(),
                mute_events: Vec::new(),
                mute_control_timestamps_ms: HashMap::new(),
                hidden_chat_events: Vec::new(),
                pinned_events: Vec::new(),
                archived_chat_events: Vec::new(),
                poll_updates: Vec::new(),
                sync_controls: Vec::new(),
                has_alias_sync: false,
                has_label_sync: false,
                stale_epoch: true,
            };
        }

        let mute_control_timestamps_ms =
            crate::protocol::messaging::unread::extract_mute_control_timestamps_ms(&ev.payload);
        WsIngestOutcome {
            threads: temp_threads,
            mute_events: batch.mute_events,
            mute_control_timestamps_ms,
            hidden_chat_events: batch.hidden_chat_events,
            pinned_events: batch.pinned_events,
            archived_chat_events: batch.archived_chat_events,
            poll_updates: batch.poll_updates,
            sync_controls: batch.sync_controls,
            has_alias_sync: batch.has_alias_sync,
            has_label_sync: batch.has_label_sync,
            stale_epoch: false,
        }
    }

    pub(super) async fn refresh_threads<T: SyncTransport>(
        transport: &T,
        ctx: SyncRefreshContext<'_>,
        mut on_progress: impl FnMut(&str),
    ) -> RefreshOutcome {
        let SyncRefreshContext {
            store,
            cursor_gate,
            poll_state,
            known_threads,
            uin,
            send2me_id,
            now_unix,
            reload_poll_state_always,
        } = ctx;
        let epoch = store.current_epoch();
        if !store.matches_account_epoch(uin, epoch) {
            return RefreshOutcome {
                threads: Vec::new(),
                errors: Vec::new(),
                mutes: None,
                mute_snapshot: None,
                pinned: None,
                aliases: None,
                mute_events: Vec::new(),
                hidden_chat_events: Vec::new(),
                pinned_events: Vec::new(),
                archived_chat_events: Vec::new(),
                sync_controls: Vec::new(),
                stale_epoch: true,
            };
        }
        on_progress("⏳ Đang làm mới danh bạ & nhóm từ máy chủ Zalo (1/3)…");
        let start_delete_seq = store.delete_seq();
        let mut list = store.load_cached_threads_for(uin).await;
        let mut errors = Vec::new();

        match transport.get_friends().await {
            Ok(friends) => merge_thread_headers(&mut list, friends, false),
            Err(e) => {
                crate::logger::log_error("core::refresh_friends", &e.to_string());
                errors.push(format!("Danh bạ: {e}"));
            }
        }

        on_progress("⏳ Đang tải danh sách nhóm Zalo (2/3)…");
        match transport.get_groups().await {
            Ok(groups) => merge_thread_headers(&mut list, groups, true),
            Err(e) => {
                crate::logger::log_error("core::refresh_groups", &e.to_string());
                errors.push(format!("Nhóm: {e}"));
            }
        }

        store
            .preload_account_history_for(uin, &mut list, StoreHandle::PRELOAD_MSGS)
            .await;

        on_progress(&format!(
            "⏳ Đang làm mới tin nhắn cho {} hội thoại (3/3)…",
            list.len()
        ));

        let mut saw_reset = false;
        let mut poll_err: Option<anyhow::Error> = None;
        let mut mute_events = Vec::new();
        let mut hidden_chat_events = Vec::new();
        let mut pinned_events = Vec::new();
        let mut archived_chat_events = Vec::new();
        let mut sync_controls = Vec::new();
        // Narrow cursor gate: released before slow `get_last_msgs` / `get_cloud_messages` /
        // `resolve_thread_names` catch-up so live `poll_once` ticks are never starved (INV-6).
        {
            let _cursor_guard = cursor_gate.lock().await;
            let mut fresh_ps = if reload_poll_state_always {
                let mut loaded = store.load_poll_state_for(uin).await.unwrap_or_default();
                let current = poll_state.lock().await.clone();
                loaded.merge_monotonic(&current);
                loaded
            } else {
                let mut ps = poll_state.lock().await.clone();
                if ps.last_action_id == "1" {
                    if let Some(loaded) = store.load_poll_state_for(uin).await {
                        ps.merge_monotonic(&loaded);
                    }
                }
                ps
            };
            for _ in 0..3 {
                if !store.matches_account_epoch(uin, epoch) {
                    return RefreshOutcome {
                        threads: Vec::new(),
                        errors,
                        mutes: None,
                        mute_snapshot: None,
                        pinned: None,
                        aliases: None,
                        mute_events: Vec::new(),
                        hidden_chat_events: Vec::new(),
                        pinned_events: Vec::new(),
                        archived_chat_events: Vec::new(),
                        sync_controls: Vec::new(),
                        stale_epoch: true,
                    };
                }
                let mut ps_local = fresh_ps.clone();
                match transport.get_chat_from_polling(&mut ps_local).await {
                    Ok(batch) => {
                        fresh_ps.merge_monotonic(&ps_local);
                        batch.merge_into(&mut list);
                        batch.merge_read_points_into(&mut list);
                        if batch.has_reset {
                            saw_reset = true;
                            crate::logger::log_error(
                                "polling::poll_new_messages",
                                "getChatFromPolling returned has_reset; using preview sync fallback",
                            );
                        }
                        sync_controls.extend(batch.sync_controls);
                        mute_events.extend(batch.mute_events);
                        hidden_chat_events.extend(batch.hidden_chat_events);
                        pinned_events.extend(batch.pinned_events);
                        archived_chat_events.extend(batch.archived_chat_events);
                        if !batch.more && !batch.has_reset {
                            break;
                        }
                    }
                    Err(e) => {
                        poll_err = Some(e);
                        break;
                    }
                }
            }
            if poll_err.is_none() && store.matches_account_epoch(uin, epoch) {
                poll_state.lock().await.merge_monotonic(&fresh_ps);
            }
        }

        if let Some(ref e) = poll_err {
            crate::logger::log_error("core::refresh_poll", &e.to_string());
            errors.push(format!("Tin nhắn: {e}"));
        }

        let pre_preview_newest = snapshot_newest_numeric_ids(&list);
        if let Ok(preview_batch) = transport.get_last_msgs(&[]).await {
            preview_batch.merge_into(&mut list);
            preview_batch.merge_read_points_into(&mut list);
        }
        let known_ids = collect_known_preview_ids(&list);
        for chunk in known_ids.chunks(25) {
            if let Ok(preview_batch) = transport.get_last_msgs(chunk).await {
                preview_batch.merge_into(&mut list);
                preview_batch.merge_read_points_into(&mut list);
            }
        }

        if !send2me_id.is_empty()
            && (saw_reset
                || list
                    .iter()
                    .find(|t| t.id == send2me_id)
                    .is_none_or(|t| t.messages.is_empty()))
        {
            if let Ok(cm_page) = transport
                .get_cloud_messages(send2me_id, "0", false, 50)
                .await
            {
                if let Some(t) = list.iter_mut().find(|t| t.id == send2me_id) {
                    cm_page.merge_into_thread(t);
                } else {
                    cm_page.merge_into_threads(&mut list);
                }
            }
        }

        let target_group_ids =
            collect_cloud_refresh_group_ids(&list, saw_reset, &pre_preview_newest);
        for gid in target_group_ids {
            if let Ok(cm_page) = transport.get_cloud_messages(&gid, "0", false, 50).await {
                if let Some(t) = list.iter_mut().find(|t| t.id == gid) {
                    cm_page.merge_into_thread(t);
                }
            }
        }

        transport.resolve_thread_names(&mut list).await;
        for t in list.iter_mut() {
            t.unread.observe(&t.messages);
        }
        let mut unread_group_ids = Vec::new();
        let mut unread_user_ids = Vec::new();
        for t in &list {
            if !t.unread.has_badge() {
                continue;
            }
            if t.is_group {
                let bare = crate::protocol::wire::strip_group_prefix(&t.id);
                if !bare.is_empty() {
                    unread_group_ids.push(bare.to_string());
                }
            } else if t.id != send2me_id && !t.id.is_empty() {
                unread_user_ids.push(t.id.clone());
            }
        }
        if !unread_group_ids.is_empty() || !unread_user_ids.is_empty() {
            let g_chunks: Vec<&[String]> = unread_group_ids.chunks(50).collect();
            let u_chunks: Vec<&[String]> = unread_user_ids.chunks(50).collect();
            let batch_count = g_chunks.len().max(u_chunks.len());
            for idx in 0..batch_count {
                let g_slice = g_chunks.get(idx).copied().unwrap_or(&[]);
                let u_slice = u_chunks.get(idx).copied().unwrap_or(&[]);
                match transport.get_last_seen(g_slice, u_slice).await {
                    Ok(raw) => merge_read_points(&mut list, &raw),
                    Err(e) => {
                        crate::logger::log_error("core::get_last_seen", &e.to_string());
                    }
                }
            }
        }
        finalize_bootstrap_threads(&mut list, uin);
        let aliases = match transport.get_contact_aliases().await {
            Ok(map) => {
                crate::protocol::social::aliases::apply_contact_aliases_to_threads(
                    &mut list, &map, send2me_id,
                );
                for t in list.iter_mut() {
                    let is_cloud = !send2me_id.is_empty() && t.id == send2me_id;
                    if !t.is_group
                        && !is_cloud
                        && !t.name.contains("Cloud của tôi")
                        && !map.contains_key(&t.id)
                        && !t.name.is_empty()
                        && !is_generic_thread_name(&t.name)
                    {
                        if !t.presentation.last_outgoing
                            && (t.presentation.last_sender_id.is_empty()
                                || t.presentation.last_sender_id == t.id)
                        {
                            t.presentation.last_sender = t.name.clone();
                        }
                        for msg in &mut t.messages {
                            if !msg.is_outgoing && msg.sender_id.as_deref() == Some(t.id.as_str()) {
                                msg.sender = t.name.clone();
                            }
                        }
                    }
                }
                Some(map)
            }
            Err(e) => {
                crate::logger::log_error("core::refresh_aliases", &e.to_string());
                None
            }
        };

        let (mutes, mute_snapshot) = match transport.get_mute_snapshot(now_unix).await {
            Ok(mute_snap) => {
                mute_snap.merge_into(&mut list);
                let mutes = mute_snap.authoritative.then(|| mute_snap.mutes.clone());
                (mutes, Some(mute_snap))
            }
            Err(e) => {
                crate::logger::log_error("core::get_mute_snapshot", &e.to_string());
                (None, None)
            }
        };
        let pinned = match transport.get_pinned_refs().await {
            Ok(pinned_refs) => {
                apply_pinned_refs_to_threads(&pinned_refs, &mut list);
                Some(pinned_refs)
            }
            Err(e) => {
                crate::logger::log_error("core::refresh_pinned", &e.to_string());
                None
            }
        };

        let deleted_in_flight = store.deleted_aliases_since(start_delete_seq);
        if !deleted_in_flight.is_empty() {
            list.retain(|t| !deleted_in_flight.iter().any(|alias| alias == &t.id));
        }
        let deleted_msgs_in_flight = store.deleted_messages_since(start_delete_seq);
        if !deleted_msgs_in_flight.is_empty() {
            for t in &mut list {
                for (alias, msg_id, ts) in &deleted_msgs_in_flight {
                    if alias == &t.id {
                        crate::storage::thread_cache::strip_message_from_thread(t, msg_id, *ts);
                    }
                }
            }
        }

        let ps_to_persist = if poll_err.is_none() && store.matches_account_epoch(uin, epoch) {
            Some(poll_state.lock().await.clone())
        } else {
            None
        };
        let list = match store
            .persist_refresh_for(uin, epoch, list, ps_to_persist)
            .await
        {
            Ok(returned) => returned,
            Err(StoreError::StaleEpoch) => {
                return RefreshOutcome {
                    threads: Vec::new(),
                    errors,
                    mutes: None,
                    mute_snapshot: None,
                    pinned: None,
                    aliases: None,
                    mute_events: Vec::new(),
                    hidden_chat_events: Vec::new(),
                    pinned_events: Vec::new(),
                    archived_chat_events: Vec::new(),
                    sync_controls: Vec::new(),
                    stale_epoch: true,
                };
            }
            Err(StoreError::Storage(_)) => Vec::new(),
        };

        // Monotonic merge preserves threads added concurrently via `handle_ws_event_at_epoch` (INV-6).
        merge_known_threads(known_threads, &list);

        RefreshOutcome {
            threads: list,
            errors,
            mutes,
            mute_snapshot,
            pinned,
            aliases,
            mute_events,
            hidden_chat_events,
            pinned_events,
            archived_chat_events,
            sync_controls,
            stale_epoch: false,
        }
    }

    // Filters to active/fresh threads and advances each thread's Read point (INV-6).
    pub(super) fn observe_unreads(threads: &mut Vec<Thread>, uin: &str) {
        threads.retain(|t| !t.messages.is_empty() || t.unread.fresh);
        for t in threads.iter_mut() {
            t.unread.observe_for_account(&t.messages, uin);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, VecDeque};
    use std::sync::Mutex as StdMutex;

    use serde_json::json;

    use super::*;
    use crate::protocol::session::SessionError;
    use crate::storage::MessageStore;

    struct FakeSyncTransport {
        poll_results: StdMutex<VecDeque<anyhow::Result<PollBatch>>>,
        last_msgs_results: StdMutex<VecDeque<anyhow::Result<LastMsgsBatch>>>,
        last_msgs_calls: AtomicU32,
        last_seen_results: StdMutex<VecDeque<anyhow::Result<serde_json::Value>>>,
        last_seen_calls: AtomicU32,
        resolved_names: StdMutex<Vec<(String, String)>>,
        friends_result: StdMutex<Option<anyhow::Result<Vec<Thread>>>>,
        groups_result: StdMutex<Option<anyhow::Result<Vec<Thread>>>>,
        cloud_results: StdMutex<HashMap<String, CloudMessagesPage>>,
        mute_result: StdMutex<Option<anyhow::Result<MuteSnapshot>>>,
        pinned_result: StdMutex<Option<anyhow::Result<Vec<PinnedThreadRef>>>>,
        aliases_result: StdMutex<Option<anyhow::Result<HashMap<String, String>>>>,
        on_poll: StdMutex<Option<Box<dyn FnMut() + Send>>>,
    }

    impl FakeSyncTransport {
        fn new(
            poll_results: Vec<anyhow::Result<PollBatch>>,
            last_msgs_results: Vec<anyhow::Result<LastMsgsBatch>>,
        ) -> Self {
            Self {
                poll_results: StdMutex::new(poll_results.into()),
                last_msgs_results: StdMutex::new(last_msgs_results.into()),
                last_msgs_calls: AtomicU32::new(0),
                last_seen_results: StdMutex::new(VecDeque::new()),
                last_seen_calls: AtomicU32::new(0),
                resolved_names: StdMutex::new(Vec::new()),
                friends_result: StdMutex::new(None),
                groups_result: StdMutex::new(None),
                cloud_results: StdMutex::new(HashMap::new()),
                mute_result: StdMutex::new(None),
                pinned_result: StdMutex::new(None),
                aliases_result: StdMutex::new(None),
                on_poll: StdMutex::new(None),
            }
        }
    }

    impl SyncTransport for FakeSyncTransport {
        async fn get_chat_from_polling(&self, ps: &mut PollState) -> anyhow::Result<PollBatch> {
            if let Some(cb) = self.on_poll.lock().unwrap().as_mut() {
                cb();
            }
            let next = self
                .poll_results
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| Ok(PollBatch::from_wire(json!({}), 0)));
            if next.is_ok() {
                ps.last_action_id = "999".to_string();
            }
            next
        }

        async fn get_last_msgs(&self, _thread_ids: &[String]) -> anyhow::Result<LastMsgsBatch> {
            self.last_msgs_calls.fetch_add(1, Ordering::Relaxed);
            self.last_msgs_results
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| Ok(LastMsgsBatch::new(json!({}))))
        }

        async fn get_last_seen(
            &self,
            _group_ids: &[String],
            _user_ids: &[String],
        ) -> anyhow::Result<serde_json::Value> {
            self.last_seen_calls.fetch_add(1, Ordering::Relaxed);
            self.last_seen_results
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| Ok(json!({})))
        }

        async fn resolve_thread_names(&self, threads: &mut [Thread]) {
            let map = self.resolved_names.lock().unwrap();
            for t in threads.iter_mut() {
                if let Some((_, name)) = map.iter().find(|(id, _)| id == &t.id) {
                    t.name = name.clone();
                }
            }
        }

        async fn get_friends(&self) -> anyhow::Result<Vec<Thread>> {
            self.friends_result
                .lock()
                .unwrap()
                .take()
                .unwrap_or_else(|| Ok(Vec::new()))
        }

        async fn get_groups(&self) -> anyhow::Result<Vec<Thread>> {
            self.groups_result
                .lock()
                .unwrap()
                .take()
                .unwrap_or_else(|| Ok(Vec::new()))
        }

        async fn get_cloud_messages(
            &self,
            conv_id: &str,
            _global_msg_id: &str,
            _is_old: bool,
            _count: u32,
        ) -> anyhow::Result<CloudMessagesPage> {
            Ok(self
                .cloud_results
                .lock()
                .unwrap()
                .remove(conv_id)
                .unwrap_or_else(|| CloudMessagesPage::from_wire(json!({}))))
        }

        async fn get_mute_snapshot(&self, now_unix: i64) -> anyhow::Result<MuteSnapshot> {
            self.mute_result
                .lock()
                .unwrap()
                .take()
                .unwrap_or_else(|| Ok(MuteSnapshot::from_wire(json!({}), now_unix)))
        }

        async fn get_pinned_refs(&self) -> anyhow::Result<Vec<PinnedThreadRef>> {
            self.pinned_result
                .lock()
                .unwrap()
                .take()
                .unwrap_or_else(|| Ok(Vec::new()))
        }

        async fn get_contact_aliases(&self) -> anyhow::Result<HashMap<String, String>> {
            self.aliases_result
                .lock()
                .unwrap()
                .take()
                .unwrap_or_else(|| Ok(HashMap::new()))
        }
    }

    fn test_store(tag: &str, uin: &str) -> (tempfile::TempDir, String, StoreHandle) {
        let dir = tempfile::tempdir().unwrap();
        let db_str = dir
            .path()
            .join(format!("sync_pipe_{tag}.db"))
            .to_string_lossy()
            .into_owned();
        let store = StoreHandle::new(
            crate::common::data_dir::AppPaths::new(dir.path()),
            Some(db_str.clone()),
            uin,
        );
        (dir, db_str, store)
    }

    fn wire_msg(msg_id: &str, uid_from: &str, id_to: &str, ts_ms: i64) -> serde_json::Value {
        json!({
            "msgId": msg_id,
            "uidFrom": uid_from,
            "idTo": id_to,
            "content": format!("msg {msg_id}"),
            "msgType": "webchat",
            "ts": ts_ms.to_string(),
            "dName": "Alice"
        })
    }

    #[tokio::test]
    async fn poll_tick_persists_messages_unread_and_poll_cursor_when_batch_arrives_inv6() {
        let (_dir, db_str, store) = test_store("inv6", "uin_test");
        store
            .persist_threads(vec![Thread {
                id: "peer_1".into(),
                name: "peer_1".into(),
                ..Default::default()
            }])
            .await;
        store.mark_thread_seen("peer_1", "1000").await;
        let cursor_gate = Mutex::new(());
        let poll_state = Mutex::new(PollState::default());
        let failures = AtomicU32::new(0);
        let paused = AtomicU64::new(0);
        let known_threads = StdMutex::new(vec![("peer_1".into(), "peer_1".into(), false)]);

        let batch = PollBatch::from_wire(
            json!({
                "data": {
                    "msgs": [wire_msg("1001", "peer_1", "peer_1", 1_700_000_000_000)],
                    "more": 0
                }
            }),
            100,
        );
        let transport = FakeSyncTransport::new(vec![Ok(batch)], vec![]);
        *transport.resolved_names.lock().unwrap() = vec![("peer_1".into(), "Alice".into())];

        let outcome = MessageSyncPipeline::poll_tick(
            &transport,
            SyncPollContext {
                store: &store,
                cursor_gate: &cursor_gate,
                poll_state: &poll_state,
                poll_failures: &failures,
                poll_paused_until: &paused,
                uin: "uin_test",
                known_threads: &known_threads,
                now_secs: 100,
            },
        )
        .await;

        match outcome {
            PollTickOutcome::Updated { threads, .. } => {
                assert_eq!(threads.len(), 1);
                assert_eq!(threads[0].name, "Alice");
                assert!(threads[0].unread.unread_ids.contains("1001")); // (INV-6)
            }
            _ => panic!("expected Updated outcome"),
        }

        let stored_msgs = store.messages_for("peer_1", 10).await.unwrap();
        assert_eq!(stored_msgs.len(), 1); // (INV-6)
        assert_eq!(stored_msgs[0].msg_id, "1001"); // (INV-6)

        let ms = MessageStore::open(&db_str).unwrap();
        let ps = ms
            .load_poll_state()
            .unwrap()
            .expect("poll_state persisted atomically"); // (INV-6)
        assert_eq!(ps.last_action_id, "999"); // (INV-6)
        drop(ms);
        assert_eq!(
            known_threads.lock().unwrap().as_slice(),
            &[("peer_1".into(), "Alice".into(), false)]
        );
    }

    #[tokio::test]
    async fn poll_tick_recovers_via_get_last_msgs_when_has_reset_is_true() {
        let (_dir, _db_str, store) = test_store("reset", "uin_reset");
        let cursor_gate = Mutex::new(());
        let poll_state = Mutex::new(PollState::default());
        let failures = AtomicU32::new(0);
        let paused = AtomicU64::new(0);
        let known_threads = StdMutex::new(Vec::new());

        let reset_batch = PollBatch::from_wire(
            json!({
                "data": {
                    "resetLastActionId": "1",
                    "more": 0
                }
            }),
            100,
        );
        let fallback_batch = LastMsgsBatch::new(json!({
            "data": [{
                "idTo": "peer_2",
                "message": wire_msg("2002", "peer_2", "peer_2", 1_700_000_001_000)
            }]
        }));
        let transport = FakeSyncTransport::new(vec![Ok(reset_batch)], vec![Ok(fallback_batch)]);

        let outcome = MessageSyncPipeline::poll_tick(
            &transport,
            SyncPollContext {
                store: &store,
                cursor_gate: &cursor_gate,
                poll_state: &poll_state,
                poll_failures: &failures,
                poll_paused_until: &paused,
                uin: "uin_reset",
                known_threads: &known_threads,
                now_secs: 100,
            },
        )
        .await;

        assert_eq!(transport.last_msgs_calls.load(Ordering::Relaxed), 1);
        assert!(
            matches!(outcome, PollTickOutcome::Updated { ref threads, .. } if threads.len() == 1)
        );
        assert_eq!(store.messages_for("peer_2", 10).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn poll_tick_backs_off_when_transient_errors_repeat() {
        let (_dir, _db_str, store) = test_store("backoff", "uin_err");
        let cursor_gate = Mutex::new(());
        let poll_state = Mutex::new(PollState::default());
        let failures = AtomicU32::new(0);
        let paused = AtomicU64::new(0);
        let known_threads = StdMutex::new(Vec::new());

        let transport = FakeSyncTransport::new(
            vec![
                Err(anyhow::anyhow!("HTTP 400")),
                Err(anyhow::anyhow!("HTTP 400")),
                Err(anyhow::anyhow!("HTTP 400")),
            ],
            vec![],
        );

        let o1 = MessageSyncPipeline::poll_tick(
            &transport,
            SyncPollContext {
                store: &store,
                cursor_gate: &cursor_gate,
                poll_state: &poll_state,
                poll_failures: &failures,
                poll_paused_until: &paused,
                uin: "uin_err",
                known_threads: &known_threads,
                now_secs: 100,
            },
        )
        .await;
        assert!(matches!(
            o1,
            PollTickOutcome::TransientError {
                first_failure: true,
                ..
            }
        ));

        let o2 = MessageSyncPipeline::poll_tick(
            &transport,
            SyncPollContext {
                store: &store,
                cursor_gate: &cursor_gate,
                poll_state: &poll_state,
                poll_failures: &failures,
                poll_paused_until: &paused,
                uin: "uin_err",
                known_threads: &known_threads,
                now_secs: 101,
            },
        )
        .await;
        assert!(matches!(
            o2,
            PollTickOutcome::TransientError {
                first_failure: false,
                ..
            }
        ));

        let o3 = MessageSyncPipeline::poll_tick(
            &transport,
            SyncPollContext {
                store: &store,
                cursor_gate: &cursor_gate,
                poll_state: &poll_state,
                poll_failures: &failures,
                poll_paused_until: &paused,
                uin: "uin_err",
                known_threads: &known_threads,
                now_secs: 102,
            },
        )
        .await;
        assert!(matches!(
            o3,
            PollTickOutcome::TransientError {
                first_failure: false,
                ..
            }
        ));
        assert_eq!(paused.load(Ordering::Relaxed), 107);

        let o_paused = MessageSyncPipeline::poll_tick(
            &transport,
            SyncPollContext {
                store: &store,
                cursor_gate: &cursor_gate,
                poll_state: &poll_state,
                poll_failures: &failures,
                poll_paused_until: &paused,
                uin: "uin_err",
                known_threads: &known_threads,
                now_secs: 105,
            },
        )
        .await;
        assert!(matches!(o_paused, PollTickOutcome::Paused));
    }

    #[tokio::test]
    async fn poll_tick_resets_backoff_when_session_expires() {
        let (_dir, _db_str, store) = test_store("expired", "uin_exp");
        let cursor_gate = Mutex::new(());
        let poll_state = Mutex::new(PollState::default());
        let failures = AtomicU32::new(3);
        let paused = AtomicU64::new(50);
        let known_threads = StdMutex::new(Vec::new());

        let transport =
            FakeSyncTransport::new(vec![Err(SessionError::new(600, "expired").into())], vec![]);

        let o_exp = MessageSyncPipeline::poll_tick(
            &transport,
            SyncPollContext {
                store: &store,
                cursor_gate: &cursor_gate,
                poll_state: &poll_state,
                poll_failures: &failures,
                poll_paused_until: &paused,
                uin: "uin_exp",
                known_threads: &known_threads,
                now_secs: 110,
            },
        )
        .await;
        assert!(matches!(o_exp, PollTickOutcome::SessionExpired));
        assert_eq!(failures.load(Ordering::Relaxed), 0);
        assert_eq!(paused.load(Ordering::Relaxed), 0);
    }

    #[tokio::test]
    async fn ws_ingest_hydrates_unreads_observes_inv6_resolves_names_and_updates_known_threads() {
        use crate::protocol::registry::ws;
        use crate::protocol::socket::{WsEvent, WsQueueState};

        let (_dir, _db_str, store) = test_store("ws_inv6", "uin_ws");
        store
            .persist_threads(vec![Thread {
                id: "peer_1".into(),
                name: "peer_1".into(),
                ..Default::default()
            }])
            .await;
        store.mark_thread_seen("peer_1", "1000").await;

        let known_threads = StdMutex::new(vec![("peer_1".into(), "peer_1".into(), false)]);
        let transport = FakeSyncTransport::new(vec![], vec![]);
        *transport.resolved_names.lock().unwrap() = vec![
            ("peer_1".into(), "Alice".into()),
            ("peer_2".into(), "Bob".into()),
        ];

        let mut ws_cursor = WsQueueState::default();
        ws_cursor.update_from_payload(510, 1, &json!({ "data": { "lastActionId": "88001" } }));
        let ev = WsEvent {
            cmd: ws::PUSH_MSG_1_1,
            sub_cmd: 0,
            version: 1,
            payload: json!({
                "data": {
                    "msgs": [
                        wire_msg("1001", "peer_1", "peer_1", 1_700_000_002_000),
                        wire_msg("2001", "peer_2", "peer_2", 1_700_000_003_000)
                    ]
                }
            }),
            ws_cursor_snapshot: Some(ws_cursor.clone()),
        };

        let epoch = store.current_epoch();
        let outcome = MessageSyncPipeline::ingest_ws_event(
            &transport,
            &store,
            &known_threads,
            "uin_ws",
            epoch,
            "",
            &ev,
            100,
        )
        .await;

        assert!(!outcome.stale_epoch);
        let t1 = outcome
            .threads
            .iter()
            .find(|t| t.id == "peer_1")
            .expect("peer_1 updated");
        assert_eq!(t1.name, "Alice");
        assert!(t1.unread.unread_ids.contains("1001")); // (INV-6)

        let t2 = outcome
            .threads
            .iter()
            .find(|t| t.id == "peer_2")
            .expect("peer_2 discovered");
        assert_eq!(t2.name, "Bob");

        let stored_p1 = store.messages_for("peer_1", 10).await.unwrap();
        assert_eq!(stored_p1.len(), 1); // (INV-6)
        assert_eq!(stored_p1[0].msg_id, "1001"); // (INV-6)
        assert_eq!(store.load_ws_queue_state_for("uin_ws").await, ws_cursor); // (INV-6)

        let kt = known_threads.lock().unwrap().clone();
        assert!(kt.contains(&("peer_1".into(), "Alice".into(), false)));
        assert!(kt.contains(&("peer_2".into(), "Bob".into(), false)));
    }

    #[tokio::test]
    async fn refresh_threads_unifies_roster_poll_cloud_mute_unreads_and_known_threads() {
        use crate::protocol::messaging::polling::CloudMessagesPage;
        use crate::protocol::messaging::unread::MuteSnapshot;

        let (_dir, _db_str, store) = test_store("refresh", "uin_refresh");
        store
            .persist_threads(vec![Thread {
                id: "peer_1".into(),
                name: "peer_1".into(),
                ..Default::default()
            }])
            .await;
        store.mark_thread_seen("peer_1", "1000").await;

        let cursor_gate = Mutex::new(());
        let poll_state = Mutex::new(PollState::default());
        let known_threads = StdMutex::new(Vec::new());

        let reset_batch = PollBatch::from_wire(
            json!({
                "data": {
                    "msgs": [wire_msg("1001", "peer_1", "peer_1", 1_700_000_005_000)],
                    "resetLastActionId": "1",
                    "more": 0
                }
            }),
            200,
        );
        let fallback_batch = LastMsgsBatch::new(json!({
            "data": [{
                "idTo": "g12345",
                "isGroup": 1,
                "message": wire_msg("3001", "member_1", "g12345", 1_700_000_006_000)
            }]
        }));
        let transport = FakeSyncTransport::new(vec![Ok(reset_batch)], vec![Ok(fallback_batch)]);
        *transport.friends_result.lock().unwrap() = Some(Ok(vec![Thread {
            id: "peer_1".into(),
            name: "Alice".into(),
            ..Default::default()
        }]));
        *transport.groups_result.lock().unwrap() = Some(Ok(vec![Thread {
            id: "g12345".into(),
            name: "Nhóm g12345".into(),
            is_group: true,
            ..Default::default()
        }]));
        *transport.cloud_results.lock().unwrap() = HashMap::from([
            (
                "send2me_1".to_string(),
                CloudMessagesPage::from_wire(json!({
                    "data": {
                        "msgs": [wire_msg("4000", "uin_refresh", "send2me_1", 1_700_000_004_000)]
                    }
                })),
            ),
            (
                "g12345".to_string(),
                CloudMessagesPage::from_wire(json!({
                    "data": {
                        "msgs": [wire_msg("3000", "member_1", "g12345", 1_700_000_005_500)]
                    }
                })),
            ),
        ]);
        *transport.mute_result.lock().unwrap() = Some(Ok(MuteSnapshot::from_wire(
            json!({
                "data": {
                    "chatEntries": [],
                    "groupChatEntries": [{ "id": "12345", "duration": -1 }]
                }
            }),
            200,
        )));
        *transport.resolved_names.lock().unwrap() = vec![("g12345".into(), "Core Team".into())];

        let outcome = MessageSyncPipeline::refresh_threads(
            &transport,
            SyncRefreshContext {
                store: &store,
                cursor_gate: &cursor_gate,
                poll_state: &poll_state,
                known_threads: &known_threads,
                uin: "uin_refresh",
                send2me_id: "send2me_1",
                now_unix: 200,
                reload_poll_state_always: true,
            },
            |_| {},
        )
        .await;

        assert!(!outcome.stale_epoch);
        assert!(outcome.errors.is_empty());
        let p1 = outcome
            .threads
            .iter()
            .find(|t| t.id == "peer_1")
            .expect("peer_1 present");
        assert!(p1.unread.unread_ids.contains("1001")); // (INV-6)

        let grp = outcome
            .threads
            .iter()
            .find(|t| t.id == "g12345")
            .expect("group present");
        assert_eq!(grp.name, "Core Team");
        assert!(grp.unread.muted);
        assert!(grp.messages.iter().any(|m| m.id == "3000"));
        assert!(grp.messages.iter().any(|m| m.id == "3001"));

        let cloud = outcome
            .threads
            .iter()
            .find(|t| t.id == "send2me_1")
            .expect("send2me present");
        assert_eq!(cloud.messages.len(), 1);

        let kt = known_threads.lock().unwrap().clone();
        assert!(kt.contains(&("peer_1".into(), "Alice".into(), false)));
        assert!(kt.contains(&("g12345".into(), "Core Team".into(), true)));
        assert_eq!(
            store
                .load_poll_state_for("uin_refresh")
                .await
                .unwrap()
                .last_action_id,
            "999"
        ); // (INV-6)
    }

    #[tokio::test]
    async fn poll_batch_and_ws_ingest_reject_stale_epoch_via_run_epoch_guarded() {
        let (_dir, _db_str, store) = test_store("epoch_guard", "uin_a");
        let stale_epoch = store.current_epoch();
        store.switch_account("uin_b");

        let res = store
            .persist_poll_batch_for(
                "uin_a",
                stale_epoch,
                vec![Thread {
                    id: "t1".into(),
                    name: "Alice".into(),
                    ..Default::default()
                }],
                PollState::default(),
            )
            .await;
        assert!(matches!(res, Err(StoreError::StaleEpoch))); // (INV-3)

        let valid_epoch = store.current_epoch();
        let ok_res = store
            .persist_poll_batch_for(
                "uin_b",
                valid_epoch,
                vec![Thread {
                    id: "t2".into(),
                    name: "Bob".into(),
                    ..Default::default()
                }],
                PollState {
                    last_action_id: "777".into(),
                    ..Default::default()
                },
            )
            .await;
        assert!(ok_res.is_ok()); // (INV-3)
        assert_eq!(
            store
                .load_poll_state_for("uin_b")
                .await
                .unwrap()
                .last_action_id,
            "777"
        );

        let cursor_gate = Mutex::new(());
        let poll_state = Mutex::new(PollState::default());
        let failures = AtomicU32::new(0);
        let paused = AtomicU64::new(0);
        let known_threads = StdMutex::new(Vec::new());
        let store_hook = store.clone();
        let batch = PollBatch::from_wire(
            json!({
                "data": {
                    "msgs": [wire_msg("3001", "peer_x", "peer_x", 1_700_000_009_000)],
                    "more": 0
                }
            }),
            120,
        );
        let transport = FakeSyncTransport::new(vec![Ok(batch)], vec![]);
        *transport.on_poll.lock().unwrap() = Some(Box::new(move || {
            store_hook.switch_account("uin_c");
        }));

        let stale_outcome = MessageSyncPipeline::poll_tick(
            &transport,
            SyncPollContext {
                store: &store,
                cursor_gate: &cursor_gate,
                poll_state: &poll_state,
                poll_failures: &failures,
                poll_paused_until: &paused,
                uin: "uin_b",
                known_threads: &known_threads,
                now_secs: 120,
            },
        )
        .await;
        assert!(matches!(stale_outcome, PollTickOutcome::StaleEpoch)); // (INV-3)
        assert!(known_threads.lock().unwrap().is_empty());

        // Stale-account WS ingest at an outdated epoch or mismatched UIN must drop silently.
        let stale_ws_epoch = store.current_epoch();
        store.switch_account("uin_d");
        let stale_ws_ev = WsEvent {
            cmd: crate::protocol::registry::ws::PUSH_MSG_1_1,
            sub_cmd: 0,
            version: 1,
            payload: json!({
                "data": {
                    "msgs": [wire_msg("4001", "peer_leak", "peer_leak", 1_700_000_010_000)]
                }
            }),
            ws_cursor_snapshot: None,
        };
        let ws_outcome = MessageSyncPipeline::ingest_ws_event(
            &transport,
            &store,
            &known_threads,
            "uin_c",
            stale_ws_epoch,
            "",
            &stale_ws_ev,
            130,
        )
        .await;
        assert!(ws_outcome.stale_epoch);
        assert!(ws_outcome.threads.is_empty());
        assert!(known_threads.lock().unwrap().is_empty());
        assert!(store
            .messages_for("peer_leak", 10)
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn refresh_threads_syncs_server_pinned_and_clears_unpinned_threads() {
        let (_dir, _db, store) = test_store("pin_sync", "me");
        let cursor_gate = Mutex::new(());
        let poll_state = Mutex::new(PollState::default());
        let known = StdMutex::new(Vec::new());

        let mut prev_pinned = Thread {
            id: "u_old_pin".into(),
            name: "Was Pinned".into(),
            ..Default::default()
        };
        prev_pinned.presentation.pinned = true;
        let mut peer_new_pin = Thread {
            id: "u_new_pin".into(),
            name: "Now Pinned".into(),
            ..Default::default()
        };
        peer_new_pin.presentation.pinned = false;
        let grp_pin = Thread {
            id: "g555".into(),
            name: "Pinned Group".into(),
            is_group: true,
            ..Default::default()
        };
        store
            .persist_refresh_for(
                "me",
                store.current_epoch(),
                vec![prev_pinned, peer_new_pin, grp_pin],
                None,
            )
            .await
            .unwrap();

        let transport = FakeSyncTransport {
            friends_result: StdMutex::new(Some(Ok(vec![
                Thread {
                    id: "u_old_pin".into(),
                    name: "Was Pinned".into(),
                    ..Default::default()
                },
                Thread {
                    id: "u_new_pin".into(),
                    name: "Now Pinned".into(),
                    ..Default::default()
                },
            ]))),
            groups_result: StdMutex::new(Some(Ok(vec![Thread {
                id: "g555".into(),
                name: "Pinned Group".into(),
                is_group: true,
                ..Default::default()
            }]))),
            pinned_result: StdMutex::new(Some(Ok(vec![
                PinnedThreadRef {
                    thread_id: "u_new_pin".into(),
                    is_group: false,
                },
                PinnedThreadRef {
                    thread_id: "555".into(),
                    is_group: true,
                },
            ]))),
            ..FakeSyncTransport::new(Vec::new(), Vec::new())
        };

        let outcome = MessageSyncPipeline::refresh_threads(
            &transport,
            SyncRefreshContext {
                store: &store,
                cursor_gate: &cursor_gate,
                poll_state: &poll_state,
                known_threads: &known,
                uin: "me",
                send2me_id: "",
                now_unix: 1_700_000_000,
                reload_poll_state_always: false,
            },
            |_| {},
        )
        .await;

        assert!(!outcome.stale_epoch);
        let by_id: HashMap<&str, bool> = outcome
            .threads
            .iter()
            .map(|t| (t.id.as_str(), t.presentation.pinned))
            .collect();
        assert_eq!(by_id.get("u_old_pin"), Some(&false));
        assert_eq!(by_id.get("u_new_pin"), Some(&true));
        assert_eq!(by_id.get("g555"), Some(&true));
        assert_eq!(outcome.pinned.as_ref().map(Vec::len), Some(2));

        let mut collision_threads = vec![
            Thread {
                id: "555".into(),
                name: "User 555".into(),
                is_group: false,
                ..Default::default()
            },
            Thread {
                id: "555".into(),
                name: "Group 555".into(),
                is_group: true,
                ..Default::default()
            },
        ];
        apply_pinned_refs_to_threads(
            &[PinnedThreadRef {
                thread_id: "555".into(),
                is_group: true,
            }],
            &mut collision_threads,
        );
        assert!(!collision_threads[0].presentation.pinned);
        assert!(collision_threads[1].presentation.pinned);
    }

    #[tokio::test]
    async fn refresh_threads_applies_contact_aliases_to_threads_and_messages() {
        let (_dir, _db_str, store) = test_store("aliases", "uin_alias");
        let cursor_gate = Mutex::new(());
        let poll_state = Mutex::new(PollState::default());
        let known_threads = StdMutex::new(Vec::new());
        let transport = FakeSyncTransport::new(vec![], vec![]);
        *transport.friends_result.lock().unwrap() = Some(Ok(vec![Thread {
            id: "1001".into(),
            name: "Nguyen Van A".into(),
            ..Default::default()
        }]));
        *transport.aliases_result.lock().unwrap() = Some(Ok(HashMap::from([(
            "1001".to_string(),
            "Anh Minh".to_string(),
        )])));

        let outcome = MessageSyncPipeline::refresh_threads(
            &transport,
            SyncRefreshContext {
                store: &store,
                cursor_gate: &cursor_gate,
                poll_state: &poll_state,
                known_threads: &known_threads,
                uin: "uin_alias",
                send2me_id: "",
                now_unix: 100,
                reload_poll_state_always: false,
            },
            |_| {},
        )
        .await;

        assert!(!outcome.stale_epoch);
        assert_eq!(
            outcome
                .aliases
                .as_ref()
                .and_then(|m| m.get("1001"))
                .map(String::as_str),
            Some("Anh Minh")
        );
        assert_eq!(outcome.threads[0].name, "Anh Minh");
    }

    #[tokio::test]
    async fn ingest_ws_event_propagates_has_alias_sync_flag() {
        let (_dir, _db_str, store) = test_store("ws_alias", "uin_ws");
        let known_threads = StdMutex::new(Vec::new());
        let transport = FakeSyncTransport::new(vec![], vec![]);
        let ev = WsEvent {
            version: 1,
            cmd: 601,
            sub_cmd: 0,
            payload: json!({
                "data": {
                    "alias": [{"act_type": "alias", "act": "{}"}]
                }
            }),
            ws_cursor_snapshot: None,
        };
        let outcome = MessageSyncPipeline::ingest_ws_event(
            &transport,
            &store,
            &known_threads,
            "uin_ws",
            store.current_epoch(),
            "",
            &ev,
            100,
        )
        .await;
        assert!(outcome.has_alias_sync);
        assert!(!outcome.stale_epoch);
    }

    #[tokio::test]
    async fn refresh_threads_releases_cursor_gate_before_slow_catchup_and_preserves_monotonic_poll_and_ws_threads(
    ) {
        use std::sync::Arc;
        use tokio::sync::Notify;

        struct StagedRefreshTransport {
            entered_last_msgs: Arc<Notify>,
            resume_last_msgs: Arc<Notify>,
            first_last_msgs: std::sync::atomic::AtomicBool,
        }

        impl SyncTransport for StagedRefreshTransport {
            async fn get_chat_from_polling(&self, ps: &mut PollState) -> anyhow::Result<PollBatch> {
                ps.last_action_id = "100".to_string();
                Ok(PollBatch::from_wire(json!({ "data": { "more": 0 } }), 100))
            }

            async fn get_last_msgs(&self, _thread_ids: &[String]) -> anyhow::Result<LastMsgsBatch> {
                if !self
                    .first_last_msgs
                    .swap(true, std::sync::atomic::Ordering::SeqCst)
                {
                    self.entered_last_msgs.notify_one();
                    self.resume_last_msgs.notified().await;
                }
                Ok(LastMsgsBatch::new(json!({})))
            }

            async fn get_last_seen(
                &self,
                _group_ids: &[String],
                _user_ids: &[String],
            ) -> anyhow::Result<serde_json::Value> {
                Ok(json!({}))
            }

            async fn resolve_thread_names(&self, _threads: &mut [Thread]) {}

            async fn get_friends(&self) -> anyhow::Result<Vec<Thread>> {
                Ok(vec![Thread {
                    id: "peer_refresh".into(),
                    name: "Alice".into(),
                    ..Default::default()
                }])
            }

            async fn get_groups(&self) -> anyhow::Result<Vec<Thread>> {
                Ok(Vec::new())
            }

            async fn get_cloud_messages(
                &self,
                _conv_id: &str,
                _global_msg_id: &str,
                _is_old: bool,
                _count: u32,
            ) -> anyhow::Result<CloudMessagesPage> {
                Ok(CloudMessagesPage::from_wire(json!({})))
            }

            async fn get_mute_snapshot(&self, now_unix: i64) -> anyhow::Result<MuteSnapshot> {
                Ok(MuteSnapshot::from_wire(json!({}), now_unix))
            }

            async fn get_pinned_refs(&self) -> anyhow::Result<Vec<PinnedThreadRef>> {
                Ok(Vec::new())
            }

            async fn get_contact_aliases(&self) -> anyhow::Result<HashMap<String, String>> {
                Ok(HashMap::new())
            }
        }

        let (_dir, _db_str, store) = test_store("narrow_gate", "uin_gate");
        let cursor_gate = Arc::new(Mutex::new(()));
        let poll_state = Arc::new(Mutex::new(PollState::default()));
        let known_threads = Arc::new(StdMutex::new(Vec::new()));
        let entered = Arc::new(Notify::new());
        let resume = Arc::new(Notify::new());

        let refresh_transport = Arc::new(StagedRefreshTransport {
            entered_last_msgs: Arc::clone(&entered),
            resume_last_msgs: Arc::clone(&resume),
            first_last_msgs: std::sync::atomic::AtomicBool::new(false),
        });

        let store_r = store.clone();
        let gate_r = Arc::clone(&cursor_gate);
        let ps_r = Arc::clone(&poll_state);
        let kt_r = Arc::clone(&known_threads);
        let transport_r = Arc::clone(&refresh_transport);
        let refresh_handle = tokio::spawn(async move {
            MessageSyncPipeline::refresh_threads(
                transport_r.as_ref(),
                SyncRefreshContext {
                    store: &store_r,
                    cursor_gate: &gate_r,
                    poll_state: &ps_r,
                    known_threads: &kt_r,
                    uin: "uin_gate",
                    send2me_id: "",
                    now_unix: 1_700_000_000,
                    reload_poll_state_always: false,
                },
                |_| {},
            )
            .await
        });

        // Wait until `refresh_threads` has finished `get_chat_from_polling` (cursor 100)
        // and entered slow `get_last_msgs` catch-up.
        entered.notified().await;

        // `cursor_gate` must already be released so a live `poll_tick` is NOT starved and can advance to 999.
        let failures = AtomicU32::new(0);
        let paused = AtomicU64::new(0);
        let live_poll_transport = FakeSyncTransport::new(
            vec![Ok(PollBatch::from_wire(
                json!({
                    "data": {
                        "msgs": [wire_msg("5001", "peer_poll", "peer_poll", 1_700_000_001_000)],
                        "more": 0
                    }
                }),
                100,
            ))],
            vec![],
        );
        let poll_outcome = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            MessageSyncPipeline::poll_tick(
                &live_poll_transport,
                SyncPollContext {
                    store: &store,
                    cursor_gate: &cursor_gate,
                    poll_state: &poll_state,
                    poll_failures: &failures,
                    poll_paused_until: &paused,
                    uin: "uin_gate",
                    known_threads: &known_threads,
                    now_secs: 100,
                },
            ),
        )
        .await
        .expect("poll_tick must not be starved while refresh_threads runs get_last_msgs");
        assert!(matches!(poll_outcome, PollTickOutcome::Updated { .. }));
        assert_eq!(poll_state.lock().await.last_action_id, "999"); // (INV-6)

        // Concurrently ingest a WS event adding a new thread while `refresh_threads` is still running.
        let ws_ev = WsEvent {
            cmd: crate::protocol::registry::ws::PUSH_MSG_1_1,
            sub_cmd: 0,
            version: 1,
            payload: json!({
                "data": {
                    "msgs": [wire_msg("5002", "peer_ws", "peer_ws", 1_700_000_002_000)]
                }
            }),
            ws_cursor_snapshot: None,
        };
        let ws_outcome = MessageSyncPipeline::ingest_ws_event(
            &live_poll_transport,
            &store,
            &known_threads,
            "uin_gate",
            store.current_epoch(),
            "",
            &ws_ev,
            101,
        )
        .await;
        assert!(!ws_outcome.stale_epoch);

        // Now let `refresh_threads` finish its slow catch-up and persist.
        resume.notify_one();
        let refresh_outcome = refresh_handle.await.unwrap();
        assert!(!refresh_outcome.stale_epoch);

        // Neither in-memory nor persisted `PollState` may regress from 999 back to 100 (INV-6).
        assert_eq!(poll_state.lock().await.last_action_id, "999"); // (INV-6)
        assert_eq!(
            store
                .load_poll_state_for("uin_gate")
                .await
                .unwrap()
                .last_action_id,
            "999"
        ); // (INV-6)

        // Monotonic `known_threads` merge must preserve both the refresh thread and concurrent WS/poll additions (INV-6).
        let kt = known_threads.lock().unwrap().clone();
        assert!(kt.iter().any(|(id, _, _)| id == "peer_refresh")); // (INV-6)
        assert!(kt.iter().any(|(id, _, _)| id == "peer_ws")); // (INV-6)
        assert!(kt.iter().any(|(id, _, _)| id == "peer_poll")); // (INV-6)
    }

    #[tokio::test]
    async fn ingest_ws_event_live_reaction_612_updates_message_reactions_and_unread_reaction_for_1_1_peer(
    ) {
        let dir = tempfile::tempdir().unwrap();
        let store = StoreHandle::new(
            crate::AppPaths::new(dir.path()),
            Some(":memory:".into()),
            "my_uin",
        );
        let epoch = store.current_epoch();
        let seed_thread = Thread {
            id: "peer_42".into(),
            name: "An".into(),
            messages: vec![crate::protocol::ChatMessage {
                id: "m_100".into(),
                client_message_id: "c_100".into(),
                sender: "Me".into(),
                text: "Hello".into(),
                ts: 1_700_000_100_000,
                is_outgoing: true,
                ..Default::default()
            }],
            ..Default::default()
        };
        store
            .persist_ws_batch_for("my_uin", epoch, vec![seed_thread], None)
            .await
            .unwrap();

        let known_threads = StdMutex::new(vec![("peer_42".to_string(), "An".to_string(), false)]);
        let transport = FakeSyncTransport::new(Vec::new(), Vec::new());
        let ws_ev = WsEvent {
            cmd: crate::protocol::registry::ws::CTRL_PUSH_REACT,
            sub_cmd: 0,
            version: 1,
            payload: serde_json::json!({
                "error_code": 0,
                "data": {
                    "reacts": [{
                        "uidFrom": "peer_42",
                        "idTo": "my_uin",
                        "msgId": "9001",
                        "ts": "1700000200000",
                        "content": r#"{"rType":5,"rIcon":"/-heart","rMsg":[{"gMsgID":"m_100","cMsgID":"c_100"}]}"#
                    }]
                }
            }),
            ws_cursor_snapshot: None,
        };

        let outcome = MessageSyncPipeline::ingest_ws_event(
            &transport,
            &store,
            &known_threads,
            "my_uin",
            epoch,
            "",
            &ws_ev,
            1_700_000_200,
        )
        .await;

        assert!(!outcome.stale_epoch);
        assert_eq!(outcome.threads.len(), 1);
        let t = &outcome.threads[0];
        assert_eq!(t.id, "peer_42");
        let ur = t
            .unread
            .unread_reaction
            .as_ref()
            .expect("unread_reaction set");
        assert_eq!(ur.msg_id, "m_100");
        assert_eq!(ur.reaction_id, "9001");
        assert_eq!(ur.react_icon, "❤️");
        assert_eq!(t.messages.len(), 1);
        assert_eq!(t.messages[0].id, "m_100");
        assert_eq!(t.messages[0].reactions, vec!["❤️".to_string()]);
    }

    #[tokio::test]
    async fn ingest_ws_event_clear_unreads_504_and_524_clears_unread_counts() {
        let (_dir, _db_str, store) = test_store("ws_clear_unreads", "my_uin");
        let epoch = store.current_epoch();
        let known_threads = StdMutex::new(vec![
            ("peer_1".to_string(), "Alice".to_string(), false),
            ("g900".to_string(), "Group 900".to_string(), true),
        ]);
        let transport = FakeSyncTransport::new(vec![], vec![]);

        let mut peer_unread = UnreadState::default();
        peer_unread.advance_seen("100");
        let mut peer = Thread {
            id: "peer_1".into(),
            name: "Alice".into(),
            messages: vec![crate::protocol::messaging::ChatMessage {
                id: "101".into(),
                sender: "Alice".into(),
                sender_id: Some("peer_1".into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        peer.unread = peer_unread;
        peer.unread.observe(&peer.messages);
        assert_eq!(peer.unread.count(), 1);

        let mut group_unread = UnreadState::default();
        group_unread.advance_seen("200");
        let mut group = Thread {
            id: "g900".into(),
            name: "Group 900".into(),
            is_group: true,
            messages: vec![crate::protocol::messaging::ChatMessage {
                id: "201".into(),
                sender: "Bob".into(),
                sender_id: Some("peer_2".into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        group.unread = group_unread;
        group.unread.observe(&group.messages);
        assert_eq!(group.unread.count(), 1);

        store
            .persist_refresh_for("my_uin", epoch, vec![peer, group], None)
            .await
            .unwrap();

        let ev_1_1 = WsEvent {
            cmd: crate::protocol::registry::ws::CLEAR_UNREADS_1_1,
            sub_cmd: 0,
            version: 1,
            payload: json!({
                "data": {
                    "clearUnreads": [
                        { "idTo": "peer_1", "lastMsgId": "101", "isGroup": 0 }
                    ]
                }
            }),
            ws_cursor_snapshot: None,
        };
        assert!(ev_1_1.is_chat_ish());
        let outcome_1_1 = MessageSyncPipeline::ingest_ws_event(
            &transport,
            &store,
            &known_threads,
            "my_uin",
            epoch,
            "",
            &ev_1_1,
            1_700_000_300,
        )
        .await;
        let updated_peer = outcome_1_1
            .threads
            .iter()
            .find(|t| t.id == "peer_1")
            .unwrap();
        assert_eq!(updated_peer.unread.count(), 0); // (INV-6)

        let ev_group = WsEvent {
            cmd: crate::protocol::registry::ws::CLEAR_UNREADS_GROUP,
            sub_cmd: 0,
            version: 1,
            payload: json!({
                "data": {
                    "clearUnreads": [
                        { "idTo": "900", "lastMsgId": "201", "isGroup": 1 }
                    ]
                }
            }),
            ws_cursor_snapshot: None,
        };
        assert!(ev_group.is_chat_ish());
        let outcome_group = MessageSyncPipeline::ingest_ws_event(
            &transport,
            &store,
            &known_threads,
            "my_uin",
            epoch,
            "",
            &ev_group,
            1_700_000_301,
        )
        .await;
        let updated_group = outcome_group
            .threads
            .iter()
            .find(|t| t.id == "g900")
            .unwrap();
        assert_eq!(updated_group.unread.count(), 0); // (INV-6)
    }

    #[tokio::test]
    async fn refresh_threads_syncs_read_points_via_get_last_seen_for_unread_threads() {
        let (_dir, _db_str, store) = test_store("refresh_last_seen", "my_uin");
        let epoch = store.current_epoch();
        let known_threads = StdMutex::new(Vec::new());
        let poll_state = Mutex::new(PollState::default());
        let cursor_gate = Mutex::new(());

        let mut peer_unread = UnreadState::default();
        peer_unread.advance_seen("100");
        let mut peer = Thread {
            id: "peer_1".into(),
            name: "Alice".into(),
            messages: vec![crate::protocol::messaging::ChatMessage {
                id: "101".into(),
                sender: "Alice".into(),
                sender_id: Some("peer_1".into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        peer.unread = peer_unread;
        peer.unread.observe(&peer.messages);
        assert_eq!(peer.unread.count(), 1);

        let mut group_unread = UnreadState::default();
        group_unread.advance_seen("200");
        let mut group = Thread {
            id: "g900".into(),
            name: "Group 900".into(),
            is_group: true,
            messages: vec![crate::protocol::messaging::ChatMessage {
                id: "201".into(),
                sender: "Bob".into(),
                sender_id: Some("peer_2".into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        group.unread = group_unread;
        group.unread.observe(&group.messages);
        assert_eq!(group.unread.count(), 1);

        store
            .persist_refresh_for("my_uin", epoch, vec![peer, group], None)
            .await
            .unwrap();

        let transport = FakeSyncTransport::new(vec![], vec![]);
        transport
            .last_seen_results
            .lock()
            .unwrap()
            .push_back(Ok(json!({
                "error_code": 0,
                "data": serde_json::to_string(&json!({
                    "clearUnreadInfo": [
                        { "idTo": "peer_1", "lastMsgId": "101", "isGroup": 0 },
                        { "idTo": "900", "lastMsgId": "201", "isGroup": 1 }
                    ]
                })).unwrap()
            })));

        let outcome = MessageSyncPipeline::refresh_threads(
            &transport,
            SyncRefreshContext {
                store: &store,
                cursor_gate: &cursor_gate,
                poll_state: &poll_state,
                known_threads: &known_threads,
                uin: "my_uin",
                send2me_id: "",
                now_unix: 1_700_000_400,
                reload_poll_state_always: false,
            },
            |_| {},
        )
        .await;

        assert_eq!(transport.last_seen_calls.load(Ordering::Relaxed), 1);
        let refreshed_peer = outcome.threads.iter().find(|t| t.id == "peer_1").unwrap();
        let refreshed_group = outcome.threads.iter().find(|t| t.id == "g900").unwrap();
        assert_eq!(refreshed_peer.unread.count(), 0); // (INV-6)
        assert_eq!(refreshed_group.unread.count(), 0); // (INV-6)
    }
}
