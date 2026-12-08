use std::sync::Arc;

use anyhow::Result;

use super::outbox::is_transient_offline_error;
use super::prefs::{
    compute_archived_diff, compute_hidden_control_diff, compute_hidden_diff,
    compute_pinned_control_diff, compute_pinned_diff, is_group_id, resolve_mute_state,
    HiddenPinFileAction, HiddenPinPolicy, SyncControlEffects, ThreadPresentationPatch,
};
use super::thread_id_aliases;
use crate::clock::{normalize_ts_ms, now_ms, unix_now};
use crate::core::engine::store_handle::StoreError;
use crate::core::engine::CoreEngine;
use crate::core::events::CoreEvent;
use crate::core::ipc::{CoreErrorCode, CoreErrorDto, CoreErrorReason};
use crate::protocol::messaging::threads::mutations::{reset_hidden_pin, update_hidden_pin};
use crate::protocol::messaging::threads::{
    delete_conversation, get_archived_conversations, get_hidden_conversations, get_pinned_refs,
    set_hidden_conversation, update_archived_conversation, update_pinned_conversation,
    ArchivedChatControlEvent, ArchivedChatSnapshot, ArchivedChatUpdateAck,
    DeleteConversationAnchor, HiddenChatControlEvent, HiddenChatSnapshot, PinnedControlEvent,
    PinnedThreadRef,
};
use crate::protocol::messaging::unread::{
    fetch_manual_unread_marks, get_mute_snapshot, set_mute_conversation, set_unread_mark,
    ManualUnreadMark, MuteSnapshot,
};
use crate::protocol::session::Session;
use crate::protocol::wire::{strip_group_prefix, ActionAck};
use crate::storage::{
    canonical_outbox_entity_id, OutboxMutationPayload, OutboxOp, PendingMutation,
};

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
    fn set_unread_mark(
        &self,
        thread_id: &str,
        is_group: bool,
        unread: bool,
    ) -> impl std::future::Future<Output = Result<ActionAck>> + Send;
    fn fetch_manual_unread_marks(
        &self,
    ) -> impl std::future::Future<Output = Result<Vec<ManualUnreadMark>>> + Send;
    fn get_archived_conversations(
        &self,
        version: i64,
    ) -> impl std::future::Future<Output = Result<ArchivedChatSnapshot>> + Send;
    fn update_archived_conversation(
        &self,
        thread_id: &str,
        is_group: bool,
        archive: bool,
        version: i64,
    ) -> impl std::future::Future<Output = Result<ArchivedChatUpdateAck>> + Send;
}

pub(super) struct SessionThreadMutationTransport<'a>(pub(super) &'a Session);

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

    async fn set_unread_mark(
        &self,
        thread_id: &str,
        is_group: bool,
        unread: bool,
    ) -> Result<ActionAck> {
        set_unread_mark(self.0, thread_id, is_group, unread).await
    }

    async fn fetch_manual_unread_marks(&self) -> Result<Vec<ManualUnreadMark>> {
        fetch_manual_unread_marks(self.0).await
    }

    async fn get_archived_conversations(&self, version: i64) -> Result<ArchivedChatSnapshot> {
        get_archived_conversations(self.0, version).await
    }

    async fn update_archived_conversation(
        &self,
        thread_id: &str,
        is_group: bool,
        archive: bool,
        version: i64,
    ) -> Result<ArchivedChatUpdateAck> {
        update_archived_conversation(self.0, thread_id, is_group, archive, version).await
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
        let canonical_id = self.canonical_thread_id(thread_id, is_group);
        let entity_id = canonical_outbox_entity_id(&canonical_id, is_group);
        let client_ts_ms = now_ms() as i64;
        match transport.update_pinned(thread_id, is_group, pin).await {
            Ok(ack) => {
                ensure_ack_ok(ack, "Ghim hội thoại")?;
                if !self
                    .store
                    .matches_account_epoch(&expected_uin, expected_epoch)
                {
                    return Ok(());
                }
                if let Err(StoreError::Storage(err)) = self
                    .store
                    .delete_outbox_mutation_if_older_for(
                        &expected_uin,
                        expected_epoch,
                        entity_id,
                        OutboxOp::Pin,
                        client_ts_ms,
                    )
                    .await
                {
                    crate::logger::log_error("core::outbox", &format!("clear pin outbox: {err}"));
                }
            }
            Err(err) if is_transient_offline_error(&err) => {
                if !self
                    .store
                    .matches_account_epoch(&expected_uin, expected_epoch)
                {
                    return Ok(());
                }
                let pending = PendingMutation::new(
                    canonical_id.clone(),
                    is_group,
                    OutboxMutationPayload::Pin { pin },
                    client_ts_ms,
                );
                match self
                    .store
                    .enqueue_outbox_mutation_for(&expected_uin, expected_epoch, pending)
                    .await
                {
                    Ok(()) => {
                        self.outbox_dirty
                            .store(true, std::sync::atomic::Ordering::Release);
                        if !self
                            .is_offline
                            .swap(true, std::sync::atomic::Ordering::AcqRel)
                        {
                            self.emit(CoreEvent::SessionUnreachable(
                                "Đang ở chế độ ngoại tuyến — đã lưu thay đổi cục bộ, sẽ tự đồng bộ khi có mạng"
                                    .into(),
                            ));
                        }
                    }
                    Err(StoreError::StaleEpoch) => return Ok(()),
                    Err(StoreError::Storage(store_err)) => return Err(store_err),
                }
            }
            Err(err) => return Err(err),
        }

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
        let s = self.session_snapshot();
        self.mark_thread_unread_with(
            &SessionThreadMutationTransport(&s),
            thread_id,
            is_group,
            unread,
        )
        .await;
    }

    pub(super) async fn mark_thread_unread_with<T: ThreadMutationTransport>(
        &self,
        transport: &T,
        thread_id: &str,
        is_group: bool,
        unread: bool,
    ) {
        let (_, expected_uin, _, expected_epoch) = self.store.snapshot_location();
        let client_ts_ms = now_ms() as i64;
        match self
            .store
            .mark_thread_unread_for(&expected_uin, expected_epoch, thread_id, unread)
            .await
        {
            Ok(()) => {}
            Err(StoreError::StaleEpoch) => return,
            Err(StoreError::Storage(err)) => {
                crate::logger::log_error("core::store", &format!("mark_thread_unread_for: {err}"));
            }
        }
        if !self
            .store
            .matches_account_epoch(&expected_uin, expected_epoch)
        {
            return;
        }
        self.emit(CoreEvent::ThreadReadStateChanged {
            thread_id: thread_id.to_string(),
            last_seen_id: None,
            marked_unread: unread,
        });
        let entity_id = canonical_outbox_entity_id(thread_id, is_group);
        match transport.set_unread_mark(thread_id, is_group, unread).await {
            Ok(ack) if ack.is_ok() => {
                if let Err(StoreError::Storage(err)) = self
                    .store
                    .delete_outbox_mutation_if_older_for(
                        &expected_uin,
                        expected_epoch,
                        entity_id,
                        OutboxOp::MarkUnread,
                        client_ts_ms,
                    )
                    .await
                {
                    crate::logger::log_error(
                        "core::outbox",
                        &format!("clear mark_unread outbox: {err}"),
                    );
                }
            }
            Ok(ack) => {
                let code = ack.err_code().unwrap_or(-1);
                crate::logger::log_error("threads", &format!("set_unread_mark rejected ({code})"));
            }
            Err(err) if is_transient_offline_error(&err) => {
                let pending = PendingMutation::new(
                    thread_id,
                    is_group,
                    OutboxMutationPayload::MarkUnread { unread },
                    client_ts_ms,
                );
                match self
                    .store
                    .enqueue_outbox_mutation_for(&expected_uin, expected_epoch, pending)
                    .await
                {
                    Ok(()) => {
                        self.outbox_dirty
                            .store(true, std::sync::atomic::Ordering::Release);
                        if !self
                            .is_offline
                            .swap(true, std::sync::atomic::Ordering::AcqRel)
                        {
                            self.emit(CoreEvent::SessionUnreachable(
                                "Đang ở chế độ ngoại tuyến — đã lưu thay đổi cục bộ, sẽ tự đồng bộ khi có mạng"
                                    .into(),
                            ));
                        }
                    }
                    Err(StoreError::StaleEpoch) => {}
                    Err(StoreError::Storage(store_err)) => {
                        crate::logger::log_error(
                            "core::outbox",
                            &format!("enqueue mark_unread failed: {store_err}"),
                        );
                    }
                }
            }
            Err(err) => {
                crate::logger::log_error("threads", &format!("set_unread_mark: {err}"));
            }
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
        let canonical_id = self.canonical_thread_id(thread_id, is_group);
        let entity_id = canonical_outbox_entity_id(&canonical_id, is_group);
        let client_ts_ms = now_ms() as i64;
        let queued_offline = match transport
            .set_muted(thread_id, is_group, duration_sec, mute)
            .await
        {
            Ok(ack) => {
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
                if let Err(StoreError::Storage(err)) = self
                    .store
                    .delete_outbox_mutation_if_older_for(
                        &expected_uin,
                        expected_epoch,
                        entity_id,
                        OutboxOp::SetMute,
                        client_ts_ms,
                    )
                    .await
                {
                    crate::logger::log_error("core::outbox", &format!("clear mute outbox: {err}"));
                }
                false
            }
            Err(err) if is_transient_offline_error(&err) => {
                if !self
                    .store
                    .matches_account_epoch(&expected_uin, expected_epoch)
                {
                    return Ok(());
                }
                let pending = PendingMutation::new(
                    canonical_id.clone(),
                    is_group,
                    OutboxMutationPayload::SetMute { mute, duration_sec },
                    client_ts_ms,
                );
                match self
                    .store
                    .enqueue_outbox_mutation_for(&expected_uin, expected_epoch, pending)
                    .await
                {
                    Ok(()) => {
                        self.outbox_dirty
                            .store(true, std::sync::atomic::Ordering::Release);
                        if !self
                            .is_offline
                            .swap(true, std::sync::atomic::Ordering::AcqRel)
                        {
                            self.emit(CoreEvent::SessionUnreachable(
                                "Đang ở chế độ ngoại tuyến — đã lưu thay đổi cục bộ, sẽ tự đồng bộ khi có mạng"
                                    .into(),
                            ));
                        }
                    }
                    Err(StoreError::StaleEpoch) => return Ok(()),
                    Err(StoreError::Storage(store_err)) => return Err(store_err),
                }
                true
            }
            Err(err) => return Err(err),
        };

        let now = unix_now();
        let (muted, muted_until, settings_until) = resolve_mute_state(mute, duration_sec, now);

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

        if !queued_offline {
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
        let was_archived = {
            let settings = self.settings();
            aliases
                .iter()
                .any(|id| settings.archived_threads.contains(id))
        };
        let mut patches = vec![ThreadPresentationPatch::hidden(
            &canonical_id,
            is_group,
            hide,
        )];
        if was_archived {
            patches.push(ThreadPresentationPatch::archived(
                &canonical_id,
                is_group,
                !hide,
            ));
        }
        if !self
            .commit_presentation_patches(&expected_uin, expected_epoch, patches, "hide_thread")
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
        let hash = HiddenPinPolicy::validate_and_hash(pin)
            .map_err(|e| CoreErrorDto::from_anyhow(e.into()))?;
        let (_, expected_uin, _, expected_epoch) = self.store.snapshot_location();
        let ack = transport.update_hidden_pin(&hash).await.map_err(|e| {
            CoreErrorDto::with_reason(
                CoreErrorCode::Network,
                CoreErrorReason::HiddenPinUpdateFailed,
                format!("failed to update hidden chat PIN: {e}"),
            )
        })?;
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
                return Err(CoreErrorDto::with_reason(
                    CoreErrorCode::Storage,
                    CoreErrorReason::HiddenPinSaveFailed,
                    format!("failed to save hidden chat PIN: {e}"),
                ));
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
        let ack = transport.reset_hidden_pin().await.map_err(|e| {
            CoreErrorDto::with_reason(
                CoreErrorCode::Network,
                CoreErrorReason::HiddenPinResetFailed,
                format!("failed to reset hidden chat PIN: {e}"),
            )
        })?;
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
        let settings_snap = self.settings();
        let mut patches: Vec<ThreadPresentationPatch> = Vec::new();
        for prev_id in &settings_snap.hidden_threads {
            let is_group = is_group_id(&known, prev_id);
            patches.push(ThreadPresentationPatch::hidden(prev_id, is_group, false));
            let aliases = thread_id_aliases(prev_id, is_group);
            if aliases
                .iter()
                .any(|id| settings_snap.archived_threads.contains(id))
            {
                patches.push(ThreadPresentationPatch::archived(prev_id, is_group, true));
            }
        }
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
            return Err(CoreErrorDto::with_reason(
                CoreErrorCode::InvalidInput,
                CoreErrorReason::IncorrectHiddenChatPin,
                "incorrect hidden chat PIN",
            ));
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

        let is_numeric_uid = |s: &str| {
            let t = s.trim();
            !t.is_empty() && t != "0" && t.chars().all(|c| c.is_ascii_digit())
        };

        for alias in aliases {
            let Ok(msgs) = self.store.messages_for(&alias, 20).await else {
                continue;
            };
            for msg in msgs.iter().rev() {
                if msg.msg_id.is_empty()
                    || msg.msg_id == "0"
                    || msg.msg_id.starts_with("local_")
                    || msg.msg_id.starts_with("out_")
                {
                    continue;
                }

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
                let raw_sender_uid = serde_json::from_str::<serde_json::Value>(&msg.raw_json)
                    .ok()
                    .and_then(|v| {
                        ["uidFrom", "fromUid", "fromId", "senderId"]
                            .iter()
                            .find_map(|key| {
                                v.get(*key).and_then(|field| match field {
                                    serde_json::Value::String(s) if !s.trim().is_empty() => {
                                        Some(s.trim().to_string())
                                    }
                                    serde_json::Value::Number(n) => Some(n.to_string()),
                                    _ => None,
                                })
                            })
                    });

                let owner_id = if msg.is_outgoing || sender_id == "0" {
                    own_uin.trim().to_string()
                } else if is_numeric_uid(sender_id) {
                    sender_id.to_string()
                } else if let Some(uid) = raw_sender_uid {
                    if uid == "0" {
                        own_uin.trim().to_string()
                    } else if is_numeric_uid(&uid) {
                        uid
                    } else {
                        String::new()
                    }
                } else if !is_group && is_numeric_uid(clean_peer) {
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
                }
                .normalized_with_self(own_uin);
                if anchor.is_valid() {
                    if best.as_ref().is_none_or(|(best_ts, _)| msg.ts >= *best_ts) {
                        best = Some((msg.ts, anchor));
                    }
                    break;
                }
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
            let is_gone_group =
                is_group && !ack.is_ok() && matches!(ack.err_code(), Some(161 | 166 | 102 | 170));
            if is_gone_group {
                crate::logger::log_tag(
                    "threads",
                    crate::logger::LogLevel::Info,
                    &format!(
                        "delete_thread: group {thread_id} is gone/inaccessible on server (code={:?}); deleting local data",
                        ack.err_code()
                    ),
                );
            } else {
                ensure_ack_ok(ack, "Xóa hội thoại")?;
            }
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
                settings_changed |= settings.archived_threads.remove(alias);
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

    pub async fn archive_thread(
        &self,
        thread_id: &str,
        is_group: bool,
        archived: bool,
    ) -> Result<()> {
        let s = self.session_snapshot();
        self.archive_thread_with(
            &SessionThreadMutationTransport(&s),
            thread_id,
            is_group,
            archived,
        )
        .await
    }

    pub(super) async fn archive_thread_with<T: ThreadMutationTransport>(
        &self,
        transport: &T,
        thread_id: &str,
        is_group: bool,
        archived: bool,
    ) -> Result<()> {
        let (_, expected_uin, _, expected_epoch) = self.store.snapshot_location();
        let canonical_id = self.canonical_thread_id(thread_id, is_group);
        let entity_id = canonical_outbox_entity_id(&canonical_id, is_group);
        let client_ts_ms = now_ms() as i64;
        let local_version = match self
            .store
            .load_archived_list_version_for(&expected_uin, expected_epoch)
            .await
        {
            Ok(v) => v,
            Err(StoreError::StaleEpoch) => return Ok(()),
            Err(StoreError::Storage(_)) => 0,
        };

        let mut need_resync = false;
        match transport
            .update_archived_conversation(thread_id, is_group, archived, local_version)
            .await
        {
            Ok(update_ack) => {
                ensure_ack_ok(update_ack.ack.clone(), "Chuyển mục hội thoại")?;
                if !self
                    .store
                    .matches_account_epoch(&expected_uin, expected_epoch)
                {
                    return Ok(());
                }
                need_resync = update_ack.need_resync;
                crate::logger::log_tag(
                    "core::archived",
                    crate::logger::LogLevel::Info,
                    &format!(
                        "command_id=12077 local_version={local_version} server_version={} need_resync={need_resync}",
                        update_ack.version
                    ),
                );
                if !need_resync && update_ack.version > local_version {
                    match self
                        .store
                        .save_archived_list_version_for(
                            &expected_uin,
                            expected_epoch,
                            update_ack.version,
                        )
                        .await
                    {
                        Ok(()) => {}
                        Err(StoreError::StaleEpoch) => return Ok(()),
                        Err(StoreError::Storage(err)) => {
                            crate::logger::log_error(
                                "core::archived",
                                &format!("save archived version: {err}"),
                            );
                        }
                    }
                }
                match self
                    .store
                    .delete_outbox_mutation_if_older_for(
                        &expected_uin,
                        expected_epoch,
                        entity_id,
                        OutboxOp::SetArchived,
                        client_ts_ms,
                    )
                    .await
                {
                    Ok(_) => {}
                    Err(StoreError::StaleEpoch) => return Ok(()),
                    Err(StoreError::Storage(err)) => {
                        crate::logger::log_error(
                            "core::outbox",
                            &format!("clear archived outbox: {err}"),
                        );
                    }
                }
            }
            Err(err) if is_transient_offline_error(&err) => {
                if !self
                    .store
                    .matches_account_epoch(&expected_uin, expected_epoch)
                {
                    return Ok(());
                }
                let pending = PendingMutation::new(
                    canonical_id.clone(),
                    is_group,
                    OutboxMutationPayload::SetArchived { archived },
                    client_ts_ms,
                );
                match self
                    .store
                    .enqueue_outbox_mutation_for(&expected_uin, expected_epoch, pending)
                    .await
                {
                    Ok(()) => {
                        self.outbox_dirty
                            .store(true, std::sync::atomic::Ordering::Release);
                        if !self
                            .is_offline
                            .swap(true, std::sync::atomic::Ordering::AcqRel)
                        {
                            self.emit(CoreEvent::SessionUnreachable(
                                "Đang ở chế độ ngoại tuyến — đã lưu thay đổi cục bộ, sẽ tự đồng bộ khi có mạng"
                                    .into(),
                            ));
                        }
                    }
                    Err(StoreError::StaleEpoch) => return Ok(()),
                    Err(StoreError::Storage(store_err)) => return Err(store_err),
                }
            }
            Err(err) => return Err(err),
        }

        let aliases = thread_id_aliases(thread_id, is_group);
        let is_hidden = {
            let settings = self.settings();
            aliases
                .iter()
                .any(|id| settings.hidden_threads.contains(id))
        };
        if !self
            .commit_presentation_patches(
                &expected_uin,
                expected_epoch,
                vec![ThreadPresentationPatch::archived(
                    &canonical_id,
                    is_group,
                    archived && !is_hidden,
                )],
                "archive_thread",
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
                settings.archived_threads.remove(alias);
            }
            if archived {
                settings.archived_threads.insert(canonical_id);
            }
        });
        self.emit(CoreEvent::SettingsUpdated(updated));

        if need_resync {
            self.sync_archived_conversations_with(transport, &expected_uin, expected_epoch, true)
                .await;
        }
        Ok(())
    }

    pub(in crate::core::engine) async fn sync_archived_conversations(
        &self,
        s: &Session,
        expected_uin: &str,
        expected_epoch: u64,
    ) {
        self.sync_archived_conversations_with(
            &SessionThreadMutationTransport(s),
            expected_uin,
            expected_epoch,
            true,
        )
        .await;
    }

    pub(super) async fn sync_archived_conversations_with<T: ThreadMutationTransport>(
        &self,
        transport: &T,
        expected_uin: &str,
        expected_epoch: u64,
        force_full: bool,
    ) {
        let Some(_sync_guard) =
            crate::core::engine::lifecycle::AtomicFlagGuard::try_acquire(&self.archived_syncing)
        else {
            return;
        };
        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return;
        }
        let local_version = if force_full {
            0
        } else {
            match self
                .store
                .load_archived_list_version_for(expected_uin, expected_epoch)
                .await
            {
                Ok(v) => v,
                Err(StoreError::StaleEpoch) => return,
                Err(StoreError::Storage(_)) => 0,
            }
        };
        match transport.get_archived_conversations(local_version).await {
            Ok(snapshot) => {
                let log_level = if snapshot.version == local_version && snapshot.items.is_empty() {
                    crate::logger::LogLevel::Debug
                } else {
                    crate::logger::LogLevel::Info
                };
                crate::logger::log_tag(
                    "core::archived",
                    log_level,
                    &format!(
                        "command_id=12076 local_version={local_version} server_version={} items={}",
                        snapshot.version,
                        snapshot.items.len()
                    ),
                );
                self.apply_archived_snapshot(expected_uin, expected_epoch, snapshot)
                    .await;
            }
            Err(e) => {
                crate::logger::log_error("core::sync_archived_conversations", &e.to_string());
            }
        }
    }

    pub(in crate::core::engine) async fn apply_archived_snapshot(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        snapshot: ArchivedChatSnapshot,
    ) {
        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return;
        }
        if snapshot.version > 0 {
            match self
                .store
                .save_archived_list_version_for(expected_uin, expected_epoch, snapshot.version)
                .await
            {
                Ok(()) => {}
                Err(StoreError::StaleEpoch) => return,
                Err(StoreError::Storage(err)) => {
                    crate::logger::log_error(
                        "core::archived",
                        &format!("save archived snapshot version: {err}"),
                    );
                }
            }
        }
        let known = self.known_threads_snapshot();
        let (prev_archived, hidden_threads) = {
            let s = self.settings();
            (s.archived_threads, s.hidden_threads)
        };
        let diff = compute_archived_diff(&prev_archived, &snapshot.items, &hidden_threads, &known);

        if !self
            .commit_presentation_patches(
                expected_uin,
                expected_epoch,
                diff.patches,
                "apply_archived_snapshot",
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
            if settings.archived_threads == diff.next_archived {
                return false;
            }
            settings.archived_threads = diff.next_archived.clone();
            true
        }) {
            self.emit(CoreEvent::SettingsUpdated(updated));
        }
    }

    pub(in crate::core::engine) async fn handle_archived_chat_controls(
        &self,
        s: &Session,
        expected_uin: &str,
        expected_epoch: u64,
        events: Vec<ArchivedChatControlEvent>,
    ) {
        self.handle_archived_chat_controls_with(
            &SessionThreadMutationTransport(s),
            expected_uin,
            expected_epoch,
            events,
        )
        .await;
    }

    pub(super) async fn handle_archived_chat_controls_with<T: ThreadMutationTransport>(
        &self,
        transport: &T,
        expected_uin: &str,
        expected_epoch: u64,
        events: Vec<ArchivedChatControlEvent>,
    ) {
        if events.is_empty()
            || !self
                .store
                .matches_account_epoch(expected_uin, expected_epoch)
        {
            return;
        }
        let local_version = match self
            .store
            .load_archived_list_version_for(expected_uin, expected_epoch)
            .await
        {
            Ok(v) => v,
            Err(StoreError::StaleEpoch) => return,
            Err(StoreError::Storage(_)) => 0,
        };
        let max_version = events.iter().map(|ev| ev.version).max().unwrap_or(0);
        if max_version > local_version {
            crate::logger::log_tag(
                "core::archived",
                crate::logger::LogLevel::Info,
                &format!(
                    "ws_push=archived_chat local_version={local_version} server_version={max_version} resync=true"
                ),
            );
            self.sync_archived_conversations_with(transport, expected_uin, expected_epoch, true)
                .await;
        }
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
            let mut stale_pin_keys: Vec<(String, OutboxOp, i64)> = Vec::new();
            for ev in &effects.pinned_events {
                let ts_ms = normalize_ts_ms(ev.ts);
                if ts_ms > 0 {
                    for item in &ev.items {
                        stale_pin_keys.push((
                            canonical_outbox_entity_id(&item.thread_id, item.is_group),
                            OutboxOp::Pin,
                            ts_ms,
                        ));
                    }
                }
            }
            if !stale_pin_keys.is_empty() {
                if let Err(StoreError::Storage(err)) = self
                    .store
                    .prune_stale_outbox_mutations_for(expected_uin, expected_epoch, stale_pin_keys)
                    .await
                {
                    crate::logger::log_error(
                        "core::outbox",
                        &format!("prune stale pin outbox: {err}"),
                    );
                }
            }
            self.apply_pinned_controls(expected_uin, expected_epoch, effects.pinned_events)
                .await;
        }
        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return false;
        }
        if effects.sync_archived_snapshot {
            self.sync_archived_conversations(s, expected_uin, expected_epoch)
                .await;
        } else if !effects.archived_chat_events.is_empty() {
            self.handle_archived_chat_controls(
                s,
                expected_uin,
                expected_epoch,
                effects.archived_chat_events,
            )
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
        let mut stale_outbox_keys: Vec<(String, OutboxOp, i64)> = Vec::new();
        for (entity_id, ts_ms) in &effects.mute_control_timestamps_ms {
            if *ts_ms > 0 {
                stale_outbox_keys.push((entity_id.clone(), OutboxOp::SetMute, *ts_ms));
            }
        }
        if !stale_outbox_keys.is_empty() {
            if let Err(StoreError::Storage(err)) = self
                .store
                .prune_stale_outbox_mutations_for(expected_uin, expected_epoch, stale_outbox_keys)
                .await
            {
                crate::logger::log_error(
                    "core::outbox",
                    &format!("prune stale mute outbox: {err}"),
                );
            }
        }
        if !effects.mute_events.is_empty() {
            let normalized_events: Vec<_> = effects
                .mute_events
                .into_iter()
                .map(|mut ev| {
                    ev.thread_id = self.canonical_thread_id(&ev.thread_id, ev.is_group);
                    ev
                })
                .collect();
            let patches: Vec<_> = normalized_events
                .iter()
                .map(|ev| {
                    super::prefs::ThreadPresentationPatch::muted(
                        &ev.thread_id,
                        ev.is_group,
                        ev.muted,
                        ev.muted_until,
                    )
                })
                .collect();
            if let Some(updated) = self.settings.update_if_changed(|settings| {
                let mut changed = false;
                for ev in &normalized_events {
                    if ev.muted {
                        if let Some(until) = ev.settings_until {
                            if settings.muted_threads.get(&ev.thread_id) != Some(&until) {
                                settings.muted_threads.insert(ev.thread_id.clone(), until);
                                changed = true;
                            }
                        }
                    } else if settings.muted_threads.remove(&ev.thread_id).is_some() {
                        changed = true;
                    }
                }
                changed
            }) {
                self.emit(CoreEvent::SettingsUpdated(updated));
            }
            if let Err(err) = self
                .store
                .apply_thread_presentation_patches_for(expected_uin, expected_epoch, patches)
                .await
            {
                crate::logger::log_error("core::apply_mute_events", &err.to_string());
            }
            self.emit(CoreEvent::MuteEventsReceived(normalized_events));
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
        if effects.sync_labels_from_server {
            if !self
                .store
                .matches_account_epoch(expected_uin, expected_epoch)
            {
                return false;
            }
            self.sync_conversation_labels_for_session(s, expected_uin, expected_epoch)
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
        let mut changed = false;
        let next_settings = self.settings.update_with(|settings| {
            if settings.thread_labels != mapped {
                settings.thread_labels = mapped;
                changed = true;
            }
        });
        if changed {
            self.emit(CoreEvent::SettingsUpdated(next_settings));
        }
    }

    fn apply_synced_conversation_labels(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        snapshot: crate::protocol::messaging::threads::labels::ConversationLabelsSnapshot,
    ) {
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
                self.apply_synced_conversation_labels(expected_uin, expected_epoch, snapshot);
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
        self.apply_synced_conversation_labels(&uin, epoch, snapshot);
        Ok(())
    }

    pub async fn set_thread_label(
        &self,
        thread_id: String,
        is_group: bool,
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
                        labels, &thread_id, is_group, label_id,
                    );
                },
            )
            .await?;
        self.apply_synced_conversation_labels(&uin, epoch, updated);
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
            return Err(crate::common::error::TypedCoreError::with_reason(
                crate::common::error::CoreErrorCode::InvalidInput,
                crate::common::error::CoreErrorReason::LabelNameEmpty,
                "label name must not be empty",
            )
            .into());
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
        self.apply_synced_conversation_labels(&uin, epoch, updated);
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
        self.apply_synced_conversation_labels(&uin, epoch, updated);
        Ok(())
    }
}
