//! WebSocket event dispatch and group control handling.

use std::sync::Arc;

use super::super::sync_pipeline::{MessageSyncPipeline, SessionSyncTransport};
use super::super::threads::prefs::SyncControlEffects;
use super::super::CoreEngine;
use crate::core::events::CoreEvent;
use alolite_common::clock::unix_now;
use alolite_protocol::messaging::attachments::dispatch_file_done_controls;
use alolite_protocol::messaging::Thread;
use alolite_protocol::session::Session;

impl CoreEngine {
    #[cfg(test)]
    pub(in crate::core::engine) async fn handle_ws_event(
        self: &Arc<Self>,
        s_snap: &Session,
        ev: alolite_protocol::socket::WsEvent,
    ) {
        let epoch = self.store.current_epoch();
        self.handle_ws_event_at_epoch(s_snap, epoch, ev).await;
    }

    pub(in crate::core::engine) async fn handle_ws_event_at_epoch(
        self: &Arc<Self>,
        s_snap: &Session,
        expected_epoch: u64,
        ev: alolite_protocol::socket::WsEvent,
    ) {
        let uin = s_snap
            .login
            .as_ref()
            .map(|l| l.uin.as_str())
            .unwrap_or_default();
        if !self.store.matches_account_epoch(uin, expected_epoch) {
            return;
        }
        let data_node = ev.payload.get("data").unwrap_or(&ev.payload);
        dispatch_file_done_controls(s_snap, data_node);
        for typing_ev in
            alolite_protocol::messaging::unread::parse_typing_events(ev.cmd, data_node, uin)
        {
            self.emit(CoreEvent::TypingStatusReceived {
                thread_id: typing_ev.thread_id,
                sender_id: typing_ev.sender_id,
                is_group: typing_ev.is_group,
                is_typing: typing_ev.is_typing,
            });
        }
        for delivery_ev in alolite_protocol::messaging::unread::parse_delivery_status_events(
            ev.cmd, data_node, uin,
        ) {
            self.store
                .update_delivery_watermark(
                    uin,
                    expected_epoch,
                    delivery_ev.thread_id.clone(),
                    delivery_ev.msg_id.clone(),
                    delivery_ev.delivery,
                )
                .await;
            self.emit(CoreEvent::MessageDeliveryUpdated {
                thread_id: delivery_ev.thread_id,
                msg_id: delivery_ev.msg_id,
                delivery: delivery_ev.delivery,
                seen_uids: delivery_ev.seen_uids,
                delivered_uids: delivery_ev.delivered_uids,
            });
        }

        if ev.is_voip_ish() {
            for item in alolite_protocol::wire::iter_control_items(data_node) {
                let signal = alolite_protocol::call::CallSignalWireData::from_value(item);
                if signal.signal_code().is_some() {
                    self.handle_voip_signal(s_snap, signal).await;
                }
            }
        }

        self.handle_group_ws_controls(uin, expected_epoch, data_node)
            .await;

        let send2me_id = s_snap
            .login
            .as_ref()
            .map(|l| l.send2me_id.as_str())
            .unwrap_or_default();
        let transport = SessionSyncTransport(s_snap);
        let mut outcome = MessageSyncPipeline::ingest_ws_event(
            &transport,
            &self.store,
            &self.known_threads,
            uin,
            expected_epoch,
            send2me_id,
            &ev,
            unix_now(),
        )
        .await;

        if outcome.stale_epoch
            || !self
                .apply_sync_control_effects(
                    s_snap,
                    uin,
                    expected_epoch,
                    SyncControlEffects {
                        sync_aliases_from_server: outcome.has_alias_sync,
                        sync_labels_from_server: outcome.has_label_sync,
                        pinned_events: outcome.pinned_events,
                        hidden_chat_events: outcome.hidden_chat_events,
                        archived_chat_events: outcome.archived_chat_events,
                        mute_events: outcome.mute_events,
                        mute_control_timestamps_ms: outcome.mute_control_timestamps_ms,
                        sync_controls: outcome.sync_controls,
                        ..Default::default()
                    },
                )
                .await
        {
            return;
        }
        if !outcome.poll_updates.is_empty() && self.store.matches_account_epoch(uin, expected_epoch)
        {
            self.emit_poll_realtime_updates(outcome.poll_updates);
        }
        if !outcome.threads.is_empty() && self.store.matches_account_epoch(uin, expected_epoch) {
            self.apply_cached_aliases_to_threads(&mut outcome.threads, send2me_id);
            if !ev.is_reaction_event() {
                self.dispatch_autoreplies(s_snap, &outcome.threads).await;
            }
            if self.store.matches_account_epoch(uin, expected_epoch) {
                let ws_threads: Vec<Thread> = if ev.is_reaction_event() {
                    Vec::new()
                } else {
                    outcome
                        .threads
                        .iter()
                        .filter(|t| !t.messages.is_empty())
                        .cloned()
                        .collect()
                };
                self.emit(CoreEvent::ThreadsUpdated(outcome.threads));
                if !ws_threads.is_empty() {
                    if !s_snap.privacy.block_delivered() {
                        let engine = Arc::clone(self);
                        let sess_ack = s_snap.clone();
                        let ack_targets: Vec<(String, bool, String)> = ws_threads
                            .iter()
                            .filter_map(|t| {
                                t.messages
                                    .iter()
                                    .rev()
                                    .find(|m| !m.is_outgoing && !m.id.is_empty())
                                    .map(|m| (t.id.clone(), t.is_group, m.id.clone()))
                            })
                            .collect();
                        if !ack_targets.is_empty() {
                            let ack_sem = self.lifecycle.delivery_ack_semaphore();
                            match ack_sem.try_acquire_owned() {
                                Ok(permit) => {
                                    let account_rx = self.lifecycle.account_rx();
                                    self.lifecycle.spawn_account(async move {
                                        let _permit = permit;
                                        for (tid, is_group, mid) in ack_targets {
                                            if *account_rx.borrow() {
                                                break;
                                            }
                                            let meta = engine
                                                .store
                                                .get_message_by_id(&mid)
                                                .await
                                                .map(|sm| {
                                                    alolite_protocol::messaging::unread::SeenMessageMeta::from_stored(
                                                        &sm.msg_type,
                                                        &sm.sender_id,
                                                        sm.ts,
                                                        &sm.raw_json,
                                                    )
                                                });
                                            if *account_rx.borrow() {
                                                break;
                                            }
                                            if let Err(err) = alolite_protocol::messaging::unread::send_delivered_v2_with_meta(
                                                &sess_ack,
                                                &tid,
                                                is_group,
                                                &mid,
                                                meta.as_ref(),
                                            )
                                            .await
                                            {
                                                alolite_common::logger::log_error(
                                                    "messaging",
                                                    &format!("send_delivered_v2: {err}"),
                                                );
                                            }
                                        }
                                    });
                                }
                                Err(_) => {
                                    alolite_common::logger::log_tag(
                                        "messaging",
                                        alolite_common::logger::LogLevel::Debug,
                                        "delivery ACK concurrency cap reached; dropping excess ACK batch",
                                    );
                                }
                            }
                        }
                    }
                    self.emit(CoreEvent::WsMessagesReceived(ws_threads));
                }
            }
        }
    }

    async fn handle_group_ws_controls(
        &self,
        uin: &str,
        expected_epoch: u64,
        data_node: &serde_json::Value,
    ) {
        if !self.store.matches_account_epoch(uin, expected_epoch) {
            return;
        }
        for item in alolite_protocol::wire::iter_control_items(data_node) {
            let act_type = item
                .get("act_type")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            if act_type != "group" {
                continue;
            }
            let act = item.get("act").and_then(|v| v.as_str()).unwrap_or_default();
            let parsed_data;
            let data = match item.get("data") {
                Some(serde_json::Value::String(raw)) => {
                    parsed_data = serde_json::from_str::<serde_json::Value>(raw)
                        .unwrap_or(serde_json::Value::Null);
                    &parsed_data
                }
                Some(val) => val,
                None => continue,
            };
            let gid = alolite_protocol::wire::field_str(
                data.get("groupId").or_else(|| data.get("group_id")),
            )
            .unwrap_or_default();
            if gid.is_empty() {
                continue;
            }
            let key = alolite_protocol::messaging::ThreadKey::group(&gid);
            if key.is_empty() {
                continue;
            }
            let canonical_id = key.canonical_id();
            let self_affected = data
                .get("updateMembers")
                .and_then(|v| v.as_array())
                .is_some_and(|arr| {
                    arr.iter().any(|m| {
                        alolite_protocol::wire::field_str(m.get("id")).is_some_and(|id| id == uin)
                    })
                });
            if act == "disperse" || (matches!(act, "remove_member" | "leave") && self_affected) {
                self.remove_dispersed_or_left_group(uin, expected_epoch, &canonical_id)
                    .await;
            } else {
                self.refresh_group_thread(&canonical_id).await;
            }
        }
    }
}
