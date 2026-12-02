//! Thread management, thread persistence, periodic/manual poll execution,
//! cloud message history sync, group history loading, and mobile phone sync.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use anyhow::Result;

use super::merge_thread_headers;
use super::store_handle::StoreHandle;
use super::sync_pipeline::{MessageSyncPipeline, PollTickOutcome, SessionSyncTransport};
use super::CoreEngine;
use crate::clock::unix_now;
use crate::core::events::CoreEvent;
use crate::protocol::messaging::polling::{get_cloud_messages, get_last_msgs, poll_new_messages};
use crate::protocol::messaging::threads::{
    delete_conversation, fetch_pinned_topics, is_generic_thread_name, set_hidden_conversation,
    update_pinned_conversation,
};
use crate::protocol::messaging::unread::{
    get_mute_snapshot, set_mute_conversation, set_unread_mark,
};
use crate::protocol::messaging::Thread;
use crate::protocol::session::{Session, SessionStatus};
use crate::protocol::social::friends::get_friends;
use crate::protocol::social::groups::{get_groups, resolve_thread_names};
use crate::protocol::sync::{
    fetch_phone_messages, fetch_thread_history, format_phone_sync_final_message, SyncState,
};
use crate::storage::MessageStore;

pub(super) fn apply_synced_profile(
    session: &mut Session,
    uid: &str,
    name: &str,
    avatar: Option<&str>,
) -> Option<String> {
    let clean_avatar = avatar.map(str::trim).filter(|a| !a.is_empty());
    let li = session.login.as_mut()?;
    li.uin = uid.to_string();
    if !name.is_empty() {
        li.display_name = name.to_string();
    }
    if let Some(ava) = clean_avatar {
        li.avatar = ava.to_string();
    }
    (!li.avatar.is_empty()).then(|| li.avatar.clone())
}

async fn compose_sync_thread(
    s: &Session,
    sync_state: &SyncState,
    store: &StoreHandle,
    t: &mut Thread,
) -> Result<usize> {
    let id = t.id.clone();
    let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
    let cursor = store.oldest_message_id_for(&uin, &id).await?;
    let epoch = store.current_epoch();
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
    /// Load cached threads hydrated with up to `preview_msgs_per_thread` recent messages from SQLite.
    pub async fn list_threads(&self, preview_msgs_per_thread: usize) -> Vec<Thread> {
        self.store.list_threads(preview_msgs_per_thread).await
    }

    pub async fn persist_threads(&self, threads_snapshot: Vec<Thread>) {
        self.store.persist_threads(threads_snapshot).await;
    }

    pub async fn pin_thread(&self, thread_id: &str, is_group: bool, pin: bool) {
        let s = self.session.lock().await.clone();
        let _ = update_pinned_conversation(&s, thread_id, is_group, pin).await;
    }

    pub async fn mark_thread_unread(&self, thread_id: &str, is_group: bool, unread: bool) {
        self.store.mark_thread_unread(thread_id, unread).await;
        let s = self.session.lock().await.clone();
        let _ = set_unread_mark(&s, thread_id, is_group, unread).await;
    }

    pub async fn mute_thread(
        &self,
        thread_id: &str,
        is_group: bool,
        duration_sec: i64,
        mute: bool,
    ) {
        let s = self.session.lock().await.clone();
        let _ = set_mute_conversation(&s, thread_id, is_group, duration_sec, mute).await;
        if let Ok(snap) = get_mute_snapshot(&s, unix_now()).await {
            self.emit(CoreEvent::MuteSnapshotSynced(snap.mutes));
        }
    }

    pub async fn hide_thread(&self, thread_id: &str, is_group: bool, hide: bool) {
        let s = self.session.lock().await.clone();
        let _ = set_hidden_conversation(&s, thread_id, is_group, hide).await;
    }

    pub async fn delete_thread(&self, thread_id: &str, is_group: bool, last_cli_msg_id: &str) {
        let s = self.session.lock().await.clone();
        let _ = delete_conversation(&s, thread_id, is_group, last_cli_msg_id).await;
    }

    pub async fn refresh_threads(self: &Arc<Self>, manual: bool) {
        let mut s = self.session.lock().await.clone();
        // Skip the probe entirely when there is nothing usable: no `login`, or a session
        // the server already refused in a previous run (`expired_at`). `clear_expired()`
        // resets that marker on every successful login, so this never hides a recovery.
        if s.login.is_none() || s.is_expired_marked() {
            return;
        }
        match s.session_status().await {
            SessionStatus::Valid => {
                let uin = s.login.as_ref().map(|l| l.uin.as_str()).unwrap_or_default();
                if self.poll_state.lock().await.last_action_id == "1" {
                    if let Some(saved_ps) = self.store.load_poll_state_for(uin).await {
                        *self.poll_state.lock().await = saved_ps;
                    }
                }
                self.set_session_verified(true);
            }
            SessionStatus::Expired => {
                self.set_session_verified(false);
                self.handle_expired_session(
                    "Phiên đăng nhập (zpw_sek) đã hết hạn trên máy chủ Zalo",
                )
                .await;
                return;
            }
            SessionStatus::Unreachable => {
                crate::logger::log_error(
                    "core::refresh_threads",
                    "không kết nối được máy chủ Zalo",
                );
                self.emit(CoreEvent::SessionUnreachable(
                    "Không kết nối được máy chủ Zalo".into(),
                ));
                return;
            }
        }
        if let Some((uid, name)) = s.sync_profile_me().await {
            let synced_avatar = s
                .login
                .as_ref()
                .map(|l| l.avatar.clone())
                .filter(|a| !a.is_empty());
            let u_ava = {
                let mut sl = self.session.lock().await;
                let resolved_ava =
                    apply_synced_profile(&mut sl, &uid, &name, synced_avatar.as_deref());
                let _ = sl.save_to_file("session.json");
                resolved_ava
            };
            let _ = crate::services::account_manager::save_current_account_snapshot(&uid);
            self.emit(CoreEvent::LoginSuccess {
                name,
                uin: uid,
                avatar: u_ava,
            });
        }

        self.emit(CoreEvent::StatusUpdate(
            "⏳ Đang làm mới danh bạ & nhóm từ máy chủ Zalo (1/3)…".into(),
        ));
        let mut list = self.store.load_cached_threads().await;
        let mut errors = Vec::new();
        let uin = s.login.as_ref().map(|l| l.uin.as_str()).unwrap_or_default();
        match get_friends(&s).await {
            Ok(friends) => merge_thread_headers(&mut list, friends, false),
            Err(e) => {
                crate::logger::log_error("core::refresh_friends", &e.to_string());
                errors.push(format!("Danh bạ: {e}"));
            }
        }

        self.emit(CoreEvent::StatusUpdate(
            "⏳ Đang tải danh sách nhóm Zalo (2/3)…".into(),
        ));
        match get_groups(&s).await {
            Ok(groups) => merge_thread_headers(&mut list, groups, true),
            Err(e) => {
                crate::logger::log_error("core::refresh_groups", &e.to_string());
                errors.push(format!("Nhóm: {e}"));
            }
        }

        let epoch = self.store.current_epoch();
        self.store
            .preload_account_history_for(uin, &mut list, MessageStore::PRELOAD_MSGS)
            .await;

        self.emit(CoreEvent::StatusUpdate(format!(
            "⏳ Đang làm mới tin nhắn cho {} hội thoại (3/3)…",
            list.len()
        )));
        let mut fresh_ps = {
            let ps = self.poll_state.lock().await;
            ps.clone()
        };
        if fresh_ps.last_action_id == "1" {
            if let Some(saved_ps) = self.store.load_poll_state_for(uin).await {
                fresh_ps = saved_ps;
            }
        }
        match poll_new_messages(&s, &mut fresh_ps, &mut list).await {
            Ok(()) => {
                let _ = self
                    .store
                    .persist_refresh_for(uin, epoch, list.clone(), Some(fresh_ps.clone()))
                    .await;
            }
            Err(e) => {
                crate::logger::log_error("core::refresh_poll", &e.to_string());
                errors.push(format!("Tin nhắn: {e}"));
            }
        }
        {
            let mut ps = self.poll_state.lock().await;
            *ps = fresh_ps;
        }
        if let Ok(mute_snap) = get_mute_snapshot(&s, unix_now()).await {
            mute_snap.merge_into(&mut list);
            self.emit(CoreEvent::MuteSnapshotSynced(mute_snap.mutes));
        }
        resolve_thread_names(&s, &mut list).await;
        self.store
            .persist_resolved_names_for(uin, list.clone())
            .await;

        let total_msgs: usize = list.iter().map(|t| t.messages.len()).sum();
        let n_threads = list.len();
        self.emit(CoreEvent::ThreadsUpdated(list));
        self.emit(CoreEvent::RefreshFinished {
            threads: n_threads,
            messages: total_msgs,
            errors,
            manual,
        });
    }

    pub async fn poll_once(self: &Arc<Self>) {
        if self.is_polling.swap(true, Ordering::SeqCst) {
            return;
        }
        let s = self.session.lock().await.clone();
        if s.has_live_credentials() && self.is_session_verified() {
            let known_threads = self.known_threads_snapshot();
            let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
            let transport = SessionSyncTransport(&s);
            let now_secs = unix_now().max(0) as u64;
            let outcome = MessageSyncPipeline::poll_tick(
                &transport,
                &self.store,
                &self.poll_state,
                &self.poll_failures,
                &self.poll_paused_until,
                &uin,
                known_threads,
                now_secs,
            )
            .await;

            match outcome {
                PollTickOutcome::Paused => {}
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
                    threads,
                    mute_events,
                    sync_controls,
                } => {
                    for sync_ev in sync_controls {
                        self.handle_sync_control_event(&s, sync_ev).await;
                    }
                    if !mute_events.is_empty() {
                        self.emit(CoreEvent::MuteEventsReceived(mute_events));
                    }
                    if !threads.is_empty() {
                        self.dispatch_autoreplies(&s, &threads).await;
                        self.emit(CoreEvent::ThreadsUpdated(threads));
                    }
                }
            }
        } else {
            self.poll_failures.store(0, Ordering::Relaxed);
            self.poll_paused_until.store(0, Ordering::Relaxed);
        }
        self.is_polling.store(false, Ordering::SeqCst);
    }

    pub async fn sync_history(&self, threads: Vec<(String, String, bool)>) {
        if self.sync_state.cloud_running.swap(true, Ordering::SeqCst) {
            return;
        }
        self.sync_state.cloud_cancel.store(false, Ordering::Relaxed);
        let s = self.session.lock().await.clone();
        let total = threads.len();
        let mut added = 0;
        let mut errors = Vec::new();
        for (i, (id, name, is_group)) in threads.into_iter().enumerate() {
            if self.sync_state.cloud_cancel.load(Ordering::Relaxed) {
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
            match compose_sync_thread(&s, &self.sync_state, &self.store, &mut t).await {
                Ok(n) => added += n,
                Err(e) => errors.push(format!("{}: {e}", t.name)),
            }
        }
        self.emit(CoreEvent::SyncFinished {
            added,
            errors,
            cancelled: self.sync_state.cloud_cancel.load(Ordering::Relaxed),
        });
        self.sync_state.cloud_running.store(false, Ordering::SeqCst);
    }

    pub async fn load_group_history(
        &self,
        group_id: String,
        is_group: bool,
        have: usize,
        fetch_older_cloud: bool,
    ) {
        let s = self.session.lock().await.clone();
        if s.login.is_none() {
            return;
        }
        let is_send2me = s
            .login
            .as_ref()
            .map(|l| !l.send2me_id.is_empty() && l.send2me_id == group_id)
            .unwrap_or(false);
        let uin = s.login.as_ref().map(|l| l.uin.as_str()).unwrap_or_default();
        let mut t_opt = self
            .store
            .load_group_history_for(
                uin,
                &group_id,
                is_group && !is_send2me,
                (have + 300).max(500),
            )
            .await;
        let Some(mut t) = t_opt.take() else {
            return;
        };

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
        let cnt = t.messages.len();
        if !t.messages.is_empty() || !t.name.is_empty() || !t.pinned_messages.is_empty() {
            self.store.persist_single_thread_for(uin, t.clone()).await;
            self.emit(CoreEvent::ThreadsUpdated(vec![t]));
        }
        if fetch_older_cloud {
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
        if self.sync_state.phone_running.swap(true, Ordering::SeqCst) {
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
        }
        self.sync_state.phone_cancel.store(false, Ordering::Relaxed);
        let s = self.session.lock().await.clone();
        let sink = Arc::clone(&self.sink);
        let sink_progress = Arc::clone(&sink);
        let fetch_res = fetch_phone_messages(
            &s,
            &self.sync_state,
            &self.poll_state,
            &mut threads,
            send_phone_prompt,
            move |progress, status| {
                sink_progress.emit(CoreEvent::PhoneSyncProgress { progress, status });
            },
        )
        .await;

        let res = match fetch_res {
            Ok(outcome) if outcome.cancelled => Ok((0, 0)),
            Ok(_outcome) => {
                let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
                let epoch = self.store.current_epoch();
                match self
                    .store
                    .commit_phone_sync_for(&uin, epoch, threads.clone())
                    .await
                {
                    Ok(added) => {
                        let active_threads =
                            threads.iter().filter(|t| !t.messages.is_empty()).count();
                        let final_msg = format_phone_sync_final_message(
                            &self.sync_state,
                            added,
                            active_threads,
                        );
                        sink.emit(CoreEvent::PhoneSyncProgress {
                            progress: 1.0,
                            status: final_msg,
                        });
                        Ok((added, active_threads))
                    }
                    Err(e) => Err(anyhow::Error::from(e)),
                }
            }
            Err(e) => Err(e),
        };
        let cancelled = self.sync_state.phone_cancel.load(Ordering::Relaxed);
        match res {
            Ok((added, active_threads)) => {
                self.emit(CoreEvent::PhoneSyncFinished {
                    threads,
                    added,
                    active_threads,
                    cancelled,
                    error: None,
                });
            }
            Err(e) => {
                self.emit(CoreEvent::PhoneSyncFinished {
                    threads,
                    added: 0,
                    active_threads: 0,
                    cancelled,
                    error: Some(e.to_string()),
                });
            }
        }
        self.sync_state.phone_running.store(false, Ordering::SeqCst);
    }

    /// Cancel an in-progress cloud history sync or phone message sync.
    pub fn cancel_cloud_sync(&self) {
        self.sync_state.cloud_cancel.store(true, Ordering::Relaxed);
    }

    pub fn cancel_phone_sync(&self) {
        self.sync_state.phone_cancel.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::session::LoginInfo;

    #[test]
    fn apply_synced_profile_updates_and_preserves_login_avatar() {
        let mut s = Session::new(false, false, false).unwrap();
        s.login = Some(LoginInfo {
            uin: "100".into(),
            display_name: "Old Name".into(),
            avatar: String::new(),
            ..Default::default()
        });

        let updated = apply_synced_profile(
            &mut s,
            "100",
            "New Name",
            Some("https://s160-26-ava-talk.zadn.vn/sample.jpg"),
        );
        assert_eq!(
            updated.as_deref(),
            Some("https://s160-26-ava-talk.zadn.vn/sample.jpg")
        );
        assert_eq!(
            s.login.as_ref().map(|l| l.avatar.as_str()),
            Some("https://s160-26-ava-talk.zadn.vn/sample.jpg")
        );
        assert_eq!(
            s.login.as_ref().map(|l| l.display_name.as_str()),
            Some("New Name")
        );

        let preserved = apply_synced_profile(&mut s, "100", "", None);
        assert_eq!(
            preserved.as_deref(),
            Some("https://s160-26-ava-talk.zadn.vn/sample.jpg")
        );
        assert_eq!(
            s.login.as_ref().map(|l| l.avatar.as_str()),
            Some("https://s160-26-ava-talk.zadn.vn/sample.jpg")
        );
    }
}
