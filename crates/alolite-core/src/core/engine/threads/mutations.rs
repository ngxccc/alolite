use std::sync::Arc;

use anyhow::Result;

use super::prefs::{
    compute_hidden_control_diff, compute_hidden_diff, compute_pinned_control_diff,
    compute_pinned_diff, is_group_id, resolve_mute_state, HiddenPinFileAction, HiddenPinPolicy,
    SyncControlEffects, ThreadPresentationPatch,
};
use super::thread_id_aliases;
use crate::clock::unix_now;
use crate::core::engine::store_handle::StoreError;
use crate::core::engine::CoreEngine;
use crate::core::events::CoreEvent;
use crate::core::ipc::CoreErrorDto;
use crate::protocol::messaging::threads::mutations::{reset_hidden_pin, update_hidden_pin};
use crate::protocol::messaging::threads::{
    delete_conversation, get_hidden_conversations, get_pinned_refs, set_hidden_conversation,
    update_pinned_conversation, DeleteConversationAnchor, HiddenChatControlEvent,
    HiddenChatSnapshot, PinnedControlEvent, PinnedThreadRef,
};
use crate::protocol::messaging::unread::{
    get_mute_snapshot, set_mute_conversation, set_unread_mark, MuteSnapshot,
};
use crate::protocol::session::Session;
use crate::protocol::wire::{strip_group_prefix, ActionAck};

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
    fn update_hidden_pin(
        &self,
        pin_hash: &str,
    ) -> impl std::future::Future<Output = Result<ActionAck>> + Send;
    fn reset_hidden_pin(&self) -> impl std::future::Future<Output = Result<ActionAck>> + Send;
    fn get_pinned_refs(
        &self,
    ) -> impl std::future::Future<Output = Result<Vec<PinnedThreadRef>>> + Send;
    fn get_hidden_conversations(
        &self,
    ) -> impl std::future::Future<Output = Result<HiddenChatSnapshot>> + Send;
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

    async fn update_hidden_pin(&self, pin_hash: &str) -> Result<ActionAck> {
        update_hidden_pin(self.0, pin_hash).await
    }

    async fn reset_hidden_pin(&self) -> Result<ActionAck> {
        reset_hidden_pin(self.0).await
    }

    async fn get_pinned_refs(&self) -> Result<Vec<PinnedThreadRef>> {
        get_pinned_refs(self.0).await
    }

    async fn get_hidden_conversations(&self) -> Result<HiddenChatSnapshot> {
        get_hidden_conversations(self.0).await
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
    async fn commit_presentation_patches(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        patches: Vec<ThreadPresentationPatch>,
        log_op: &str,
    ) -> bool {
        match self
            .store
            .apply_thread_presentation_patches_for(expected_uin, expected_epoch, patches)
            .await
        {
            Ok(()) => true,
            Err(StoreError::StaleEpoch) => false,
            Err(StoreError::Storage(err)) => {
                crate::logger::log_error("core::store", &format!("{log_op}: {err}"));
                self.store
                    .matches_account_epoch(expected_uin, expected_epoch)
            }
        }
    }

    async fn apply_hidden_pin_action(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        action: HiddenPinFileAction,
    ) -> bool {
        match action {
            HiddenPinFileAction::NoChange => self
                .store
                .matches_account_epoch(expected_uin, expected_epoch),
            HiddenPinFileAction::Write(pin_hash) => {
                match self
                    .store
                    .write_hidden_pin_for(expected_uin, expected_epoch, pin_hash)
                    .await
                {
                    Ok(()) => true,
                    Err(StoreError::StaleEpoch) => false,
                    Err(StoreError::Storage(err)) => {
                        crate::logger::log_error("core::write_hidden_pin_for", &err.to_string());
                        self.store
                            .matches_account_epoch(expected_uin, expected_epoch)
                    }
                }
            }
            HiddenPinFileAction::Remove => {
                match self
                    .store
                    .remove_hidden_pin_for(expected_uin, expected_epoch)
                    .await
                {
                    Ok(()) => true,
                    Err(StoreError::StaleEpoch) => false,
                    Err(StoreError::Storage(err)) => {
                        crate::logger::log_error("core::remove_hidden_pin_for", &err.to_string());
                        self.store
                            .matches_account_epoch(expected_uin, expected_epoch)
                    }
                }
            }
        }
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
        let (_, expected_uin, _, expected_epoch) = self.store.snapshot_location();
        let ack = transport.update_pinned(thread_id, is_group, pin).await?;
        ensure_ack_ok(ack, "Ghim hội thoại")?;
        if !self
            .store
            .matches_account_epoch(&expected_uin, expected_epoch)
        {
            return Ok(());
        }

        let canonical_id = self.canonical_thread_id(thread_id, is_group);
        let aliases = thread_id_aliases(thread_id, is_group);
        if !self
            .commit_presentation_patches(
                &expected_uin,
                expected_epoch,
                vec![ThreadPresentationPatch::pinned(
                    &canonical_id,
                    is_group,
                    pin,
                )],
                "pin_thread",
            )
            .await
        {
            return Ok(());
        }

        if !self
            .store
            .matches_account_epoch(&expected_uin, expected_epoch)
        {
            return Ok(());
        }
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
        let (_, expected_uin, _, expected_epoch) = self.store.snapshot_location();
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
        if !self
            .store
            .matches_account_epoch(&expected_uin, expected_epoch)
        {
            return Ok(());
        }

        let now = unix_now();
        let (muted, muted_until, settings_until) = resolve_mute_state(mute, duration_sec, now);

        let canonical_id = self.canonical_thread_id(thread_id, is_group);
        let aliases = thread_id_aliases(thread_id, is_group);
        if !self
            .commit_presentation_patches(
                &expected_uin,
                expected_epoch,
                vec![ThreadPresentationPatch::muted(
                    &canonical_id,
                    is_group,
                    muted,
                    muted_until,
                )],
                "mute_thread",
            )
            .await
        {
            return Ok(());
        }

        if !self
            .store
            .matches_account_epoch(&expected_uin, expected_epoch)
        {
            return Ok(());
        }
        let mut updated = self.update_settings_with(|settings| {
            for alias in &aliases {
                settings.muted_threads.remove(alias);
            }
            if let Some(until) = settings_until {
                settings.muted_threads.insert(canonical_id.clone(), until);
            }
        });

        if let Ok(snap) = transport.get_mute_snapshot(now).await {
            if !self
                .store
                .matches_account_epoch(&expected_uin, expected_epoch)
            {
                return Ok(());
            }
            let known = self.known_threads_snapshot();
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
                    let grp = is_group_id(&known, k);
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

        if self
            .store
            .matches_account_epoch(&expected_uin, expected_epoch)
        {
            self.emit(CoreEvent::SettingsUpdated(updated));
        }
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
        let (_, expected_uin, _, expected_epoch) = self.store.snapshot_location();
        let ack = transport.set_hidden(thread_id, is_group, hide).await?;
        ensure_ack_ok(ack, "Ẩn hội thoại")?;
        if !self
            .store
            .matches_account_epoch(&expected_uin, expected_epoch)
        {
            return Ok(());
        }

        let canonical_id = self.canonical_thread_id(thread_id, is_group);
        let aliases = thread_id_aliases(thread_id, is_group);
        if !self
            .commit_presentation_patches(
                &expected_uin,
                expected_epoch,
                vec![ThreadPresentationPatch::hidden(
                    &canonical_id,
                    is_group,
                    hide,
                )],
                "hide_thread",
            )
            .await
        {
            return Ok(());
        }

        if !self
            .store
            .matches_account_epoch(&expected_uin, expected_epoch)
        {
            return Ok(());
        }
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

    pub(in crate::core::engine) async fn set_hidden_chat_pin(
        &self,
        pin: &str,
    ) -> Result<(), CoreErrorDto> {
        let s = self.session_snapshot();
        self.set_hidden_chat_pin_with(&SessionThreadMutationTransport(&s), pin)
            .await
    }

    pub(super) async fn set_hidden_chat_pin_with<T: ThreadMutationTransport>(
        &self,
        transport: &T,
        pin: &str,
    ) -> Result<(), CoreErrorDto> {
        let hash = HiddenPinPolicy::validate_and_hash(pin).map_err(CoreErrorDto::invalid_input)?;
        let (_, expected_uin, _, expected_epoch) = self.store.snapshot_location();
        let ack = transport
            .update_hidden_pin(&hash)
            .await
            .map_err(|e| CoreErrorDto::from_error(format!("Không thể cập nhật mã PIN: {e}")))?;
        ensure_ack_ok(ack, "Cập nhật mã PIN").map_err(CoreErrorDto::from_error)?;
        if !self
            .store
            .matches_account_epoch(&expected_uin, expected_epoch)
        {
            return Ok(());
        }

        match self
            .store
            .write_hidden_pin_for(&expected_uin, expected_epoch, hash)
            .await
        {
            Ok(()) => {}
            Err(StoreError::StaleEpoch) => return Ok(()),
            Err(StoreError::Storage(e)) => {
                return Err(CoreErrorDto::from_error(format!(
                    "Không thể lưu mã PIN: {e}"
                )));
            }
        }
        if !self
            .store
            .matches_account_epoch(&expected_uin, expected_epoch)
        {
            return Ok(());
        }
        let updated = self.update_settings_with(|settings| {
            settings.hidden_chat_pin_configured = true;
            settings.hidden_chat_pin_enabled = true;
        });
        self.emit(CoreEvent::SettingsUpdated(updated));
        Ok(())
    }

    pub(in crate::core::engine) async fn reset_hidden_chat_pin(&self) -> Result<(), CoreErrorDto> {
        let s = self.session_snapshot();
        self.reset_hidden_chat_pin_with(&SessionThreadMutationTransport(&s))
            .await
    }

    pub(super) async fn reset_hidden_chat_pin_with<T: ThreadMutationTransport>(
        &self,
        transport: &T,
    ) -> Result<(), CoreErrorDto> {
        let (_, expected_uin, _, expected_epoch) = self.store.snapshot_location();
        let ack = transport
            .reset_hidden_pin()
            .await
            .map_err(|e| CoreErrorDto::from_error(format!("Không thể đặt lại mã PIN: {e}")))?;
        ensure_ack_ok(ack, "Đặt lại mã PIN").map_err(CoreErrorDto::from_error)?;
        if !self
            .store
            .matches_account_epoch(&expected_uin, expected_epoch)
        {
            return Ok(());
        }

        if !self
            .apply_hidden_pin_action(&expected_uin, expected_epoch, HiddenPinFileAction::Remove)
            .await
        {
            return Ok(());
        }

        let known = self.known_threads_snapshot();
        let patches: Vec<ThreadPresentationPatch> = self
            .settings()
            .hidden_threads
            .into_iter()
            .map(|prev_id| {
                let is_group = is_group_id(&known, &prev_id);
                ThreadPresentationPatch::hidden(prev_id, is_group, false)
            })
            .collect();
        if !self
            .commit_presentation_patches(&expected_uin, expected_epoch, patches, "reset_hidden_pin")
            .await
        {
            return Ok(());
        }

        if !self
            .store
            .matches_account_epoch(&expected_uin, expected_epoch)
        {
            return Ok(());
        }
        let updated = self.update_settings_with(|settings| {
            settings.hidden_chat_pin_configured = false;
            settings.hidden_threads.clear();
        });
        self.emit(CoreEvent::SettingsUpdated(updated));
        Ok(())
    }

    pub(in crate::core::engine) async fn verify_hidden_chat_pin(
        &self,
        pin: &str,
    ) -> Result<(), CoreErrorDto> {
        let (_, expected_uin, _, expected_epoch) = self.store.snapshot_location();
        let stored = match self
            .store
            .read_hidden_pin_for(&expected_uin, expected_epoch)
            .await
        {
            Ok(hash) => hash,
            Err(StoreError::StaleEpoch) => String::new(),
            Err(StoreError::Storage(err)) => {
                crate::logger::log_error("core::read_hidden_pin_for", &err.to_string());
                String::new()
            }
        };
        if !HiddenPinPolicy::verify(&stored, pin) {
            return Err(CoreErrorDto::invalid_input("Mã PIN không đúng"));
        }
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

    pub(super) async fn resolve_delete_conversation_anchor(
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
            Err(StoreError::StaleEpoch) => return Ok(()),
            Err(e) => return Err(e.into()),
        }

        if !self.store.matches_account_epoch(&uin, expected_epoch) {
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

    pub(in crate::core::engine) async fn sync_pinned_conversations(
        &self,
        s: &Session,
        expected_uin: &str,
        expected_epoch: u64,
    ) {
        self.sync_pinned_conversations_with(
            &SessionThreadMutationTransport(s),
            expected_uin,
            expected_epoch,
        )
        .await;
    }

    pub(super) async fn sync_pinned_conversations_with<T: ThreadMutationTransport>(
        &self,
        transport: &T,
        expected_uin: &str,
        expected_epoch: u64,
    ) {
        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return;
        }
        match transport.get_pinned_refs().await {
            Ok(pinned) => {
                self.apply_pinned_snapshot(expected_uin, expected_epoch, pinned)
                    .await;
            }
            Err(e) => {
                crate::logger::log_error("core::sync_pinned_conversations", &e.to_string());
            }
        }
    }

    pub(in crate::core::engine) async fn apply_pinned_snapshot(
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
        let known = self.known_threads_snapshot();
        let prev_pinned = self.settings().pinned_threads;
        let diff = compute_pinned_diff(&prev_pinned, &pinned, &known);

        if !self
            .commit_presentation_patches(
                expected_uin,
                expected_epoch,
                diff.patches,
                "apply_pinned_snapshot",
            )
            .await
        {
            return;
        }

        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return;
        }
        if let Some(updated) = self.settings.update_if_changed(|settings| {
            if settings.pinned_threads == diff.next_pinned {
                return false;
            }
            settings.pinned_threads = diff.next_pinned.clone();
            true
        }) {
            self.emit(CoreEvent::SettingsUpdated(updated));
        }
    }

    pub(in crate::core::engine) async fn apply_pinned_controls(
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
        let known = self.known_threads_snapshot();
        let prev_pinned = self.settings().pinned_threads;
        let diff = compute_pinned_control_diff(&prev_pinned, &mut events, &known);

        if !self
            .commit_presentation_patches(
                expected_uin,
                expected_epoch,
                diff.patches,
                "apply_pinned_controls",
            )
            .await
        {
            return;
        }

        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return;
        }
        if let Some(updated) = self.settings.update_if_changed(|settings| {
            if settings.pinned_threads == diff.next_pinned {
                return false;
            }
            settings.pinned_threads = diff.next_pinned.clone();
            true
        }) {
            self.emit(CoreEvent::SettingsUpdated(updated));
        }
    }

    pub(in crate::core::engine) async fn sync_hidden_conversations(
        &self,
        s: &Session,
        expected_uin: &str,
        expected_epoch: u64,
    ) {
        self.sync_hidden_conversations_with(
            &SessionThreadMutationTransport(s),
            expected_uin,
            expected_epoch,
        )
        .await;
    }

    pub(super) async fn sync_hidden_conversations_with<T: ThreadMutationTransport>(
        &self,
        transport: &T,
        expected_uin: &str,
        expected_epoch: u64,
    ) {
        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return;
        }
        match transport.get_hidden_conversations().await {
            Ok(snapshot) => {
                self.apply_hidden_chat_snapshot(expected_uin, expected_epoch, snapshot)
                    .await;
            }
            Err(e) => {
                crate::logger::log_error("core::sync_hidden_conversations", &e.to_string());
            }
        }
    }

    pub(in crate::core::engine) async fn apply_hidden_chat_snapshot(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        snapshot: HiddenChatSnapshot,
    ) {
        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return;
        }
        let known = self.known_threads_snapshot();
        let prev_hidden = self.settings().hidden_threads;
        let diff = compute_hidden_diff(&prev_hidden, snapshot, &known);

        if !self
            .apply_hidden_pin_action(expected_uin, expected_epoch, diff.pin_action)
            .await
        {
            return;
        }
        if !self
            .commit_presentation_patches(
                expected_uin,
                expected_epoch,
                diff.patches,
                "apply_hidden_chat_snapshot",
            )
            .await
        {
            return;
        }

        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return;
        }
        if let Some(updated) = self.settings.update_if_changed(|settings| {
            let mut changed = false;
            if let Some(has_pin) = diff.pin_configured {
                if settings.hidden_chat_pin_configured != has_pin {
                    settings.hidden_chat_pin_configured = has_pin;
                    changed = true;
                }
            }
            if settings.hidden_threads != diff.next_hidden {
                settings.hidden_threads = diff.next_hidden.clone();
                changed = true;
            }
            changed
        }) {
            self.emit(CoreEvent::SettingsUpdated(updated));
        }
    }

    pub(in crate::core::engine) async fn apply_hidden_chat_controls(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        events: Vec<HiddenChatControlEvent>,
    ) {
        if events.is_empty()
            || !self
                .store
                .matches_account_epoch(expected_uin, expected_epoch)
        {
            return;
        }
        let known = self.known_threads_snapshot();
        let prev_hidden = self.settings().hidden_threads;
        let diff = compute_hidden_control_diff(&prev_hidden, events, &known);

        if !self
            .apply_hidden_pin_action(expected_uin, expected_epoch, diff.pin_action)
            .await
        {
            return;
        }
        if !self
            .commit_presentation_patches(
                expected_uin,
                expected_epoch,
                diff.patches,
                "apply_hidden_chat_controls",
            )
            .await
        {
            return;
        }

        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return;
        }
        if let Some(updated) = self.settings.update_if_changed(|settings| {
            let mut changed = false;
            if let Some(cfg) = diff.pin_configured {
                if settings.hidden_chat_pin_configured != cfg {
                    settings.hidden_chat_pin_configured = cfg;
                    changed = true;
                }
            }
            if settings.hidden_threads != diff.next_hidden {
                settings.hidden_threads = diff.next_hidden.clone();
                changed = true;
            }
            changed
        }) {
            self.emit(CoreEvent::SettingsUpdated(updated));
        }
    }

    pub(in crate::core::engine) async fn apply_sync_control_effects(
        self: &Arc<Self>,
        s: &Session,
        expected_uin: &str,
        expected_epoch: u64,
        effects: SyncControlEffects,
    ) -> bool {
        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return false;
        }
        if effects.sync_hidden_snapshot {
            self.sync_hidden_conversations(s, expected_uin, expected_epoch)
                .await;
            if !self
                .store
                .matches_account_epoch(expected_uin, expected_epoch)
            {
                return false;
            }
        }
        if !effects.hidden_chat_events.is_empty() {
            self.apply_hidden_chat_controls(
                expected_uin,
                expected_epoch,
                effects.hidden_chat_events,
            )
            .await;
            if !self
                .store
                .matches_account_epoch(expected_uin, expected_epoch)
            {
                return false;
            }
        }
        if let Some(aliases) = effects.aliases {
            self.replace_contact_aliases(aliases.clone());
            self.emit(CoreEvent::ContactAliasesSynced(aliases));
        }
        if let Some(pinned) = effects.pinned {
            self.apply_pinned_snapshot(expected_uin, expected_epoch, pinned)
                .await;
        } else if effects.sync_pinned_snapshot {
            self.sync_pinned_conversations(s, expected_uin, expected_epoch)
                .await;
        } else if !effects.pinned_events.is_empty() {
            self.apply_pinned_controls(expected_uin, expected_epoch, effects.pinned_events)
                .await;
        }
        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return false;
        }
        if let Some(mutes) = effects.mutes {
            let normalized = self.sync_mute_snapshot_into_settings(mutes);
            self.emit(CoreEvent::MuteSnapshotSynced(normalized));
        }
        if !effects.mute_events.is_empty() {
            self.emit(CoreEvent::MuteEventsReceived(effects.mute_events));
        }
        for sync_ev in effects.sync_controls {
            if !self
                .store
                .matches_account_epoch(expected_uin, expected_epoch)
            {
                return false;
            }
            self.handle_sync_control_event(s, sync_ev).await;
        }
        if effects.sync_aliases_from_server {
            if !self
                .store
                .matches_account_epoch(expected_uin, expected_epoch)
            {
                return false;
            }
            self.sync_contact_aliases_from_server(s, expected_uin, expected_epoch, 4)
                .await;
        }
        self.store
            .matches_account_epoch(expected_uin, expected_epoch)
    }
}

impl CoreEngine {
    fn reconcile_labels_into_settings(
        &self,
        snapshot: &crate::protocol::messaging::threads::labels::ConversationLabelsSnapshot,
    ) {
        let mapped =
            crate::protocol::messaging::threads::labels::build_thread_labels_map(&snapshot.labels);
        let mut updated_settings = None;
        self.settings.mutate(|settings| {
            if settings.thread_labels != mapped {
                settings.thread_labels = mapped;
                updated_settings = Some(settings.clone());
            }
        });
        if let Some(next_settings) = updated_settings {
            self.emit(CoreEvent::SettingsUpdated(next_settings));
        }
    }

    pub(in crate::core::engine) async fn sync_conversation_labels_for_session(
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
        let _guard = self.label_sync_lock.lock().await;
        match crate::protocol::messaging::threads::labels::fetch_conversation_labels(s).await {
            Ok(snapshot) => {
                if !self
                    .store
                    .matches_account_epoch(expected_uin, expected_epoch)
                {
                    return;
                }
                self.replace_conversation_labels(snapshot.clone());
                self.reconcile_labels_into_settings(&snapshot);
                self.emit(CoreEvent::ConversationLabelsSynced(snapshot));
            }
            Err(e) => {
                crate::logger::log_error("core::sync_conversation_labels", &e.to_string());
            }
        }
    }

    pub async fn sync_conversation_labels(&self) -> anyhow::Result<()> {
        let _guard = self.label_sync_lock.lock().await;
        let s = self.session_snapshot();
        let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
        let epoch = self.store.current_epoch();
        let snapshot =
            crate::protocol::messaging::threads::labels::fetch_conversation_labels(&s).await?;
        if !self.store.matches_account_epoch(&uin, epoch) {
            return Ok(());
        }
        self.replace_conversation_labels(snapshot.clone());
        self.reconcile_labels_into_settings(&snapshot);
        self.emit(CoreEvent::ConversationLabelsSynced(snapshot));
        Ok(())
    }

    pub async fn set_thread_label(
        &self,
        thread_id: String,
        label_id: Option<u32>,
    ) -> anyhow::Result<()> {
        let _guard = self.label_sync_lock.lock().await;
        let s = self.session_snapshot();
        let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
        let epoch = self.store.current_epoch();
        let current = Some(self.conversation_labels_snapshot());
        let updated =
            crate::protocol::messaging::threads::labels::update_conversation_labels_with_retry(
                &s,
                current,
                |labels| {
                    crate::protocol::messaging::threads::labels::apply_thread_label_assignment(
                        labels, &thread_id, label_id,
                    );
                },
            )
            .await?;
        if !self.store.matches_account_epoch(&uin, epoch) {
            return Ok(());
        }
        self.replace_conversation_labels(updated.clone());
        self.reconcile_labels_into_settings(&updated);
        self.emit(CoreEvent::ConversationLabelsSynced(updated));
        Ok(())
    }

    pub async fn save_label_definition(
        &self,
        id: Option<u32>,
        text: String,
        emoji: String,
        color: String,
    ) -> anyhow::Result<()> {
        let trimmed = text.trim().to_string();
        if trimmed.is_empty() {
            anyhow::bail!("Tên thẻ không được để trống");
        }
        let _guard = self.label_sync_lock.lock().await;
        let s = self.session_snapshot();
        let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
        let epoch = self.store.current_epoch();
        let current = Some(self.conversation_labels_snapshot());
        let updated =
            crate::protocol::messaging::threads::labels::update_conversation_labels_with_retry(
                &s,
                current,
                |labels| {
                    crate::protocol::messaging::threads::labels::upsert_label_definition(
                        labels,
                        id,
                        trimmed.clone(),
                        emoji.clone(),
                        color.clone(),
                    );
                },
            )
            .await?;
        if !self.store.matches_account_epoch(&uin, epoch) {
            return Ok(());
        }
        self.replace_conversation_labels(updated.clone());
        self.reconcile_labels_into_settings(&updated);
        self.emit(CoreEvent::ConversationLabelsSynced(updated));
        Ok(())
    }

    pub async fn delete_label_definition(&self, id: u32) -> anyhow::Result<()> {
        let _guard = self.label_sync_lock.lock().await;
        let s = self.session_snapshot();
        let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
        let epoch = self.store.current_epoch();
        let current = Some(self.conversation_labels_snapshot());
        let updated =
            crate::protocol::messaging::threads::labels::update_conversation_labels_with_retry(
                &s,
                current,
                |labels| {
                    crate::protocol::messaging::threads::labels::delete_label_definition(
                        labels, id,
                    );
                },
            )
            .await?;
        if !self.store.matches_account_epoch(&uin, epoch) {
            return Ok(());
        }
        self.replace_conversation_labels(updated.clone());
        self.reconcile_labels_into_settings(&updated);
        self.emit(CoreEvent::ConversationLabelsSynced(updated));
        Ok(())
    }
}
