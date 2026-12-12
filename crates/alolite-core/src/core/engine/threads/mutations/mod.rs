mod actions;
mod archive;
mod labels;
mod sync;

use anyhow::Result;

use super::prefs::{HiddenPinFileAction, ThreadPresentationPatch};
use crate::core::engine::store_handle::StoreError;
use crate::core::engine::CoreEngine;
use crate::core::events::CoreEvent;
use alolite_protocol::messaging::threads::mutations::{reset_hidden_pin, update_hidden_pin};
use alolite_protocol::messaging::threads::{
    delete_conversation, get_archived_conversations, get_hidden_conversations, get_pinned_refs,
    set_hidden_conversation, update_archived_conversation, update_pinned_conversation,
    ArchivedChatSnapshot, ArchivedChatUpdateAck, DeleteConversationAnchor, HiddenChatSnapshot,
    PinnedThreadRef,
};
use alolite_protocol::messaging::unread::{
    fetch_manual_unread_marks, get_mute_snapshot, set_mute_conversation, set_unread_mark,
    ManualUnreadMark, MuteSnapshot,
};
use alolite_protocol::session::Session;
use alolite_protocol::wire::ActionAck;
use alolite_storage::{OutboxMutationPayload, PendingMutation};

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

pub(super) fn ensure_ack_ok(ack: ActionAck, action: &str) -> Result<()> {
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
    pub(super) async fn enqueue_offline_outbox_mutation(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        entity_id: impl Into<String>,
        is_group: bool,
        payload: OutboxMutationPayload,
        client_ts_ms: i64,
    ) -> Result<bool> {
        let pending = PendingMutation::new(entity_id, is_group, payload, client_ts_ms);
        match self
            .store
            .enqueue_outbox_mutation_for(expected_uin, expected_epoch, pending)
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
                Ok(true)
            }
            Err(StoreError::StaleEpoch) => Ok(false),
            Err(StoreError::Storage(store_err)) => Err(store_err),
        }
    }

    pub(super) async fn commit_presentation_patches(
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
                alolite_common::logger::log_error("core::store", &format!("{log_op}: {err}"));
                self.store
                    .matches_account_epoch(expected_uin, expected_epoch)
            }
        }
    }

    pub(super) async fn apply_hidden_pin_action(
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
                        alolite_common::logger::log_error(
                            "core::write_hidden_pin_for",
                            &err.to_string(),
                        );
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
                        alolite_common::logger::log_error(
                            "core::remove_hidden_pin_for",
                            &err.to_string(),
                        );
                        self.store
                            .matches_account_epoch(expected_uin, expected_epoch)
                    }
                }
            }
        }
    }
}
