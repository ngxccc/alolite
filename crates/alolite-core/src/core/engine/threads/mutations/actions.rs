use anyhow::Result;

use super::{ensure_ack_ok, SessionThreadMutationTransport, ThreadMutationTransport};
use crate::core::engine::store_handle::StoreError;
use crate::core::engine::threads::outbox::is_transient_offline_error;
use crate::core::engine::threads::prefs::{
    is_group_id, resolve_mute_state, HiddenPinFileAction, HiddenPinPolicy, ThreadPresentationPatch,
};
use crate::core::engine::threads::thread_id_aliases;
use crate::core::engine::CoreEngine;
use crate::core::events::CoreEvent;
use crate::core::ipc::{CoreErrorCode, CoreErrorDto, CoreErrorReason};
use alolite_common::clock::{now_ms, unix_now};
use alolite_protocol::messaging::threads::DeleteConversationAnchor;
use alolite_protocol::wire::strip_group_prefix;
use alolite_storage::{canonical_outbox_entity_id, OutboxMutationPayload, OutboxOp};

impl CoreEngine {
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

    pub(in crate::core::engine::threads) async fn pin_thread_with<T: ThreadMutationTransport>(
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
                    alolite_common::logger::log_error(
                        "core::outbox",
                        &format!("clear pin outbox: {err}"),
                    );
                }
            }
            Err(err) if is_transient_offline_error(&err) => {
                if !self
                    .store
                    .matches_account_epoch(&expected_uin, expected_epoch)
                {
                    return Ok(());
                }
                if !self
                    .enqueue_offline_outbox_mutation(
                        &expected_uin,
                        expected_epoch,
                        canonical_id.clone(),
                        is_group,
                        OutboxMutationPayload::Pin { pin },
                        client_ts_ms,
                    )
                    .await?
                {
                    return Ok(());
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

    pub(in crate::core::engine::threads) async fn mark_thread_unread_with<
        T: ThreadMutationTransport,
    >(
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
                alolite_common::logger::log_error(
                    "core::store",
                    &format!("mark_thread_unread_for: {err}"),
                );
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
                    alolite_common::logger::log_error(
                        "core::outbox",
                        &format!("clear mark_unread outbox: {err}"),
                    );
                }
            }
            Ok(ack) => {
                let code = ack.err_code().unwrap_or(-1);
                alolite_common::logger::log_error(
                    "threads",
                    &format!("set_unread_mark rejected ({code})"),
                );
            }
            Err(err) if is_transient_offline_error(&err) => {
                if let Err(store_err) = self
                    .enqueue_offline_outbox_mutation(
                        &expected_uin,
                        expected_epoch,
                        thread_id,
                        is_group,
                        OutboxMutationPayload::MarkUnread { unread },
                        client_ts_ms,
                    )
                    .await
                {
                    alolite_common::logger::log_error(
                        "core::outbox",
                        &format!("enqueue mark_unread failed: {store_err}"),
                    );
                }
            }
            Err(err) => {
                alolite_common::logger::log_error("threads", &format!("set_unread_mark: {err}"));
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

    pub(in crate::core::engine::threads) async fn mute_thread_with<T: ThreadMutationTransport>(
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
                    alolite_common::logger::log_error(
                        "core::outbox",
                        &format!("clear mute outbox: {err}"),
                    );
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
                if !self
                    .enqueue_offline_outbox_mutation(
                        &expected_uin,
                        expected_epoch,
                        canonical_id.clone(),
                        is_group,
                        OutboxMutationPayload::SetMute { mute, duration_sec },
                        client_ts_ms,
                    )
                    .await?
                {
                    return Ok(());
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
            if let Some(synced) = self
                .reconcile_mute_snapshot(
                    transport,
                    &expected_uin,
                    expected_epoch,
                    now,
                    &aliases,
                    &canonical_id,
                    settings_until,
                )
                .await
            {
                updated = synced;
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

    #[allow(
        clippy::too_many_arguments,
        reason = "reconciles server mute snapshot against local aliases for an account epoch"
    )]
    async fn reconcile_mute_snapshot<T: ThreadMutationTransport>(
        &self,
        transport: &T,
        expected_uin: &str,
        expected_epoch: u64,
        now: i64,
        aliases: &[String],
        canonical_id: &str,
        settings_until: Option<i64>,
    ) -> Option<crate::core::settings::AppSettings> {
        let snap = transport.get_mute_snapshot(now).await.ok()?;
        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return None;
        }
        let known = self.known_threads_snapshot();
        let mut normalized = self.normalize_mute_map(snap.mutes);
        for alias in aliases {
            normalized.remove(alias);
        }
        if let Some(until) = settings_until {
            normalized.entry(canonical_id.to_string()).or_insert(until);
        }
        let updated = self.update_settings_with(|settings| {
            for alias in aliases {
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
        Some(updated)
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

    pub(in crate::core::engine::threads) async fn hide_thread_with<T: ThreadMutationTransport>(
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

    pub(in crate::core::engine::threads) async fn set_hidden_chat_pin_with<
        T: ThreadMutationTransport,
    >(
        &self,
        transport: &T,
        pin: &str,
    ) -> Result<(), CoreErrorDto> {
        let hash = HiddenPinPolicy::validate_and_hash(pin)
            .map_err(|e| CoreErrorDto::from_anyhow(e.into()))?;
        let local_hash = HiddenPinPolicy::hash_local_salted(pin)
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
            .write_hidden_pin_for(&expected_uin, expected_epoch, local_hash)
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
        self.hidden_pin_gate
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .mark_unlocked(expected_epoch);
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

    pub(in crate::core::engine::threads) async fn reset_hidden_chat_pin_with<
        T: ThreadMutationTransport,
    >(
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
        {
            let gate = self
                .hidden_pin_gate
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Err(wait_secs) = gate.check_rate_limit() {
                return Err(CoreErrorDto::with_reason(
                    CoreErrorCode::InvalidInput,
                    CoreErrorReason::IncorrectHiddenChatPin,
                    format!("too many failed hidden chat PIN attempts; retry in {wait_secs}s"),
                ));
            }
        }
        let (_, expected_uin, _, expected_epoch) = self.store.snapshot_location();
        let stored = match self
            .store
            .read_hidden_pin_for(&expected_uin, expected_epoch)
            .await
        {
            Ok(hash) => hash,
            Err(StoreError::StaleEpoch) => String::new(),
            Err(StoreError::Storage(err)) => {
                alolite_common::logger::log_error("core::read_hidden_pin_for", &err.to_string());
                String::new()
            }
        };
        if !HiddenPinPolicy::verify(&stored, pin) {
            self.hidden_pin_gate
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .record_failure();
            return Err(CoreErrorDto::with_reason(
                CoreErrorCode::InvalidInput,
                CoreErrorReason::IncorrectHiddenChatPin,
                "incorrect hidden chat PIN",
            ));
        }
        self.hidden_pin_gate
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .mark_unlocked(expected_epoch);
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

    pub(in crate::core::engine::threads) async fn resolve_delete_conversation_anchor(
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

                let meta = serde_json::from_str::<alolite_storage::threads::CachedMessageWireData>(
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

    pub(in crate::core::engine::threads) async fn delete_thread_with<T: ThreadMutationTransport>(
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
                alolite_common::logger::log_tag(
                    "threads",
                    alolite_common::logger::LogLevel::Info,
                    &format!(
                        "delete_thread: group {thread_id} is gone/inaccessible on server (code={:?}); deleting local data",
                        ack.err_code()
                    ),
                );
            } else {
                ensure_ack_ok(ack, "Xóa hội thoại")?;
            }
        } else {
            alolite_common::logger::log_tag(
                "threads",
                alolite_common::logger::LogLevel::Info,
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
}
