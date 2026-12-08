use std::collections::HashMap;
use std::sync::Mutex as StdMutex;

use super::transport::SyncTransport;
use super::{
    hydrate_missing_unreads, merge_known_threads, seed_threads_from_known, snapshot_known_threads,
    MessageSyncPipeline, WsIngestOutcome,
};
use crate::core::engine::store_handle::{StoreError, StoreHandle};
use crate::protocol::messaging::polling::PollBatch;
use crate::protocol::socket::WsEvent;

impl MessageSyncPipeline {
    #[allow(
        clippy::too_many_arguments,
        reason = "forwards WS ingest epoch, store, and transport state without bundling"
    )]
    pub(in crate::core::engine) async fn ingest_ws_event<T: SyncTransport>(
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
}
