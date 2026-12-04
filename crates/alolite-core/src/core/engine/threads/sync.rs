use std::sync::atomic::Ordering;
use std::sync::Arc;

use anyhow::Result;

use super::apply_synced_profile;
use crate::clock::unix_now;
use crate::core::engine::lifecycle::AtomicFlagGuard;
use crate::core::engine::store_handle::StoreHandle;
use crate::core::engine::sync_pipeline::{
    MessageSyncPipeline, PollTickOutcome, SessionSyncTransport, SyncPollContext, SyncRefreshContext,
};
use crate::core::engine::CoreEngine;
use crate::core::events::CoreEvent;
use crate::protocol::messaging::polling::{get_cloud_messages, get_last_msgs};
use crate::protocol::messaging::threads::{fetch_pinned_topics, is_generic_thread_name};
use crate::protocol::messaging::Thread;
use crate::protocol::session::{Session, SessionStatus};
use crate::protocol::social::groups::resolve_thread_names;
use crate::protocol::sync::{
    fetch_phone_messages, fetch_thread_history, format_phone_sync_final_message, SyncState,
};
use crate::storage::MessageCursor;

async fn compose_sync_thread(
    s: &Session,
    sync_state: &SyncState,
    store: &StoreHandle,
    epoch: u64,
    t: &mut Thread,
) -> Result<usize> {
    let id = t.id.clone();
    let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
    if !store.matches_account_epoch(&uin, epoch) {
        return Err(anyhow::Error::from(
            crate::core::engine::store_handle::StoreError::StaleEpoch,
        ));
    }
    let cursor = store.oldest_message_id_for(&uin, &id).await?;
    fetch_thread_history(s, sync_state, t, &cursor, move |snapshot| {
        let store_p = store.clone();
        let uin_p = uin.clone();
        let snap = snapshot.clone();
        async move {
            store_p
                .persist_thread_snapshot_for(&uin_p, epoch, snap)
                .await
                .map_err(anyhow::Error::from)
        }
    })
    .await
}

impl CoreEngine {
    pub async fn refresh_threads(self: &Arc<Self>, manual: bool) {
        let mut s = self.session_snapshot();
        let start_epoch = self.store.current_epoch();
        let start_sek = s.zpw_sek.clone();
        let start_uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
        // Skip the probe entirely when there is nothing usable: no `login`, or a session
        // the server already refused in a previous run (`expired_at`). `clear_expired()`
        // resets that marker on every successful login, so this never hides a recovery.
        if s.login.is_none()
            || s.is_expired_marked()
            || !self.store.matches_account_epoch(&start_uin, start_epoch)
        {
            return;
        }
        match s.session_status().await {
            SessionStatus::Valid => {
                if !self.store.matches_account_epoch(&start_uin, start_epoch) {
                    return;
                }
                let uin = s.login.as_ref().map(|l| l.uin.as_str()).unwrap_or_default();
                if self.poll_state.lock().await.last_action_id == "1" {
                    if let Some(saved_ps) = self.store.load_poll_state_for(uin).await {
                        if !self.store.matches_account_epoch(&start_uin, start_epoch) {
                            return;
                        }
                        self.poll_state.lock().await.merge_monotonic(&saved_ps);
                    }
                }
                self.set_session_verified(true);
            }
            SessionStatus::Expired => {
                if self.store.matches_account_epoch(&start_uin, start_epoch) {
                    self.handle_expired_session(
                        "Phiên đăng nhập (zpw_sek) đã hết hạn trên máy chủ Zalo",
                    )
                    .await;
                }
                return;
            }
            SessionStatus::Unreachable => {
                if self.store.matches_account_epoch(&start_uin, start_epoch) {
                    crate::logger::log_error(
                        "core::refresh_threads",
                        "không kết nối được máy chủ Zalo",
                    );
                    self.emit(CoreEvent::SessionUnreachable(
                        "Không kết nối được máy chủ Zalo".into(),
                    ));
                }
                return;
            }
        }
        if let Some((uid, name)) = s.sync_profile_me().await {
            let synced_avatar = s
                .login
                .as_ref()
                .map(|l| l.avatar.clone())
                .filter(|a| !a.is_empty());
            let mut u_ava = None;
            let session_snap = {
                let mut sl = self.lock_session();
                if sl.zpw_sek != start_sek
                    || !self.store.matches_account_epoch(&start_uin, start_epoch)
                {
                    return;
                }
                if uid == start_uin || start_uin.is_empty() {
                    u_ava = apply_synced_profile(&mut sl, &uid, &name, synced_avatar.as_deref());
                    Some(sl.clone())
                } else {
                    None
                }
            };
            if let Some(snap) = session_snap {
                let _ = self
                    .persist_session_snapshot(snap, "save_to_file after profile sync", false)
                    .await;
                self.save_account_snapshot_async(uid.clone(), "threads")
                    .await;
                self.emit(CoreEvent::LoginSuccess {
                    name,
                    uin: uid,
                    avatar: u_ava,
                });
            }
        }

        if !self.store.matches_account_epoch(&start_uin, start_epoch) {
            return;
        }
        let uin = s.login.as_ref().map(|l| l.uin.as_str()).unwrap_or_default();
        let send2me_id = s
            .login
            .as_ref()
            .map(|l| l.send2me_id.as_str())
            .unwrap_or_default();
        let transport = SessionSyncTransport(&s);
        let outcome = MessageSyncPipeline::refresh_threads(
            &transport,
            SyncRefreshContext {
                store: &self.store,
                cursor_gate: &self.cursor_gate,
                poll_state: &self.poll_state,
                known_threads: &self.known_threads,
                uin,
                send2me_id,
                now_unix: unix_now(),
                reload_poll_state_always: false,
            },
            |msg| {
                if self.store.matches_account_epoch(&start_uin, start_epoch) {
                    self.emit(CoreEvent::StatusUpdate(msg.to_string()));
                }
            },
        )
        .await;
        if outcome.stale_epoch || !self.store.matches_account_epoch(&start_uin, start_epoch) {
            return;
        }
        self.sync_hidden_conversations(&s).await;
        if !outcome.hidden_chat_events.is_empty() {
            self.apply_hidden_chat_controls(outcome.hidden_chat_events)
                .await;
        }
        if !self.store.matches_account_epoch(&start_uin, start_epoch) {
            return;
        }
        if let Some(aliases) = outcome.aliases {
            self.replace_contact_aliases(aliases.clone());
            self.emit(CoreEvent::ContactAliasesSynced(aliases));
        }
        if let Some(pinned) = outcome.pinned {
            self.apply_pinned_snapshot(&start_uin, start_epoch, pinned)
                .await;
        } else if !outcome.pinned_events.is_empty() {
            self.apply_pinned_controls(&start_uin, start_epoch, outcome.pinned_events)
                .await;
        }
        if let Some(mutes) = outcome.mutes {
            let normalized = self.sync_mute_snapshot_into_settings(mutes);
            self.emit(CoreEvent::MuteSnapshotSynced(normalized));
        }
        if !outcome.mute_events.is_empty() {
            self.emit(CoreEvent::MuteEventsReceived(outcome.mute_events));
        }
        for sync_ev in outcome.sync_controls {
            if !self.store.matches_account_epoch(&start_uin, start_epoch) {
                return;
            }
            self.handle_sync_control_event(&s, sync_ev).await;
        }

        if !self.store.matches_account_epoch(&start_uin, start_epoch) {
            return;
        }
        let total_msgs: usize = outcome.threads.iter().map(|t| t.messages.len()).sum();
        let n_threads = outcome.threads.len();
        self.emit(CoreEvent::ThreadsUpdated(outcome.threads));
        self.emit(CoreEvent::RefreshFinished {
            threads: n_threads,
            messages: total_msgs,
            errors: outcome.errors,
            manual,
        });
    }

    pub async fn poll_once(self: &Arc<Self>) {
        let Some(_polling_guard) = AtomicFlagGuard::try_acquire(&self.is_polling) else {
            return;
        };
        let s = self.session_snapshot();
        let start_epoch = self.store.current_epoch();
        if s.has_live_credentials() && self.is_session_verified() {
            let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
            if self.store.matches_account_epoch(&uin, start_epoch) {
                let transport = SessionSyncTransport(&s);
                let now_secs = unix_now().max(0) as u64;
                let outcome = MessageSyncPipeline::poll_tick(
                    &transport,
                    SyncPollContext {
                        store: &self.store,
                        cursor_gate: &self.cursor_gate,
                        poll_state: &self.poll_state,
                        poll_failures: &self.poll_failures,
                        poll_paused_until: &self.poll_paused_until,
                        uin: &uin,
                        known_threads: &self.known_threads,
                        now_secs,
                    },
                )
                .await;

                if self.store.matches_account_epoch(&uin, start_epoch) {
                    match outcome {
                        PollTickOutcome::Paused | PollTickOutcome::StaleEpoch => {}
                        PollTickOutcome::SessionExpired => {
                            self.handle_expired_session("Phiên đăng nhập (zpw_sek) đã hết hạn")
                                .await;
                        }
                        PollTickOutcome::TransientError {
                            message,
                            first_failure,
                        } => {
                            if first_failure {
                                self.emit(CoreEvent::SessionUnreachable(message));
                            }
                        }
                        PollTickOutcome::Updated {
                            mut threads,
                            mute_events,
                            hidden_chat_events,
                            pinned_events,
                            sync_controls,
                            has_reset,
                            has_alias_sync,
                        } => {
                            for sync_ev in sync_controls {
                                if !self.store.matches_account_epoch(&uin, start_epoch) {
                                    break;
                                }
                                self.handle_sync_control_event(&s, sync_ev).await;
                            }
                            if !self.store.matches_account_epoch(&uin, start_epoch) {
                                return;
                            }
                            if !mute_events.is_empty() {
                                self.emit(CoreEvent::MuteEventsReceived(mute_events));
                            }
                            if has_reset {
                                self.sync_hidden_conversations(&s).await;
                                self.sync_pinned_conversations(&s, &uin, start_epoch).await;
                            }
                            if !self.store.matches_account_epoch(&uin, start_epoch) {
                                return;
                            }
                            if !hidden_chat_events.is_empty() {
                                self.apply_hidden_chat_controls(hidden_chat_events).await;
                            }
                            if !has_reset && !pinned_events.is_empty() {
                                self.apply_pinned_controls(&uin, start_epoch, pinned_events)
                                    .await;
                            }
                            if has_alias_sync {
                                self.sync_contact_aliases_from_server(&s, &uin, start_epoch, 4)
                                    .await;
                            }
                            if !threads.is_empty() {
                                let send2me_id = s
                                    .login
                                    .as_ref()
                                    .map(|l| l.send2me_id.as_str())
                                    .unwrap_or_default();
                                self.apply_cached_aliases_to_threads(&mut threads, send2me_id);
                                self.dispatch_autoreplies(&s, &threads).await;
                                if self.store.matches_account_epoch(&uin, start_epoch) {
                                    self.emit(CoreEvent::ThreadsUpdated(threads));
                                }
                            }
                        }
                    }
                }
            }
        } else {
            self.poll_failures.store(0, Ordering::Relaxed);
            self.poll_paused_until.store(0, Ordering::Relaxed);
        }
    }

    pub async fn sync_history(&self, threads: Vec<(String, String, bool)>) {
        let Some(_cloud_guard) = AtomicFlagGuard::try_acquire(&self.sync_state.cloud_running)
        else {
            return;
        };
        self.sync_state.cloud_cancel.store(false, Ordering::Relaxed);
        let s = self.session_snapshot();
        let start_epoch = self.store.current_epoch();
        let start_uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
        let total = threads.len();
        let mut added = 0;
        let mut errors = Vec::new();
        for (i, (id, name, is_group)) in threads.into_iter().enumerate() {
            if self.sync_state.cloud_cancel.load(Ordering::Relaxed)
                || !self.store.matches_account_epoch(&start_uin, start_epoch)
            {
                break;
            }
            self.emit(CoreEvent::StatusUpdate(format!(
                "Đang đồng bộ {}/{total} · {name}",
                i + 1
            )));
            let mut t = Thread {
                id,
                name,
                is_group,
                ..Default::default()
            };
            match compose_sync_thread(&s, &self.sync_state, &self.store, start_epoch, &mut t).await
            {
                Ok(n) => added += n,
                Err(e) => errors.push(format!("{}: {e}", t.name)),
            }
        }
        if self.store.matches_account_epoch(&start_uin, start_epoch) {
            self.emit(CoreEvent::SyncFinished {
                added,
                errors,
                cancelled: self.sync_state.cloud_cancel.load(Ordering::Relaxed),
            });
        }
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "mirrors CoreCommand::LoadGroupHistory cursor pagination fields"
    )]
    pub async fn load_group_history(
        &self,
        group_id: String,
        is_group: bool,
        have: usize,
        fetch_older_cloud: bool,
        before_ts: Option<i64>,
        before_msg_id: Option<String>,
        limit: Option<usize>,
    ) {
        let s = self.session_snapshot();
        if s.login.is_none() {
            return;
        }
        let epoch = self.store.current_epoch();
        let is_send2me = s
            .login
            .as_ref()
            .map(|l| !l.send2me_id.is_empty() && l.send2me_id == group_id)
            .unwrap_or(false);
        let uin = s.login.as_ref().map(|l| l.uin.as_str()).unwrap_or_default();
        if !self.store.matches_account_epoch(uin, epoch) {
            return;
        }
        let start_delete_seq = self.store.delete_seq();
        let cursor = before_ts.map(|ts| MessageCursor {
            before_ts: ts,
            before_msg_id: before_msg_id.filter(|id| !id.is_empty()),
        });
        let page_limit = limit.unwrap_or(150).clamp(1, 500);
        let Some((mut t, has_more_local, next_cursor)) = self
            .store
            .load_thread_history_page_for(
                uin,
                &group_id,
                is_group && !is_send2me,
                cursor.clone(),
                page_limit,
            )
            .await
        else {
            return;
        };

        // Pure local cursor pagination: return older SQLite rows without network fetches or DB re-writes.
        if cursor.is_some() && !fetch_older_cloud {
            let deleted_in_flight = self.store.deleted_aliases_since(start_delete_seq);
            if deleted_in_flight.iter().any(|alias| alias == &t.id) {
                return;
            }
            let deleted_msgs_in_flight = self.store.deleted_messages_since(start_delete_seq);
            if !deleted_msgs_in_flight.is_empty() {
                for (alias, msg_id, ts) in &deleted_msgs_in_flight {
                    if alias == &t.id {
                        crate::storage::thread_cache::strip_message_from_thread(
                            &mut t, msg_id, *ts,
                        );
                    }
                }
            }
            if !self.store.matches_account_epoch(uin, epoch) {
                return;
            }
            if !t.messages.is_empty() {
                self.emit(CoreEvent::ThreadsUpdated(vec![t]));
            }
            self.emit(CoreEvent::ThreadHistoryPageLoaded {
                thread_id: group_id,
                has_more_local,
                next_before_ts: next_cursor.as_ref().map(|c| c.before_ts),
                next_before_msg_id: next_cursor.and_then(|c| c.before_msg_id),
            });
            return;
        }

        if !is_group && !is_send2me && (fetch_older_cloud || t.messages.is_empty()) {
            let mut one_list = vec![t.clone()];
            if let Ok(batch) = get_last_msgs(&s, std::slice::from_ref(&group_id)).await {
                batch.merge_into(&mut one_list);
            }
            if let Ok(batch_all) = get_last_msgs(&s, &[]).await {
                batch_all.merge_into(&mut one_list);
            }
            if let Some(updated) = one_list.into_iter().find(|x| x.id == group_id) {
                for m in updated.messages {
                    if !t.messages.iter().any(|existing| existing.id == m.id) {
                        t.messages.push(m);
                    }
                }
                if !updated.preview.is_empty() {
                    t.preview = updated.preview;
                }
            }
        }
        if is_group || is_send2me {
            if fetch_older_cloud || t.messages.is_empty() {
                if let Ok(cm_page) = get_cloud_messages(&s, &group_id, "0", false, 50).await {
                    cm_page.merge_into_thread(&mut t);
                }
            }
            if fetch_older_cloud {
                let mut cursor_id = t
                    .messages
                    .first()
                    .map(|m| m.id.as_str())
                    .filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()))
                    .unwrap_or_default()
                    .to_string();
                if !cursor_id.is_empty() && cursor_id != "0" {
                    for page in 1..=5 {
                        let prev_len = t.messages.len();
                        let Ok(cm_old) =
                            get_cloud_messages(&s, &group_id, &cursor_id, true, 50).await
                        else {
                            break;
                        };
                        cm_old.merge_into_thread(&mut t);
                        let new_len = t.messages.len();
                        self.emit(CoreEvent::StatusUpdate(format!(
                            "⏳ Đang đồng bộ lịch sử cũ (trang {page}/5 — {new_len} tin nhắn)…"
                        )));
                        let next_cursor = cm_old.last_msg_id.or_else(|| {
                            t.messages.first().map(|m| m.id.clone()).filter(|id| {
                                !id.is_empty() && id.chars().all(|c| c.is_ascii_digit())
                            })
                        });
                        let Some(nc) = next_cursor else {
                            break;
                        };
                        if !cm_old.has_more || nc == cursor_id || new_len == prev_len {
                            break;
                        }
                        cursor_id = nc;
                    }
                }
            }
        }
        if is_group
            && !is_send2me
            && (is_generic_thread_name(&t.name)
                || t.avatar.as_deref().unwrap_or("").is_empty()
                || t.presentation.member_count.is_none()
                || t.presentation.members.is_empty())
        {
            resolve_thread_names(&s, std::slice::from_mut(&mut t)).await;
        }
        if !is_send2me {
            match fetch_pinned_topics(&s, &group_id, is_group).await {
                Ok(pinned) => {
                    for m in &mut t.messages {
                        if pinned.iter().any(|p| {
                            (!p.id.is_empty() && p.id == m.id)
                                || (!p.client_message_id.is_empty()
                                    && p.client_message_id == m.client_message_id)
                        }) {
                            m.is_pinned = true;
                        }
                    }
                    t.pinned_messages = pinned;
                }
                Err(e) => {
                    crate::logger::log_error("core::fetch_pinned_topics", &e.to_string());
                }
            }
        }
        let deleted_in_flight = self.store.deleted_aliases_since(start_delete_seq);
        if deleted_in_flight.iter().any(|alias| alias == &t.id) {
            return;
        }
        let deleted_msgs_in_flight = self.store.deleted_messages_since(start_delete_seq);
        if !deleted_msgs_in_flight.is_empty() {
            for (alias, msg_id, ts) in &deleted_msgs_in_flight {
                if alias == &t.id {
                    crate::storage::thread_cache::strip_message_from_thread(&mut t, msg_id, *ts);
                }
            }
        }
        let cnt = t.messages.len();
        if !self.store.matches_account_epoch(uin, epoch) {
            return;
        }
        if !t.messages.is_empty() || !t.name.is_empty() || !t.pinned_messages.is_empty() {
            if self
                .store
                .persist_single_thread_for(uin, epoch, t.clone())
                .await
                .is_err()
            {
                return;
            }
            if !self.store.matches_account_epoch(uin, epoch) {
                return;
            }
            self.emit(CoreEvent::ThreadsUpdated(vec![t]));
        }
        if self.store.matches_account_epoch(uin, epoch) {
            self.emit(CoreEvent::ThreadHistoryPageLoaded {
                thread_id: group_id.clone(),
                has_more_local,
                next_before_ts: next_cursor.as_ref().map(|c| c.before_ts),
                next_before_msg_id: next_cursor.and_then(|c| c.before_msg_id),
            });
        }
        if fetch_older_cloud && self.store.matches_account_epoch(uin, epoch) {
            if cnt <= have {
                self.emit(CoreEvent::HistoryReachedStart(group_id));
            } else {
                self.emit(CoreEvent::StatusUpdate(format!(
                    "Đã tải thêm {} tin nhắn cũ ({cnt} tin trong hội thoại)",
                    cnt.saturating_sub(have)
                )));
            }
        }
    }

    pub async fn sync_phone_messages(&self, mut threads: Vec<Thread>, send_phone_prompt: bool) {
        let Some(_phone_guard) = AtomicFlagGuard::try_acquire(&self.sync_state.phone_running)
        else {
            if send_phone_prompt {
                self.emit(CoreEvent::PhoneSyncFinished {
                    threads: Vec::new(),
                    added: 0,
                    active_threads: 0,
                    cancelled: false,
                    error: Some(
                        "Tiến trình đồng bộ từ điện thoại khác đang chạy, vui lòng đợi hoặc bấm 'Dừng đồng bộ'."
                            .to_string(),
                    ),
                });
            }
            return;
        };
        self.sync_state.disarm_auto_phone_sync();
        self.sync_state.reset_mobile_imported_count();
        self.sync_state.phone_cancel.store(false, Ordering::Relaxed);
        let s = self.session_snapshot();
        let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
        let epoch = self.store.current_epoch();
        let sink = Arc::clone(&self.sink);
        let sink_progress = Arc::clone(&sink);
        let store_progress = self.store.clone();
        let uin_progress = uin.clone();
        let fetch_res = fetch_phone_messages(
            &s,
            &self.sync_state,
            &self.poll_state,
            &mut threads,
            send_phone_prompt,
            move |progress, status| {
                if store_progress.matches_account_epoch(&uin_progress, epoch) {
                    sink_progress.emit(CoreEvent::PhoneSyncProgress { progress, status });
                }
            },
        )
        .await;

        let mut stale_epoch = !self.store.matches_account_epoch(&uin, epoch);
        let res = if stale_epoch {
            Err(anyhow::Error::from(
                crate::core::engine::store_handle::StoreError::StaleEpoch,
            ))
        } else {
            match fetch_res {
                Ok(outcome) if outcome.cancelled => Ok((Vec::new(), 0, 0)),
                Ok(_outcome) => {
                    match self.store.commit_phone_sync_for(&uin, epoch, threads).await {
                        Ok((added, hydrated_threads)) => {
                            let total_added =
                                added.saturating_add(self.sync_state.take_mobile_imported_count());
                            let active_threads = hydrated_threads
                                .iter()
                                .filter(|t| !t.messages.is_empty())
                                .count();
                            let final_msg = format_phone_sync_final_message(
                                &self.sync_state,
                                total_added,
                                active_threads,
                            );
                            if self.store.matches_account_epoch(&uin, epoch) {
                                sink.emit(CoreEvent::PhoneSyncProgress {
                                    progress: 1.0,
                                    status: final_msg,
                                });
                            }
                            Ok((hydrated_threads, total_added, active_threads))
                        }
                        Err(crate::core::engine::store_handle::StoreError::StaleEpoch) => {
                            stale_epoch = true;
                            Err(anyhow::Error::from(
                                crate::core::engine::store_handle::StoreError::StaleEpoch,
                            ))
                        }
                        Err(e) => Err(anyhow::Error::from(e)),
                    }
                }
                Err(e) => Err(e),
            }
        };
        let cancelled = self.sync_state.phone_cancel.load(Ordering::Relaxed);
        if !stale_epoch && self.store.matches_account_epoch(&uin, epoch) {
            match res {
                Ok((hydrated_threads, added, active_threads)) => {
                    self.emit(CoreEvent::PhoneSyncFinished {
                        threads: hydrated_threads,
                        added,
                        active_threads,
                        cancelled,
                        error: None,
                    });
                }
                Err(e) => {
                    self.emit(CoreEvent::PhoneSyncFinished {
                        threads: Vec::new(),
                        added: 0,
                        active_threads: 0,
                        cancelled,
                        error: Some(e.to_string()),
                    });
                }
            }
        }
    }

    pub fn cancel_cloud_sync(&self) {
        self.sync_state.cloud_cancel.store(true, Ordering::Relaxed);
    }

    pub fn cancel_phone_sync(&self) {
        self.sync_state.phone_cancel.store(true, Ordering::Relaxed);
    }
}
