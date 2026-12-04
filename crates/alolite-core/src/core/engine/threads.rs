use std::sync::atomic::Ordering;
use std::sync::Arc;

use anyhow::Result;

use super::lifecycle::AtomicFlagGuard;
use super::store_handle::StoreHandle;
use super::sync_pipeline::{
    MessageSyncPipeline, PollTickOutcome, SessionSyncTransport, SyncPollContext, SyncRefreshContext,
};
use super::CoreEngine;
use crate::clock::unix_now;
use crate::core::events::CoreEvent;
use crate::protocol::messaging::polling::{get_cloud_messages, get_last_msgs};
use crate::protocol::messaging::threads::{
    delete_conversation, fetch_pinned_topics, get_hidden_conversations, get_pinned_refs,
    is_generic_thread_name, set_hidden_conversation, update_pinned_conversation,
    DeleteConversationAnchor, HiddenChatControlEvent, HiddenChatSnapshot, PinnedControlEvent,
    PinnedThreadRef,
};
use crate::protocol::messaging::unread::{
    get_mute_snapshot, set_mute_conversation, set_unread_mark, MuteSnapshot,
};
use crate::protocol::messaging::Thread;
use crate::protocol::session::{Session, SessionStatus};
use crate::protocol::social::groups::resolve_thread_names;
use crate::protocol::sync::{
    fetch_phone_messages, fetch_thread_history, format_phone_sync_final_message, SyncState,
};
use crate::protocol::wire::{strip_group_prefix, ActionAck};
use crate::storage::MessageCursor;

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
    epoch: u64,
    t: &mut Thread,
) -> Result<usize> {
    let id = t.id.clone();
    let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
    if !store.matches_account_epoch(&uin, epoch) {
        return Err(anyhow::Error::from(
            super::store_handle::StoreError::StaleEpoch,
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

pub(super) fn thread_id_aliases(thread_id: &str, is_group: bool) -> Vec<String> {
    let mut aliases = Vec::with_capacity(4);
    if !thread_id.is_empty() {
        aliases.push(thread_id.to_string());
    }
    if is_group {
        let clean = strip_group_prefix(thread_id).trim();
        if !clean.is_empty() {
            for cand in [
                clean.to_string(),
                format!("g{clean}"),
                format!("group_{clean}"),
            ] {
                if !aliases.contains(&cand) {
                    aliases.push(cand);
                }
            }
        }
    }
    aliases
}

pub(super) trait ThreadMutationTransport: Send + Sync {
    fn update_pinned(
        &self,
        thread_id: &str,
        is_group: bool,
        pin: bool,
    ) -> impl std::future::Future<Output = Result<ActionAck>> + Send;
    fn set_muted(
        &self,
        thread_id: &str,
        is_group: bool,
        duration_sec: i64,
        mute: bool,
    ) -> impl std::future::Future<Output = Result<ActionAck>> + Send;
    fn get_mute_snapshot(
        &self,
        now_unix: i64,
    ) -> impl std::future::Future<Output = Result<MuteSnapshot>> + Send;
    fn set_hidden(
        &self,
        thread_id: &str,
        is_group: bool,
        hide: bool,
    ) -> impl std::future::Future<Output = Result<ActionAck>> + Send;
    fn delete_conversation(
        &self,
        thread_id: &str,
        is_group: bool,
        anchor: &DeleteConversationAnchor,
    ) -> impl std::future::Future<Output = Result<ActionAck>> + Send;
}

struct SessionThreadMutationTransport<'a>(&'a Session);

impl ThreadMutationTransport for SessionThreadMutationTransport<'_> {
    async fn update_pinned(&self, thread_id: &str, is_group: bool, pin: bool) -> Result<ActionAck> {
        update_pinned_conversation(self.0, thread_id, is_group, pin).await
    }

    async fn set_muted(
        &self,
        thread_id: &str,
        is_group: bool,
        duration_sec: i64,
        mute: bool,
    ) -> Result<ActionAck> {
        set_mute_conversation(self.0, thread_id, is_group, duration_sec, mute).await
    }

    async fn get_mute_snapshot(&self, now_unix: i64) -> Result<MuteSnapshot> {
        get_mute_snapshot(self.0, now_unix).await
    }

    async fn set_hidden(&self, thread_id: &str, is_group: bool, hide: bool) -> Result<ActionAck> {
        set_hidden_conversation(self.0, thread_id, is_group, hide).await
    }

    async fn delete_conversation(
        &self,
        thread_id: &str,
        is_group: bool,
        anchor: &DeleteConversationAnchor,
    ) -> Result<ActionAck> {
        delete_conversation(self.0, thread_id, is_group, anchor).await
    }
}

fn ensure_ack_ok(ack: ActionAck, action: &str) -> Result<()> {
    if ack.is_ok() {
        return Ok(());
    }
    let code = ack.err_code().unwrap_or(-1);
    let msg = ack
        .error_message
        .unwrap_or_else(|| format!("{action} thất bại (mã {code})"));
    anyhow::bail!("{msg}");
}

impl CoreEngine {
    pub(super) fn canonical_thread_id(&self, thread_id: &str, is_group: bool) -> String {
        let clean = strip_group_prefix(thread_id).trim();
        if let Ok(known) = self.known_threads.lock() {
            if let Some((id, _, _)) = known.iter().find(|(id, _, grp)| {
                id == thread_id || (is_group && *grp && strip_group_prefix(id).trim() == clean)
            }) {
                return id.clone();
            }
        }
        thread_id.to_string()
    }

    pub(super) fn normalize_mute_map(
        &self,
        mutes: std::collections::HashMap<String, i64>,
    ) -> std::collections::HashMap<String, i64> {
        mutes
            .into_iter()
            .map(|(k, until)| {
                let is_group = k.starts_with('g') || k.starts_with("group_");
                (self.canonical_thread_id(&k, is_group), until)
            })
            .collect()
    }

    pub(super) fn sync_mute_snapshot_into_settings(
        &self,
        mutes: std::collections::HashMap<String, i64>,
    ) -> std::collections::HashMap<String, i64> {
        let normalized = self.normalize_mute_map(mutes);
        if let Some(updated) = self.settings.update_if_changed(|settings| {
            if settings.muted_threads == normalized {
                return false;
            }
            settings.muted_threads = normalized.clone();
            true
        }) {
            self.emit(CoreEvent::SettingsUpdated(updated));
        }
        normalized
    }

    pub async fn list_threads(&self, preview_msgs_per_thread: usize) -> Vec<Thread> {
        self.store.list_threads(preview_msgs_per_thread).await
    }

    pub async fn persist_threads(&self, threads_snapshot: Vec<Thread>) {
        self.store.persist_threads(threads_snapshot).await;
    }

    pub async fn pin_thread(&self, thread_id: &str, is_group: bool, pin: bool) -> Result<()> {
        let s = self.session_snapshot();
        self.pin_thread_with(
            &SessionThreadMutationTransport(&s),
            thread_id,
            is_group,
            pin,
        )
        .await
    }

    pub(super) async fn pin_thread_with<T: ThreadMutationTransport>(
        &self,
        transport: &T,
        thread_id: &str,
        is_group: bool,
        pin: bool,
    ) -> Result<()> {
        let ack = transport.update_pinned(thread_id, is_group, pin).await?;
        ensure_ack_ok(ack, "Ghim hội thoại")?;

        let canonical_id = self.canonical_thread_id(thread_id, is_group);
        let aliases = thread_id_aliases(thread_id, is_group);
        self.store
            .set_thread_pinned(&canonical_id, is_group, pin)
            .await;

        let updated = self.update_settings_with(|settings| {
            settings.pinned_threads.retain(|id| !aliases.contains(id));
            if pin {
                settings.pinned_threads.push(canonical_id);
            }
        });
        self.emit(CoreEvent::SettingsUpdated(updated));
        Ok(())
    }

    pub async fn mark_thread_unread(&self, thread_id: &str, is_group: bool, unread: bool) {
        self.store.mark_thread_unread(thread_id, unread).await;
        self.emit(CoreEvent::ThreadReadStateChanged {
            thread_id: thread_id.to_string(),
            last_seen_id: None,
            marked_unread: unread,
        });
        let s = self.session_snapshot();
        if let Err(err) = set_unread_mark(&s, thread_id, is_group, unread).await {
            crate::logger::log_error("threads", &format!("set_unread_mark: {err}"));
        }
    }

    pub fn mark_thread_read_local(&self, thread_id: &str) {
        self.emit(CoreEvent::ThreadReadStateChanged {
            thread_id: thread_id.to_string(),
            last_seen_id: None,
            marked_unread: false,
        });
    }

    pub async fn mute_thread(
        &self,
        thread_id: &str,
        is_group: bool,
        duration_sec: i64,
        mute: bool,
    ) -> Result<()> {
        let s = self.session_snapshot();
        self.mute_thread_with(
            &SessionThreadMutationTransport(&s),
            thread_id,
            is_group,
            duration_sec,
            mute,
        )
        .await
    }

    pub(super) async fn mute_thread_with<T: ThreadMutationTransport>(
        &self,
        transport: &T,
        thread_id: &str,
        is_group: bool,
        duration_sec: i64,
        mute: bool,
    ) -> Result<()> {
        let ack = transport
            .set_muted(thread_id, is_group, duration_sec, mute)
            .await?;
        ensure_ack_ok(
            ack,
            if mute {
                "Tắt thông báo hội thoại"
            } else {
                "Bật lại thông báo hội thoại"
            },
        )?;

        let now = unix_now();
        let (muted, muted_until, settings_until) = if mute && duration_sec != 0 {
            if duration_sec < 0 {
                (true, None, Some(-1))
            } else {
                let until = now.saturating_add(duration_sec);
                (true, Some(until), Some(until))
            }
        } else {
            (false, None, None)
        };

        let canonical_id = self.canonical_thread_id(thread_id, is_group);
        let aliases = thread_id_aliases(thread_id, is_group);
        self.store
            .set_thread_muted(&canonical_id, is_group, muted, muted_until)
            .await;

        let mut updated = self.update_settings_with(|settings| {
            for alias in &aliases {
                settings.muted_threads.remove(alias);
            }
            if let Some(until) = settings_until {
                settings.muted_threads.insert(canonical_id.clone(), until);
            }
        });

        if let Ok(snap) = transport.get_mute_snapshot(now).await {
            let mut normalized = self.normalize_mute_map(snap.mutes);
            for alias in &aliases {
                normalized.remove(alias);
            }
            if let Some(until) = settings_until {
                normalized.entry(canonical_id.clone()).or_insert(until);
            }
            updated = self.update_settings_with(|settings| {
                for alias in &aliases {
                    settings.muted_threads.remove(alias);
                }
                for (k, &until) in &normalized {
                    let grp = k.starts_with('g') || k.starts_with("group_");
                    for alias in thread_id_aliases(k, grp) {
                        if alias != *k {
                            settings.muted_threads.remove(&alias);
                        }
                    }
                    settings.muted_threads.insert(k.clone(), until);
                }
            });
            self.emit(CoreEvent::MuteSnapshotSynced(normalized));
        }

        self.emit(CoreEvent::SettingsUpdated(updated));
        Ok(())
    }

    pub async fn hide_thread(&self, thread_id: &str, is_group: bool, hide: bool) -> Result<()> {
        let s = self.session_snapshot();
        self.hide_thread_with(
            &SessionThreadMutationTransport(&s),
            thread_id,
            is_group,
            hide,
        )
        .await
    }

    pub(super) async fn hide_thread_with<T: ThreadMutationTransport>(
        &self,
        transport: &T,
        thread_id: &str,
        is_group: bool,
        hide: bool,
    ) -> Result<()> {
        let ack = transport.set_hidden(thread_id, is_group, hide).await?;
        ensure_ack_ok(ack, "Ẩn hội thoại")?;

        let canonical_id = self.canonical_thread_id(thread_id, is_group);
        let aliases = thread_id_aliases(thread_id, is_group);
        self.store
            .set_thread_hidden(&canonical_id, is_group, hide)
            .await;

        let updated = self.update_settings_with(|settings| {
            for alias in &aliases {
                settings.hidden_threads.remove(alias);
            }
            if hide {
                settings.hidden_threads.insert(canonical_id);
            }
        });
        self.emit(CoreEvent::SettingsUpdated(updated));
        Ok(())
    }

    pub async fn delete_thread(
        &self,
        thread_id: &str,
        is_group: bool,
        last_cli_msg_id: &str,
    ) -> Result<()> {
        let s = self.session_snapshot();
        self.delete_thread_with(
            &SessionThreadMutationTransport(&s),
            thread_id,
            is_group,
            last_cli_msg_id,
        )
        .await
    }

    async fn resolve_delete_conversation_anchor(
        &self,
        thread_id: &str,
        is_group: bool,
        own_uin: &str,
        fallback_cli_msg_id: &str,
    ) -> Option<DeleteConversationAnchor> {
        let aliases = thread_id_aliases(thread_id, is_group);
        let fallback_cli = fallback_cli_msg_id.trim();
        let fallback_cli = (!fallback_cli.is_empty()
            && !fallback_cli.starts_with("local_")
            && !fallback_cli.starts_with("out_"))
        .then_some(fallback_cli);

        let clean_peer = strip_group_prefix(thread_id).trim();
        let mut best: Option<(i64, DeleteConversationAnchor)> = None;

        for alias in aliases {
            let Ok(msgs) = self.store.messages_for(&alias, 20).await else {
                continue;
            };
            let Some(msg) = msgs.iter().rev().find(|m| {
                !m.msg_id.is_empty()
                    && !m.msg_id.starts_with("local_")
                    && !m.msg_id.starts_with("out_")
            }) else {
                continue;
            };

            let meta = serde_json::from_str::<crate::storage::threads::CachedMessageWireData>(
                &msg.raw_json,
            )
            .unwrap_or_default();

            let cli_msg_id = meta
                .client_message_id()
                .filter(|id| !id.starts_with("local_") && !id.starts_with("out_"))
                .or_else(|| fallback_cli.map(str::to_string))
                .or_else(|| (msg.ts > 0).then(|| msg.ts.to_string()))
                .unwrap_or_default();

            let sender_id = msg.sender_id.trim();
            let is_numeric_uid = !sender_id.is_empty()
                && sender_id != "0"
                && sender_id.chars().all(|c| c.is_ascii_digit());

            let owner_id = if msg.is_outgoing {
                own_uin.trim().to_string()
            } else if is_numeric_uid {
                sender_id.to_string()
            } else if !is_group && clean_peer.chars().all(|c| c.is_ascii_digit()) {
                clean_peer.to_string()
            } else {
                String::new()
            };

            let global_msg_id = msg
                .msg_id
                .split('_')
                .next()
                .unwrap_or(msg.msg_id.as_str())
                .trim()
                .to_string();

            let anchor = DeleteConversationAnchor {
                owner_id,
                cli_msg_id,
                global_msg_id,
            };
            if anchor.is_valid() && best.as_ref().is_none_or(|(best_ts, _)| msg.ts >= *best_ts) {
                best = Some((msg.ts, anchor));
            }
        }

        best.map(|(_, anchor)| anchor)
    }

    pub(super) async fn delete_thread_with<T: ThreadMutationTransport>(
        &self,
        transport: &T,
        thread_id: &str,
        is_group: bool,
        last_cli_msg_id: &str,
    ) -> Result<()> {
        let (_, uin, _, expected_epoch) = self.store.snapshot_location();
        if let Some(anchor) = self
            .resolve_delete_conversation_anchor(thread_id, is_group, &uin, last_cli_msg_id)
            .await
        {
            let ack = transport
                .delete_conversation(thread_id, is_group, &anchor)
                .await?;
            ensure_ack_ok(ack, "Xóa hội thoại")?;
        } else {
            crate::logger::log_tag(
                "threads",
                crate::logger::LogLevel::Info,
                &format!(
                    "delete_thread: no valid server message anchor for {thread_id}; deleting local data only"
                ),
            );
        }

        let canonical_id = self.canonical_thread_id(thread_id, is_group);
        let aliases = thread_id_aliases(thread_id, is_group);
        match self
            .store
            .delete_thread_for(&uin, expected_epoch, aliases.clone())
            .await
        {
            Ok(()) => {}
            Err(crate::core::engine::store_handle::StoreError::StaleEpoch) => return Ok(()),
            Err(e) => return Err(e.into()),
        }

        if self.store.current_epoch() != expected_epoch {
            return Ok(());
        }

        if let Ok(mut known) = self.known_threads.lock() {
            known.retain(|(id, _, _)| !aliases.iter().any(|alias| alias == id));
        }

        let mut settings_changed = false;
        let updated = self.update_settings_with(|settings| {
            let before_pinned = settings.pinned_threads.len();
            settings
                .pinned_threads
                .retain(|id| !aliases.iter().any(|alias| alias == id));
            settings_changed |= settings.pinned_threads.len() != before_pinned;
            for alias in &aliases {
                settings_changed |= settings.muted_threads.remove(alias).is_some();
                settings_changed |= settings.hidden_threads.remove(alias);
            }
        });
        if settings_changed {
            self.emit(CoreEvent::SettingsUpdated(updated));
        }
        self.emit(CoreEvent::ThreadDeleted {
            thread_id: canonical_id,
            aliases,
        });
        Ok(())
    }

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

    fn is_known_group_thread(&self, thread_id: &str) -> bool {
        if thread_id.starts_with('g') || thread_id.starts_with("group_") {
            return true;
        }
        let clean = strip_group_prefix(thread_id).trim();
        self.known_threads.lock().ok().is_some_and(|known| {
            known.iter().any(|(id, _, grp)| {
                *grp && (id == thread_id || strip_group_prefix(id).trim() == clean)
            })
        })
    }

    pub(super) async fn sync_pinned_conversations(
        &self,
        s: &Session,
        expected_uin: &str,
        expected_epoch: u64,
    ) {
        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return;
        }
        match get_pinned_refs(s).await {
            Ok(pinned) => {
                self.apply_pinned_snapshot(expected_uin, expected_epoch, pinned)
                    .await;
            }
            Err(e) => {
                crate::logger::log_error("core::sync_pinned_conversations", &e.to_string());
            }
        }
    }

    pub(super) async fn apply_pinned_snapshot(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        pinned: Vec<PinnedThreadRef>,
    ) {
        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return;
        }
        let mut normalized = Vec::with_capacity(pinned.len());
        let mut group_flags = std::collections::HashMap::with_capacity(pinned.len());
        for item in pinned {
            let canonical_id = self.canonical_thread_id(&item.thread_id, item.is_group);
            if !normalized.contains(&canonical_id) {
                group_flags.insert(canonical_id.clone(), item.is_group);
                normalized.push(canonical_id);
            }
        }

        let prev_pinned = self.settings().pinned_threads;
        for removed in &prev_pinned {
            if !self
                .store
                .matches_account_epoch(expected_uin, expected_epoch)
            {
                return;
            }
            if !normalized.contains(removed) {
                let is_group = self.is_known_group_thread(removed);
                self.store
                    .set_thread_pinned_for(expected_uin, expected_epoch, removed, is_group, false)
                    .await;
            }
        }
        for added in &normalized {
            if !self
                .store
                .matches_account_epoch(expected_uin, expected_epoch)
            {
                return;
            }
            if !prev_pinned.contains(added) {
                let is_group = group_flags.get(added).copied().unwrap_or(false);
                self.store
                    .set_thread_pinned_for(expected_uin, expected_epoch, added, is_group, true)
                    .await;
            }
        }

        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return;
        }
        if let Some(updated) = self.settings.update_if_changed(|settings| {
            if settings.pinned_threads == normalized {
                return false;
            }
            settings.pinned_threads = normalized.clone();
            true
        }) {
            self.emit(CoreEvent::SettingsUpdated(updated));
        }
    }

    pub(super) async fn apply_pinned_controls(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        mut events: Vec<PinnedControlEvent>,
    ) {
        if events.is_empty()
            || !self
                .store
                .matches_account_epoch(expected_uin, expected_epoch)
        {
            return;
        }
        events.sort_by_key(|e| e.ts);
        let mut deltas: Vec<(String, Vec<String>, bool, bool)> = Vec::new();
        for ev in events {
            for item in ev.items {
                let canonical_id = self.canonical_thread_id(&item.thread_id, item.is_group);
                let aliases = thread_id_aliases(&item.thread_id, item.is_group);
                deltas.push((canonical_id, aliases, item.is_group, ev.pin));
            }
        }

        for (canonical_id, _, is_group, pin) in &deltas {
            if !self
                .store
                .matches_account_epoch(expected_uin, expected_epoch)
            {
                return;
            }
            self.store
                .set_thread_pinned_for(expected_uin, expected_epoch, canonical_id, *is_group, *pin)
                .await;
        }

        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return;
        }
        if let Some(updated) = self.settings.update_if_changed(|settings| {
            let mut next = settings.pinned_threads.clone();
            for (canonical_id, aliases, _, pin) in &deltas {
                next.retain(|id| id != canonical_id && !aliases.contains(id));
                if *pin {
                    next.push(canonical_id.clone());
                }
            }
            if settings.pinned_threads == next {
                return false;
            }
            settings.pinned_threads = next;
            true
        }) {
            self.emit(CoreEvent::SettingsUpdated(updated));
        }
    }

    pub(super) async fn sync_hidden_conversations(&self, s: &Session) {
        match get_hidden_conversations(s).await {
            Ok(snapshot) => self.apply_hidden_chat_snapshot(snapshot).await,
            Err(e) => {
                crate::logger::log_error("core::sync_hidden_conversations", &e.to_string());
            }
        }
    }

    pub(super) async fn write_hidden_pin_file(&self, pin_hash: String) -> std::io::Result<()> {
        let pin_path = self.paths.data_dir().join("hidden_pin.sha256");
        tokio::task::spawn_blocking(move || std::fs::write(&pin_path, &pin_hash))
            .await
            .unwrap_or_else(|e| Err(std::io::Error::other(e)))
    }

    pub(super) async fn remove_hidden_pin_file(&self) {
        let pin_path = self.paths.data_dir().join("hidden_pin.sha256");
        match tokio::task::spawn_blocking(move || std::fs::remove_file(&pin_path)).await {
            Ok(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => {
                crate::logger::log_error("core::remove_hidden_pin_file", &e.to_string());
            }
            Err(e) => {
                crate::logger::log_error("core::remove_hidden_pin_file", &e.to_string());
            }
            _ => {}
        }
    }

    pub(super) async fn read_hidden_pin_file(&self) -> String {
        let pin_path = self.paths.data_dir().join("hidden_pin.sha256");
        tokio::task::spawn_blocking(move || std::fs::read_to_string(&pin_path).unwrap_or_default())
            .await
            .unwrap_or_default()
    }

    pub(super) async fn apply_hidden_chat_snapshot(&self, snapshot: HiddenChatSnapshot) {
        let has_pin = if let Some(pin_hash) = snapshot.pin_hash {
            if let Err(e) = self.write_hidden_pin_file(pin_hash).await {
                crate::logger::log_error("core::write_hidden_pin_file", &e.to_string());
            }
            true
        } else {
            self.remove_hidden_pin_file().await;
            false
        };

        let mut server_set = std::collections::HashSet::with_capacity(snapshot.threads.len());
        let mut group_flags = std::collections::HashMap::with_capacity(snapshot.threads.len());
        for item in snapshot.threads {
            let canonical_id = self.canonical_thread_id(&item.thread_id, item.is_group);
            group_flags.insert(canonical_id.clone(), item.is_group);
            server_set.insert(canonical_id);
        }

        let prev_hidden = self.settings().hidden_threads;
        for removed in prev_hidden.difference(&server_set) {
            let is_group = removed.starts_with('g') || removed.starts_with("group_");
            self.store.set_thread_hidden(removed, is_group, false).await;
        }
        for added in server_set.difference(&prev_hidden) {
            let is_group = group_flags.get(added).copied().unwrap_or(false);
            self.store.set_thread_hidden(added, is_group, true).await;
        }

        if let Some(updated) = self.settings.update_if_changed(|settings| {
            let mut changed = false;
            if settings.hidden_chat_pin_configured != has_pin {
                settings.hidden_chat_pin_configured = has_pin;
                changed = true;
            }
            if settings.hidden_threads != server_set {
                settings.hidden_threads = server_set.clone();
                changed = true;
            }
            changed
        }) {
            self.emit(CoreEvent::SettingsUpdated(updated));
        }
    }

    pub(super) async fn apply_hidden_chat_controls(&self, events: Vec<HiddenChatControlEvent>) {
        if events.is_empty() {
            return;
        }
        let mut pin_configured: Option<bool> = None;
        let mut hidden_set = self.settings().hidden_threads;

        for ev in events {
            match ev {
                HiddenChatControlEvent::AddRemove {
                    add_items,
                    del_items,
                } => {
                    for item in del_items {
                        let canonical_id = self.canonical_thread_id(&item.thread_id, item.is_group);
                        for alias in thread_id_aliases(&item.thread_id, item.is_group) {
                            hidden_set.remove(&alias);
                        }
                        hidden_set.remove(&canonical_id);
                        self.store
                            .set_thread_hidden(&canonical_id, item.is_group, false)
                            .await;
                    }
                    for item in add_items {
                        let canonical_id = self.canonical_thread_id(&item.thread_id, item.is_group);
                        for alias in thread_id_aliases(&item.thread_id, item.is_group) {
                            hidden_set.remove(&alias);
                        }
                        hidden_set.insert(canonical_id.clone());
                        self.store
                            .set_thread_hidden(&canonical_id, item.is_group, true)
                            .await;
                    }
                }
                HiddenChatControlEvent::ChangePin { pin_hash } => {
                    if let Err(e) = self.write_hidden_pin_file(pin_hash).await {
                        crate::logger::log_error("core::write_hidden_pin_file", &e.to_string());
                    }
                    pin_configured = Some(true);
                }
                HiddenChatControlEvent::Reset => {
                    self.remove_hidden_pin_file().await;
                    for prev_id in hidden_set.drain() {
                        let is_group = prev_id.starts_with('g') || prev_id.starts_with("group_");
                        self.store
                            .set_thread_hidden(&prev_id, is_group, false)
                            .await;
                    }
                    pin_configured = Some(false);
                }
            }
        }

        if let Some(updated) = self.settings.update_if_changed(|settings| {
            let mut changed = false;
            if let Some(cfg) = pin_configured {
                if settings.hidden_chat_pin_configured != cfg {
                    settings.hidden_chat_pin_configured = cfg;
                    changed = true;
                }
            }
            if settings.hidden_threads != hidden_set {
                settings.hidden_threads = hidden_set.clone();
                changed = true;
            }
            changed
        }) {
            self.emit(CoreEvent::SettingsUpdated(updated));
        }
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
                super::store_handle::StoreError::StaleEpoch,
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
                        Err(super::store_handle::StoreError::StaleEpoch) => {
                            stale_epoch = true;
                            Err(anyhow::Error::from(
                                super::store_handle::StoreError::StaleEpoch,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::session::LoginInfo;

    #[test]
    fn apply_synced_profile_updates_and_preserves_login_avatar() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::new(
            crate::common::data_dir::AppPaths::new(dir.path()),
            false,
            false,
        )
        .unwrap();
        s.login = Some(LoginInfo {
            uin: "100".into(),
            display_name: "Old Name".into(),
            avatar: String::new(),
            zpw_enk: String::new(),
            zpw_sek: String::new(),
            send2me_id: String::new(),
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

    struct StubThreadTransport {
        pin_err: Option<&'static str>,
        mute_ack: ActionAck,
        hide_ack: ActionAck,
        delete_ack: ActionAck,
        delete_err: Option<&'static str>,
        mute_snapshot: std::collections::HashMap<String, i64>,
    }

    impl Default for StubThreadTransport {
        fn default() -> Self {
            Self {
                pin_err: None,
                mute_ack: ActionAck::ok(),
                hide_ack: ActionAck::ok(),
                delete_ack: ActionAck::ok(),
                delete_err: None,
                mute_snapshot: std::collections::HashMap::new(),
            }
        }
    }

    impl ThreadMutationTransport for StubThreadTransport {
        async fn update_pinned(
            &self,
            _thread_id: &str,
            _is_group: bool,
            _pin: bool,
        ) -> Result<ActionAck> {
            if let Some(msg) = self.pin_err {
                anyhow::bail!("{msg}");
            }
            Ok(ActionAck::ok())
        }

        async fn set_muted(
            &self,
            _thread_id: &str,
            _is_group: bool,
            _duration_sec: i64,
            _mute: bool,
        ) -> Result<ActionAck> {
            Ok(self.mute_ack.clone())
        }

        async fn get_mute_snapshot(&self, _now_unix: i64) -> Result<MuteSnapshot> {
            let mut snap = MuteSnapshot::default();
            snap.mutes = self.mute_snapshot.clone();
            Ok(snap)
        }

        async fn set_hidden(
            &self,
            _thread_id: &str,
            _is_group: bool,
            _hide: bool,
        ) -> Result<ActionAck> {
            Ok(self.hide_ack.clone())
        }

        async fn delete_conversation(
            &self,
            _thread_id: &str,
            _is_group: bool,
            _anchor: &DeleteConversationAnchor,
        ) -> Result<ActionAck> {
            if let Some(msg) = self.delete_err {
                anyhow::bail!("{msg}");
            }
            Ok(self.delete_ack.clone())
        }
    }

    struct CollectSink(Arc<std::sync::Mutex<Vec<CoreEvent>>>);
    impl crate::core::events::CoreEventSink for CollectSink {
        fn emit(&self, event: CoreEvent) {
            self.0.lock().unwrap().push(event);
        }
    }

    #[tokio::test]
    async fn pin_mute_hide_sync_app_settings_store_and_canonical_group_ids() {
        let dir = tempfile::tempdir().unwrap();
        let db_file = dir.path().join("pin-mute-hide.db");
        let db_path = db_file.to_string_lossy().into_owned();

        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = Arc::new(CollectSink(Arc::clone(&events)));
        let mut session = Session::new(
            crate::common::data_dir::AppPaths::new(dir.path()),
            false,
            false,
        )
        .unwrap();
        session.login = Some(LoginInfo {
            uin: "100".into(),
            display_name: "Tester".into(),
            zpw_enk: String::new(),
            zpw_sek: String::new(),
            send2me_id: String::new(),
            avatar: String::new(),
        });
        let engine = CoreEngine::builder(session)
            .db_path(&db_path)
            .sink(sink)
            .call_audio_mode(crate::core::CallAudioMode::Null)
            .persist_settings(false)
            .build();
        engine
            .store
            .persist_threads(vec![Thread {
                id: "12345".into(),
                name: "Group A".into(),
                is_group: true,
                ..Default::default()
            }])
            .await;
        engine.set_known_threads(vec![("12345".into(), "Group A".into(), true)]);

        // Seed stale g-prefixed alias in AppSettings to verify canonical cleanup.
        let mut initial = engine.settings();
        initial.muted_threads.insert("g12345".into(), -1);
        engine.save_settings(initial);

        let transport = StubThreadTransport {
            mute_snapshot: [("g12345".to_string(), -1)].into_iter().collect(),
            ..Default::default()
        };

        engine
            .pin_thread_with(&transport, "g12345", true, true)
            .await
            .unwrap();
        assert_eq!(engine.settings().pinned_threads, vec!["12345".to_string()]);

        engine
            .mute_thread_with(&transport, "g12345", true, -1, true)
            .await
            .unwrap();
        assert_eq!(engine.settings().muted_threads.get("12345"), Some(&-1));
        assert!(!engine.settings().muted_threads.contains_key("g12345"));

        // Verify SQLite persisted mute state onto the matching "12345" thread row.
        let unreads = engine.store.load_thread_unreads_for("100").await;
        assert!(unreads.get("12345").is_some_and(|u| u.muted));

        // Unmute cleans up both canonical and alias keys and clears SQLite mute.
        let unmute_transport = StubThreadTransport::default();
        engine
            .mute_thread_with(&unmute_transport, "12345", true, 0, false)
            .await
            .unwrap();
        assert!(!engine.settings().muted_threads.contains_key("12345"));
        assert!(!engine.settings().muted_threads.contains_key("g12345"));
        let unreads_after = engine.store.load_thread_unreads_for("100").await;
        assert!(unreads_after.get("12345").is_some_and(|u| !u.muted));

        engine
            .hide_thread_with(&transport, "g12345", true, true)
            .await
            .unwrap();
        assert!(engine.settings().hidden_threads.contains("12345"));
        assert!(!engine.settings().hidden_threads.contains("g12345"));

        let captured = events.lock().unwrap();
        assert!(
            captured.iter().any(
                |e| matches!(e, CoreEvent::SettingsUpdated(s) if s.hidden_threads.contains("12345"))
            ),
            "expected CoreEvent::SettingsUpdated to be emitted"
        );
    }

    #[tokio::test]
    async fn pin_mute_hide_failure_leaves_settings_and_store_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = Arc::new(CollectSink(Arc::clone(&events)));
        let session = Session::new(
            crate::common::data_dir::AppPaths::new(dir.path()),
            false,
            false,
        )
        .unwrap();
        let engine = CoreEngine::builder(session)
            .db_path(":memory:")
            .sink(sink)
            .call_audio_mode(crate::core::CallAudioMode::Null)
            .persist_settings(false)
            .build();

        let failing_transport = StubThreadTransport {
            pin_err: Some("network error"),
            mute_ack: ActionAck {
                error_code: Some(600),
                error_message: Some("Session expired".into()),
            },
            hide_ack: ActionAck {
                error_code: Some(500),
                error_message: Some("Server error".into()),
            },
            ..Default::default()
        };

        assert!(engine
            .pin_thread_with(&failing_transport, "t1", false, true)
            .await
            .is_err());
        assert!(engine
            .mute_thread_with(&failing_transport, "t1", false, -1, true)
            .await
            .is_err());
        assert!(engine
            .hide_thread_with(&failing_transport, "t1", false, true)
            .await
            .is_err());

        let settings = engine.settings();
        assert!(settings.pinned_threads.is_empty());
        assert!(settings.muted_threads.is_empty());
        assert!(settings.hidden_threads.is_empty());
        assert!(events.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn sync_mute_snapshot_into_settings_prunes_unmuted_and_emits_only_on_change() {
        let dir = tempfile::tempdir().unwrap();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = Arc::new(CollectSink(Arc::clone(&events)));
        let session = Session::new(
            crate::common::data_dir::AppPaths::new(dir.path()),
            false,
            false,
        )
        .unwrap();
        let engine = CoreEngine::builder(session)
            .db_path(":memory:")
            .sink(sink)
            .call_audio_mode(crate::core::CallAudioMode::Null)
            .persist_settings(false)
            .build();
        engine.set_known_threads(vec![("12345".into(), "Group A".into(), true)]);

        let mut initial = engine.settings();
        initial.muted_threads.insert("g12345".into(), -1);
        initial.muted_threads.insert("peer_stale".into(), -1);
        engine.save_settings(initial);
        assert_eq!(
            events
                .lock()
                .unwrap()
                .iter()
                .filter(|e| matches!(e, CoreEvent::SettingsUpdated(_)))
                .count(),
            1
        );
        events.lock().unwrap().clear();

        let remote = [("g12345".to_string(), -1)]
            .into_iter()
            .collect::<std::collections::HashMap<_, _>>();
        let normalized = engine.sync_mute_snapshot_into_settings(remote.clone());
        assert_eq!(normalized.get("12345"), Some(&-1));
        assert!(!normalized.contains_key("g12345"));

        let after_first = engine.settings();
        assert_eq!(after_first.muted_threads.get("12345"), Some(&-1));
        assert!(!after_first.muted_threads.contains_key("g12345"));
        assert!(
            !after_first.muted_threads.contains_key("peer_stale"),
            "expected remotely unmuted peer_stale to be pruned"
        );
        assert_eq!(
            events
                .lock()
                .unwrap()
                .iter()
                .filter(|e| matches!(e, CoreEvent::SettingsUpdated(_)))
                .count(),
            1
        );

        events.lock().unwrap().clear();
        let _ = engine.sync_mute_snapshot_into_settings(remote);
        assert!(
            events.lock().unwrap().is_empty(),
            "unchanged mute snapshot should not re-emit SettingsUpdated"
        );
    }

    #[tokio::test]
    async fn delete_thread_with_removes_store_cache_settings_and_emits_event() {
        use std::sync::{Arc, Mutex as StdMutex};

        struct CollectSink(Arc<StdMutex<Vec<CoreEvent>>>);
        impl crate::core::events::CoreEventSink for CollectSink {
            fn emit(&self, event: CoreEvent) {
                self.0.lock().unwrap().push(event);
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let paths = crate::common::data_dir::AppPaths::new(dir.path());
        let session = Session::new(paths.clone(), false, false).unwrap();
        let events = Arc::new(StdMutex::new(Vec::new()));
        let engine = CoreEngine::builder(session)
            .call_audio_mode(crate::core::CallAudioMode::Null)
            .persist_settings(false)
            .sink(Arc::new(CollectSink(Arc::clone(&events))))
            .build();
        engine.store.switch_account("uin_del");

        let seed = vec![
            Thread {
                id: "g77".into(),
                name: "Group 77".into(),
                is_group: true,
                messages: vec![crate::protocol::messaging::ChatMessage {
                    id: "m1".into(),
                    text: "hello".into(),
                    ts: 1000,
                    ..Default::default()
                }],
                ..Default::default()
            },
            Thread {
                id: "u88".into(),
                name: "Keep User".into(),
                ..Default::default()
            },
        ];
        engine
            .store
            .persist_refresh_for("uin_del", engine.store.current_epoch(), seed, None)
            .await
            .unwrap();
        engine.update_settings_with(|s| {
            s.pinned_threads.push("g77".into());
            s.hidden_threads.insert("g77".into());
        });

        let transport = StubThreadTransport::default();
        engine
            .delete_thread_with(&transport, "g77", true, "m1")
            .await
            .unwrap();

        assert!(engine.get_messages("g77", 10).await.unwrap().is_empty());
        let cached = engine.store.load_cached_threads().await;
        assert_eq!(cached.len(), 1);
        assert_eq!(cached[0].id, "u88");
        let settings = engine.settings();
        assert!(!settings.pinned_threads.iter().any(|id| id == "g77"));
        assert!(!settings.hidden_threads.contains("g77"));

        let emitted = events.lock().unwrap();
        assert!(emitted.iter().any(|ev| matches!(
            ev,
            CoreEvent::ThreadDeleted { thread_id, aliases }
                if thread_id == "g77" && aliases.contains(&"g77".to_string())
        )));
    }

    #[tokio::test]
    async fn delete_thread_with_propagates_error_and_preserves_local_data() {
        let dir = tempfile::tempdir().unwrap();
        let paths = crate::common::data_dir::AppPaths::new(dir.path());
        let session = Session::new(paths, false, false).unwrap();
        let engine = CoreEngine::builder(session)
            .call_audio_mode(crate::core::CallAudioMode::Null)
            .persist_settings(false)
            .build();
        engine.store.switch_account("uin_err");

        let seed = vec![Thread {
            id: "55001".into(),
            name: "Keep On Failure".into(),
            messages: vec![crate::protocol::messaging::ChatMessage {
                id: "m1".into(),
                sender: "55001".into(),
                text: "hello".into(),
                ts: 1000,
                ..Default::default()
            }],
            ..Default::default()
        }];
        engine
            .store
            .persist_refresh_for("uin_err", engine.store.current_epoch(), seed, None)
            .await
            .unwrap();

        let transport = StubThreadTransport {
            delete_err: Some("server rejected delete"),
            ..Default::default()
        };
        let err = engine
            .delete_thread_with(&transport, "55001", false, "c1")
            .await
            .unwrap_err();
        assert!(err.to_string().contains("server rejected delete"));

        let cached = engine.store.load_cached_threads().await;
        assert_eq!(cached.len(), 1);
        assert_eq!(cached[0].id, "55001");
    }

    #[tokio::test]
    async fn delete_thread_with_skips_remote_when_no_valid_server_anchor_exists() {
        let dir = tempfile::tempdir().unwrap();
        let paths = crate::common::data_dir::AppPaths::new(dir.path());
        let session = Session::new(paths, false, false).unwrap();
        let engine = CoreEngine::builder(session)
            .call_audio_mode(crate::core::CallAudioMode::Null)
            .persist_settings(false)
            .build();
        engine.store.switch_account("uin_local_only");

        let seed = vec![Thread {
            id: "u66".into(),
            name: "Local Only".into(),
            messages: vec![crate::protocol::messaging::ChatMessage {
                id: "local_123".into(),
                sender: "uin_local_only".into(),
                text: "unsent".into(),
                ts: 1000,
                is_outgoing: true,
                ..Default::default()
            }],
            ..Default::default()
        }];
        engine
            .store
            .persist_refresh_for("uin_local_only", engine.store.current_epoch(), seed, None)
            .await
            .unwrap();

        let transport = StubThreadTransport {
            delete_err: Some("remote should not be called"),
            ..Default::default()
        };
        engine
            .delete_thread_with(&transport, "u66", false, "")
            .await
            .unwrap();

        assert!(engine.store.load_cached_threads().await.is_empty());
    }

    #[tokio::test]
    async fn resolve_delete_anchor_ignores_non_numeric_sender_name_in_1on1() {
        let dir = tempfile::tempdir().unwrap();
        let paths = crate::common::data_dir::AppPaths::new(dir.path());
        let session = Session::new(paths, false, false).unwrap();
        let engine = CoreEngine::builder(session)
            .call_audio_mode(crate::core::CallAudioMode::Null)
            .persist_settings(false)
            .build();
        engine.store.switch_account("100001");

        let seed = vec![Thread {
            id: "7849722722307246318".into(),
            name: "Peer".into(),
            messages: vec![crate::protocol::messaging::ChatMessage {
                id: "8558233949971".into(),
                client_message_id: "1796304718676".into(),
                sender: "Display Name".into(),
                text: "hi".into(),
                ts: 1_796_304_718_676,
                is_outgoing: false,
                ..Default::default()
            }],
            ..Default::default()
        }];
        engine
            .store
            .persist_refresh_for("100001", engine.store.current_epoch(), seed, None)
            .await
            .unwrap();

        let anchor = engine
            .resolve_delete_conversation_anchor("7849722722307246318", false, "100001", "")
            .await
            .expect("should resolve numeric peer UID");
        assert_eq!(anchor.owner_id, "7849722722307246318");
        assert_eq!(anchor.cli_msg_id, "1796304718676");
        assert_eq!(anchor.global_msg_id, "8558233949971");
    }

    #[tokio::test]
    async fn ws_hidden_chat_controls_sync_add_remove_change_pin_and_reset() {
        let dir = tempfile::tempdir().unwrap();
        let paths = crate::common::data_dir::AppPaths::new(dir.path());
        let mut session = Session::new(paths, false, false).unwrap();
        session.login = Some(crate::protocol::session::LoginInfo {
            uin: "100001".into(),
            display_name: "Me".into(),
            zpw_enk: String::new(),
            zpw_sek: String::new(),
            send2me_id: String::new(),
            avatar: String::new(),
        });
        let events = Arc::new(std::sync::Mutex::new(Vec::<CoreEvent>::new()));
        let sink: Arc<dyn crate::core::events::CoreEventSink> =
            Arc::new(CollectSink(Arc::clone(&events)));
        let engine = CoreEngine::builder(session.clone())
            .sink(sink)
            .call_audio_mode(crate::core::CallAudioMode::Null)
            .persist_settings(false)
            .build();
        engine.store.switch_account("100001");
        engine
            .known_threads
            .lock()
            .unwrap()
            .push(("20002".into(), "Dev Group".into(), true));

        // 1. Remote Web/Mobile hides 1:1 thread "10001" and group "20002" via WS 601
        let add_ev = crate::socket::WsEvent {
            version: 1,
            cmd: crate::protocol::registry::ws::CTRL_PUSH_CTRL,
            sub_cmd: 0,
            payload: serde_json::json!({
                "data": {
                    "controls": [{
                        "content": {
                            "act_type": "hidden_chat",
                            "act": "add_remove",
                            "data": "{\"add_items\":[{\"thread_id\":\"10001\",\"is_group\":0},{\"thread_id\":\"20002\",\"is_group\":1}],\"del_items\":[]}"
                        }
                    }]
                }
            }),
            ws_cursor_snapshot: None,
        };
        engine.handle_ws_event(&session, add_ev).await;

        let settings = engine.settings();
        assert!(settings.hidden_threads.contains("10001"));
        assert!(settings.hidden_threads.contains("20002"));
        assert!(
            events.lock().unwrap().iter().any(|e| matches!(
                e,
                CoreEvent::SettingsUpdated(s)
                    if s.hidden_threads.contains("10001") && s.hidden_threads.contains("20002")
            )),
            "WS hidden_chat add_remove must emit CoreEvent::SettingsUpdated"
        );

        // 2. Remote change_pin via WS 602
        let pin_ev = crate::socket::WsEvent {
            version: 1,
            cmd: crate::protocol::registry::ws::CTRL_ACTION,
            sub_cmd: 0,
            payload: serde_json::json!({
                "data": {
                    "controls": [{
                        "content": {
                            "act_type": "hidden_chat",
                            "act": "change_pin",
                            "data": { "pin": "81dc9bdb52d04dc20036dbd8313ed055" }
                        }
                    }]
                }
            }),
            ws_cursor_snapshot: None,
        };
        engine.handle_ws_event(&session, pin_ev).await;
        assert!(engine.settings().hidden_chat_pin_configured);
        let pin_disk =
            std::fs::read_to_string(engine.paths().data_dir().join("hidden_pin.sha256")).unwrap();
        assert_eq!(pin_disk, "81dc9bdb52d04dc20036dbd8313ed055");

        // 3. Remote unhide of "10001" via WS 603
        let del_ev = crate::socket::WsEvent {
            version: 1,
            cmd: crate::protocol::registry::ws::CTRL_PULL_CTRL,
            sub_cmd: 0,
            payload: serde_json::json!({
                "data": {
                    "controls": [{
                        "content": {
                            "act_type": "hidden_chat",
                            "act": "add_remove",
                            "data": {
                                "add_items": [],
                                "del_items": [{ "thread_id": "10001", "is_group": 0 }]
                            }
                        }
                    }]
                }
            }),
            ws_cursor_snapshot: None,
        };
        engine.handle_ws_event(&session, del_ev).await;
        assert!(!engine.settings().hidden_threads.contains("10001"));
        assert!(engine.settings().hidden_threads.contains("20002"));

        // 4. Remote reset clears PIN and all hidden threads
        let reset_ev = crate::socket::WsEvent {
            version: 1,
            cmd: crate::protocol::registry::ws::CTRL_PUSH_CTRL,
            sub_cmd: 0,
            payload: serde_json::json!({
                "data": {
                    "controls": [{
                        "content": {
                            "act_type": "hidden_chat",
                            "act": "reset",
                            "data": ""
                        }
                    }]
                }
            }),
            ws_cursor_snapshot: None,
        };
        engine.handle_ws_event(&session, reset_ev).await;
        assert!(!engine.settings().hidden_chat_pin_configured);
        assert!(engine.settings().hidden_threads.is_empty());
        assert!(!engine.paths().data_dir().join("hidden_pin.sha256").exists());
    }

    #[tokio::test]
    async fn apply_hidden_chat_snapshot_syncs_pin_canonical_ids_and_emits_settings_updated() {
        let dir = tempfile::tempdir().unwrap();
        let paths = crate::common::data_dir::AppPaths::new(dir.path());
        let session = Session::new(paths, false, false).unwrap();
        let events = Arc::new(std::sync::Mutex::new(Vec::<CoreEvent>::new()));
        let sink: Arc<dyn crate::core::events::CoreEventSink> =
            Arc::new(CollectSink(Arc::clone(&events)));
        let engine = CoreEngine::builder(session)
            .sink(sink)
            .call_audio_mode(crate::core::CallAudioMode::Null)
            .persist_settings(false)
            .build();
        engine.store.switch_account("100001");
        engine
            .known_threads
            .lock()
            .unwrap()
            .push(("g555".into(), "Team".into(), true));

        engine
            .apply_hidden_chat_snapshot(HiddenChatSnapshot {
                pin_hash: Some("d93591bdf7860e1e4ee2fca799911215".into()),
                threads: vec![
                    crate::protocol::messaging::threads::HiddenChatThreadRef {
                        thread_id: "555".into(),
                        is_group: true,
                    },
                    crate::protocol::messaging::threads::HiddenChatThreadRef {
                        thread_id: "900".into(),
                        is_group: false,
                    },
                ],
            })
            .await;

        let settings = engine.settings();
        assert!(settings.hidden_chat_pin_configured);
        assert!(settings.hidden_threads.contains("g555"));
        assert!(settings.hidden_threads.contains("900"));
        assert!(
            events.lock().unwrap().iter().any(|e| matches!(
                e,
                CoreEvent::SettingsUpdated(s)
                    if s.hidden_chat_pin_configured
                        && s.hidden_threads.contains("g555")
                        && s.hidden_threads.contains("900")
            )),
            "apply_hidden_chat_snapshot must emit CoreEvent::SettingsUpdated"
        );
    }

    #[tokio::test]
    async fn apply_pinned_snapshot_syncs_pin_and_unpin_and_emits_settings_updated() {
        let dir = tempfile::tempdir().unwrap();
        let paths = crate::common::data_dir::AppPaths::new(dir.path());
        let session = Session::new(paths, false, false).unwrap();
        let events = Arc::new(std::sync::Mutex::new(Vec::<CoreEvent>::new()));
        let sink: Arc<dyn crate::core::events::CoreEventSink> =
            Arc::new(CollectSink(Arc::clone(&events)));
        let engine = CoreEngine::builder(session)
            .sink(sink)
            .call_audio_mode(crate::core::CallAudioMode::Null)
            .persist_settings(false)
            .build();
        engine.store.switch_account("100001");
        engine
            .known_threads
            .lock()
            .unwrap()
            .push(("g555".into(), "Team".into(), true));
        engine.update_settings_with(|s| {
            s.pinned_threads = vec!["old_pin".into()];
        });

        let epoch = engine.store.current_epoch();
        engine
            .apply_pinned_snapshot(
                "100001",
                epoch,
                vec![
                    PinnedThreadRef {
                        thread_id: "555".into(),
                        is_group: true,
                    },
                    PinnedThreadRef {
                        thread_id: "900".into(),
                        is_group: false,
                    },
                ],
            )
            .await;

        assert_eq!(engine.settings().pinned_threads, vec!["g555", "900"]);
        assert!(events.lock().unwrap().iter().any(|e| matches!(
            e,
            CoreEvent::SettingsUpdated(s) if s.pinned_threads == vec!["g555", "900"]
        )));

        engine.store.switch_account("200002");
        engine
            .apply_pinned_snapshot("100001", epoch, Vec::new())
            .await;
        assert_eq!(engine.settings().pinned_threads, vec!["g555", "900"]);

        let new_epoch = engine.store.current_epoch();
        engine
            .apply_pinned_snapshot("200002", new_epoch, Vec::new())
            .await;
        assert!(engine.settings().pinned_threads.is_empty());
    }

    #[tokio::test]
    async fn ws_pinned_convers_controls_sync_pin_and_unpin() {
        let dir = tempfile::tempdir().unwrap();
        let paths = crate::common::data_dir::AppPaths::new(dir.path());
        let mut session = Session::new(paths, false, false).unwrap();
        session.login = Some(crate::protocol::session::LoginInfo {
            uin: "100001".into(),
            display_name: "Me".into(),
            zpw_enk: String::new(),
            zpw_sek: String::new(),
            send2me_id: String::new(),
            avatar: String::new(),
        });
        let events = Arc::new(std::sync::Mutex::new(Vec::<CoreEvent>::new()));
        let sink: Arc<dyn crate::core::events::CoreEventSink> =
            Arc::new(CollectSink(Arc::clone(&events)));
        let engine = CoreEngine::builder(session.clone())
            .sink(sink)
            .call_audio_mode(crate::core::CallAudioMode::Null)
            .persist_settings(false)
            .build();
        engine.store.switch_account("100001");
        engine
            .known_threads
            .lock()
            .unwrap()
            .push(("20002".into(), "Dev Group".into(), true));

        let pin_ev = crate::socket::WsEvent {
            version: 1,
            cmd: crate::protocol::registry::ws::CTRL_PUSH_CTRL,
            sub_cmd: 0,
            payload: serde_json::json!({
                "data": {
                    "controls": [{
                        "content": {
                            "act_type": "pinned_convers",
                            "act": "update",
                            "data": "{\"pinIds\":[\"u10001\",\"g20002\"],\"action\":1,\"ts\":1731215400000}"
                        }
                    }]
                }
            }),
            ws_cursor_snapshot: None,
        };
        engine.handle_ws_event(&session, pin_ev).await;
        assert_eq!(engine.settings().pinned_threads, vec!["10001", "20002"]);

        let unpin_ev = crate::socket::WsEvent {
            version: 1,
            cmd: crate::protocol::registry::ws::CTRL_PUSH_CTRL,
            sub_cmd: 0,
            payload: serde_json::json!({
                "data": {
                    "controls": [{
                        "content": {
                            "act_type": "pinned_convers",
                            "act": "update",
                            "data": { "pinIds": ["u10001"], "action": 2, "ts": 1_731_215_401_000_i64 }
                        }
                    }]
                }
            }),
            ws_cursor_snapshot: None,
        };
        engine.handle_ws_event(&session, unpin_ev).await;
        assert_eq!(engine.settings().pinned_threads, vec!["20002"]);
    }
}
