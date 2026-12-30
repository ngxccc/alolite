use std::sync::atomic::Ordering;
use std::sync::Arc;

use anyhow::Result;

use super::apply_synced_profile;
use crate::core::engine::lifecycle::AtomicFlagGuard;
use crate::core::engine::store_handle::StoreHandle;
use crate::core::engine::sync_pipeline::{
    MessageSyncPipeline, PollTickOutcome, SessionSyncTransport, SyncPollContext, SyncRefreshContext,
};
use crate::core::engine::CoreEngine;
use crate::core::events::CoreEvent;
use alolite_common::clock::unix_now;
use alolite_protocol::messaging::polling::{get_cloud_messages, get_last_msgs};
use alolite_protocol::messaging::threads::{fetch_pinned_topics, is_generic_thread_name};
use alolite_protocol::messaging::Thread;
use alolite_protocol::session::{Session, SessionStatus};
use alolite_protocol::social::groups::{fetch_group_profiles, resolve_thread_names_with_removed};
use alolite_protocol::sync::{
    fetch_phone_messages, fetch_thread_history, format_phone_sync_final_message, SyncState,
};
use alolite_storage::MessageCursor;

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
        let Some(recovered_from_offline) = self
            .verify_session_for_refresh(&s, &start_uin, start_epoch)
            .await
        else {
            return;
        };
        if !self
            .sync_and_persist_profile(&mut s, &start_sek, &start_uin, start_epoch)
            .await
        {
            return;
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
        let mut reconcile_state = super::outbox::ReconcileServerState::default();
        if let Some(mute_snap) = outcome.mute_snapshot {
            reconcile_state.ingest_mute_snapshot(mute_snap);
        }
        if let Some(ref pinned_refs) = outcome.pinned {
            reconcile_state.pinned = Some(pinned_refs.clone());
        }
        reconcile_state.ingest_pinned_controls(&outcome.pinned_events);

        if outcome.stale_epoch
            || !self
                .apply_sync_control_effects(
                    &s,
                    &start_uin,
                    start_epoch,
                    super::prefs::SyncControlEffects {
                        sync_hidden_snapshot: true,
                        sync_archived_snapshot: true,
                        aliases: outcome.aliases,
                        pinned: outcome.pinned,
                        pinned_events: outcome.pinned_events,
                        hidden_chat_events: outcome.hidden_chat_events,
                        archived_chat_events: outcome.archived_chat_events,
                        mutes: outcome.mutes,
                        mute_events: outcome.mute_events,
                        sync_controls: outcome.sync_controls,
                        ..Default::default()
                    },
                )
                .await
        {
            return;
        }
        let mut threads_out = outcome.threads;
        let reconcile_report = self
            .reconcile_outbox(&s, &start_uin, start_epoch, Some(reconcile_state))
            .await;
        reconcile_report.apply_to_threads(&mut threads_out);
        let total_msgs: usize = threads_out.iter().map(|t| t.messages.len()).sum();
        let n_threads = threads_out.len();
        self.emit(CoreEvent::ThreadsUpdated(threads_out));
        self.emit(CoreEvent::RefreshFinished {
            threads: n_threads,
            messages: total_msgs,
            errors: outcome.errors,
            manual: manual || recovered_from_offline,
        });
    }

    async fn verify_session_for_refresh(
        self: &Arc<Self>,
        s: &Session,
        start_uin: &str,
        start_epoch: u64,
    ) -> Option<bool> {
        match s.session_status().await {
            SessionStatus::Valid => {
                if !self.store.matches_account_epoch(start_uin, start_epoch) {
                    return None;
                }
                let uin = s.login.as_ref().map(|l| l.uin.as_str()).unwrap_or_default();
                if self.poll_state.lock().await.last_action_id == "1" {
                    if let Some(saved_ps) = self.store.load_poll_state_for(uin).await {
                        if !self.store.matches_account_epoch(start_uin, start_epoch) {
                            return None;
                        }
                        self.poll_state.lock().await.merge_monotonic(&saved_ps);
                    }
                }
                self.set_session_verified(true);
                let was_offline = self.is_offline.swap(false, Ordering::AcqRel);
                if was_offline {
                    self.ws_reconnect_gen.fetch_add(1, Ordering::AcqRel);
                    let engine = Arc::clone(self);
                    let sync_s = s.clone();
                    let sync_uin = start_uin.to_string();
                    let mut account_rx = self.lifecycle.account_rx();
                    self.lifecycle.spawn_account(async move {
                        tokio::select! {
                            _ = crate::core::engine::lifecycle::wait_cancelled(&mut account_rx) => {}
                            _ = engine.sync_quick_messages_for_session(&sync_s, &sync_uin, start_epoch) => {}
                        }
                    });
                }
                Some(was_offline)
            }
            SessionStatus::Expired => {
                self.is_offline.store(false, Ordering::Release);
                let _ = self
                    .handle_expired_session_for_epoch(
                        start_uin,
                        start_epoch,
                        "Phiên đăng nhập (zpw_sek) đã hết hạn trên máy chủ Zalo",
                    )
                    .await;
                None
            }
            SessionStatus::Unreachable => {
                if self.store.matches_account_epoch(start_uin, start_epoch) {
                    alolite_common::logger::log_error(
                        "core::refresh_threads",
                        "không kết nối được máy chủ Zalo",
                    );
                    if !self.is_offline.swap(true, Ordering::AcqRel) {
                        self.emit(CoreEvent::SessionUnreachable(
                            "Đang ở chế độ ngoại tuyến — sẽ tự đồng bộ khi có mạng".into(),
                        ));
                    }
                }
                None
            }
        }
    }

    async fn sync_and_persist_profile(
        &self,
        s: &mut Session,
        start_sek: &Option<String>,
        start_uin: &str,
        start_epoch: u64,
    ) -> bool {
        let Some((uid, name)) = s.sync_profile_me().await else {
            return true;
        };
        let synced_avatar = s
            .login
            .as_ref()
            .map(|l| l.avatar.clone())
            .filter(|a| !a.is_empty());
        let mut u_ava = None;
        let session_snap = {
            let mut sl = self.lock_session();
            if sl.zpw_sek != *start_sek || !self.store.matches_account_epoch(start_uin, start_epoch)
            {
                return false;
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
        true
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
                let had_poll_failures = self.poll_failures.load(Ordering::Relaxed) > 0;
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
                            let _ = self
                                .handle_expired_session_for_epoch(
                                    &uin,
                                    start_epoch,
                                    "Phiên đăng nhập (zpw_sek) đã hết hạn",
                                )
                                .await;
                        }
                        PollTickOutcome::TransientError {
                            message,
                            first_failure,
                        } => {
                            if first_failure {
                                alolite_common::logger::log_error("core::poll_once", &message);
                            }
                            if !self.is_offline.swap(true, Ordering::AcqRel) {
                                self.emit(CoreEvent::SessionUnreachable(
                                    "Đang ở chế độ ngoại tuyến — sẽ tự đồng bộ khi có mạng".into(),
                                ));
                            }
                        }
                        PollTickOutcome::Updated {
                            mut threads,
                            mute_events,
                            hidden_chat_events,
                            pinned_events,
                            archived_chat_events,
                            poll_updates,
                            sync_controls,
                            has_reset,
                            has_alias_sync,
                            has_label_sync,
                        } => {
                            if !self
                                .apply_sync_control_effects(
                                    &s,
                                    &uin,
                                    start_epoch,
                                    super::prefs::SyncControlEffects {
                                        sync_hidden_snapshot: has_reset,
                                        sync_pinned_snapshot: has_reset,
                                        sync_archived_snapshot: has_reset,
                                        sync_aliases_from_server: has_alias_sync,
                                        sync_labels_from_server: has_label_sync || has_reset,
                                        pinned_events,
                                        hidden_chat_events,
                                        archived_chat_events,
                                        mute_events,
                                        sync_controls,
                                        ..Default::default()
                                    },
                                )
                                .await
                            {
                                return;
                            }
                            let recovered_from_offline =
                                had_poll_failures || self.is_offline.swap(false, Ordering::AcqRel);
                            if recovered_from_offline
                                || has_reset
                                || self.outbox_dirty.load(Ordering::Acquire)
                            {
                                let reconcile_report =
                                    self.reconcile_outbox(&s, &uin, start_epoch, None).await;
                                reconcile_report.apply_to_threads(&mut threads);
                            }
                            if recovered_from_offline {
                                self.ws_reconnect_gen.fetch_add(1, Ordering::AcqRel);
                                let engine = Arc::clone(self);
                                let sync_s = s.clone();
                                let sync_uin = uin.clone();
                                let mut account_rx = self.lifecycle.account_rx();
                                self.lifecycle.spawn_account(async move {
                                    tokio::select! {
                                        _ = crate::core::engine::lifecycle::wait_cancelled(&mut account_rx) => {}
                                        _ = engine.refresh_threads(true) => {}
                                    }
                                    tokio::select! {
                                        _ = crate::core::engine::lifecycle::wait_cancelled(&mut account_rx) => {}
                                        _ = engine.sync_quick_messages_for_session(&sync_s, &sync_uin, start_epoch) => {}
                                    }
                                });
                            }
                            if !poll_updates.is_empty()
                                && self.store.matches_account_epoch(&uin, start_epoch)
                            {
                                self.emit_poll_realtime_updates(poll_updates);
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
            if !self.strip_in_flight_deletes(start_delete_seq, &mut t) {
                return;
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

        self.fetch_cloud_history_for_thread(
            &s,
            &group_id,
            is_group,
            is_send2me,
            fetch_older_cloud,
            &mut t,
        )
        .await;
        if is_group
            && !is_send2me
            && (is_generic_thread_name(&t.name)
                || t.avatar.as_deref().unwrap_or("").is_empty()
                || t.presentation.member_count.is_none()
                || t.presentation.members.is_empty())
        {
            let removed = resolve_thread_names_with_removed(&s, std::slice::from_mut(&mut t)).await;
            let clean_gid = alolite_protocol::wire::strip_group_prefix(&t.id);
            if removed.contains(clean_gid) || removed.contains(&t.id) {
                self.remove_dispersed_or_left_group(uin, epoch, &t.id).await;
                return;
            }
        }
        if !is_send2me
            && !self
                .refresh_thread_pinned_topics(&s, uin, epoch, &group_id, is_group, &mut t)
                .await
        {
            return;
        }
        if !self.strip_in_flight_deletes(start_delete_seq, &mut t) {
            return;
        }
        let cnt = t.messages.len();
        if !self.store.matches_account_epoch(uin, epoch) {
            return;
        }
        if !t.messages.is_empty() || !t.name.is_empty() || !t.pinned_messages.is_empty() {
            let Ok(t) = self.store.persist_single_thread_for(uin, epoch, t).await else {
                return;
            };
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

    fn strip_in_flight_deletes(&self, start_delete_seq: u64, t: &mut Thread) -> bool {
        let deleted_in_flight = self.store.deleted_aliases_since(start_delete_seq);
        if deleted_in_flight.iter().any(|alias| alias == &t.id) {
            return false;
        }
        let deleted_msgs_in_flight = self.store.deleted_messages_since(start_delete_seq);
        for (alias, msg_id, ts) in &deleted_msgs_in_flight {
            if alias == &t.id {
                alolite_storage::thread_cache::strip_message_from_thread(t, msg_id, *ts);
            }
        }
        true
    }

    async fn fetch_cloud_history_for_thread(
        &self,
        s: &Session,
        group_id: &str,
        is_group: bool,
        is_send2me: bool,
        fetch_older_cloud: bool,
        t: &mut Thread,
    ) {
        if !is_group && !is_send2me && (fetch_older_cloud || t.messages.is_empty()) {
            let mut one_list = vec![t.clone()];
            if let Ok(batch) = get_last_msgs(s, &[group_id.to_string()]).await {
                batch.merge_into(&mut one_list);
            }
            if let Ok(batch_all) = get_last_msgs(s, &[]).await {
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
        if !(is_group || is_send2me) {
            return;
        }
        if fetch_older_cloud || t.messages.is_empty() {
            if let Ok(cm_page) = get_cloud_messages(s, group_id, "0", false, 50).await {
                cm_page.merge_into_thread(t);
            }
        }
        if !fetch_older_cloud {
            return;
        }
        let mut cursor_id = t
            .messages
            .first()
            .map(|m| m.id.as_str())
            .filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()))
            .unwrap_or_default()
            .to_string();
        if cursor_id.is_empty() || cursor_id == "0" {
            return;
        }
        for page in 1..=5 {
            let prev_len = t.messages.len();
            let Ok(cm_old) = get_cloud_messages(s, group_id, &cursor_id, true, 50).await else {
                break;
            };
            cm_old.merge_into_thread(t);
            let new_len = t.messages.len();
            self.emit(CoreEvent::StatusUpdate(format!(
                "⏳ Đang đồng bộ lịch sử cũ (trang {page}/5 — {new_len} tin nhắn)…"
            )));
            let next_cursor = cm_old.last_msg_id.or_else(|| {
                t.messages
                    .first()
                    .map(|m| m.id.clone())
                    .filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()))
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

    async fn refresh_thread_pinned_topics(
        &self,
        s: &Session,
        uin: &str,
        epoch: u64,
        group_id: &str,
        is_group: bool,
        t: &mut Thread,
    ) -> bool {
        match fetch_pinned_topics(s, group_id, is_group).await {
            Ok(pinned) => {
                crate::core::engine::board::apply_pinned_messages_to_thread(t, pinned);
            }
            Err(e) => {
                if is_group && e.to_string().contains("error_code=112") {
                    if let Ok((_, rem_ids)) = fetch_group_profiles(s, &[group_id.to_string()]).await
                    {
                        let clean_gid = alolite_protocol::wire::strip_group_prefix(&t.id);
                        if rem_ids.contains(clean_gid) || rem_ids.contains(&t.id) {
                            self.remove_dispersed_or_left_group(uin, epoch, &t.id).await;
                            return false;
                        }
                    }
                }
                alolite_common::logger::log_error("core::fetch_pinned_topics", &e.to_string());
            }
        }
        true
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
                    reason: None,
                    params: None,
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
            move |progress, stage, status| {
                if store_progress.matches_account_epoch(&uin_progress, epoch) {
                    sink_progress.emit(CoreEvent::PhoneSyncProgress {
                        progress,
                        stage,
                        status,
                    });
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
                                    stage: alolite_protocol::sync::PhoneSyncStage::Completed,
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
                        reason: None,
                        params: None,
                    });
                }
                Err(e) => {
                    let dto = crate::core::ipc::CoreErrorDto::from_anyhow(e);
                    self.emit(CoreEvent::PhoneSyncFinished {
                        threads: Vec::new(),
                        added: 0,
                        active_threads: 0,
                        cancelled,
                        error: Some(dto.message),
                        reason: dto.reason,
                        params: dto.params,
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
