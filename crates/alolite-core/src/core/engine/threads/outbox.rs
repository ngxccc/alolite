use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use super::mutations::{SessionThreadMutationTransport, ThreadMutationTransport};
use super::prefs::{resolve_mute_state, ThreadPresentationPatch};
use super::thread_id_aliases;
use crate::core::engine::lifecycle::AtomicFlagGuard;
use crate::core::engine::store_handle::StoreError;
use crate::core::engine::CoreEngine;
use crate::core::events::CoreEvent;
use alolite_common::clock::{normalize_ts_ms, unix_now};
use alolite_protocol::messaging::threads::{
    ArchivedChatSnapshot, PinnedControlEvent, PinnedThreadRef,
};
use alolite_protocol::messaging::unread::{ManualUnreadMark, MuteSnapshot};
use alolite_protocol::messaging::Thread;
use alolite_protocol::session::{Session, SessionError, SessionStatus};
use alolite_storage::{
    canonical_outbox_entity_id, OutboxMutationPayload, OutboxOp, PendingMutation,
};

const MAX_OUTBOX_ATTEMPTS: u32 = 10;

/// True only for transport/network/5xx/429 failures; never classifies auth, pre-login, or 4xx errors as offline.
pub(in crate::core::engine) fn is_transient_offline_error(err: &anyhow::Error) -> bool {
    if err.downcast_ref::<SessionError>().is_some() {
        return false;
    }
    if err.chain().any(|cause| {
        cause.downcast_ref::<reqwest::Error>().is_some()
            || cause.downcast_ref::<std::io::Error>().is_some()
    }) {
        return true;
    }
    let lower = err.to_string().to_ascii_lowercase();
    lower.contains("timeout")
        || lower.contains("timed out")
        || lower.contains("connection refused")
        || lower.contains("connection reset")
        || lower.contains("broken pipe")
        || lower.contains("dns error")
        || lower.contains("network")
        || lower.contains("offline")
        || lower.contains("unreachable")
        || lower.contains("http 429")
        || lower.contains("http 502")
        || lower.contains("http 503")
        || lower.contains("http 504")
}

#[derive(Debug, Default, Clone)]
pub(in crate::core::engine) struct ReconcileServerState {
    pub mutes: Option<MuteSnapshot>,
    pub pinned: Option<Vec<PinnedThreadRef>>,
    pub archived: Option<ArchivedChatSnapshot>,
    pub manual_unreads: Option<Vec<ManualUnreadMark>>,
    pub server_timestamps_ms: HashMap<(String, OutboxOp), i64>,
}

impl ReconcileServerState {
    pub fn record_server_ts(&mut self, entity_id: String, op: OutboxOp, raw_ts: i64) {
        let ts_ms = normalize_ts_ms(raw_ts);
        if ts_ms <= 0 {
            return;
        }
        self.server_timestamps_ms
            .entry((entity_id, op))
            .and_modify(|prev| *prev = (*prev).max(ts_ms))
            .or_insert(ts_ms);
    }

    pub fn ingest_mute_snapshot(&mut self, snap: MuteSnapshot) {
        for (entity_id, ts_ms) in snap.entry_timestamps_ms() {
            self.record_server_ts(entity_id, OutboxOp::SetMute, ts_ms);
        }
        self.mutes = Some(snap);
    }

    pub fn ingest_pinned_controls(&mut self, events: &[PinnedControlEvent]) {
        for ev in events {
            let ts_ms = normalize_ts_ms(ev.ts);
            if ts_ms <= 0 {
                continue;
            }
            for item in &ev.items {
                let entity_id = canonical_outbox_entity_id(&item.thread_id, item.is_group);
                self.record_server_ts(entity_id, OutboxOp::Pin, ts_ms);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::core::engine) enum OutboxDecision {
    DropStale { server_ts_ms: i64 },
    DropConverged,
    Replay,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(in crate::core::engine) struct OutboxReconcileReport {
    pub replayed: usize,
    pub dropped_stale: usize,
    pub dropped_converged: usize,
    pub failed_transient: usize,
    pub dropped_permanent: usize,
    pub thread_patches: Vec<OutboxThreadPatch>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::core::engine) enum OutboxThreadPatch {
    Pin {
        entity_id: String,
        pin: bool,
    },
    Mute {
        entity_id: String,
        muted: bool,
        muted_until: Option<i64>,
    },
    MarkUnread {
        entity_id: String,
        unread: bool,
    },
    Archived {
        entity_id: String,
        archived: bool,
    },
}

impl OutboxReconcileReport {
    pub fn apply_to_threads(&self, threads: &mut [Thread]) {
        if self.thread_patches.is_empty() {
            return;
        }
        for thread in threads.iter_mut() {
            let tid_entity = canonical_outbox_entity_id(&thread.id, thread.is_group);
            for patch in &self.thread_patches {
                match patch {
                    OutboxThreadPatch::Pin { entity_id, pin } if entity_id == &tid_entity => {
                        thread.presentation.pinned = *pin;
                    }
                    OutboxThreadPatch::Mute {
                        entity_id,
                        muted,
                        muted_until,
                    } if entity_id == &tid_entity => {
                        thread.presentation.muted = *muted;
                        thread.unread.muted = *muted;
                        thread.unread.muted_until = *muted_until;
                    }
                    OutboxThreadPatch::MarkUnread { entity_id, unread }
                        if entity_id == &tid_entity =>
                    {
                        thread.unread.marked_unread = *unread;
                    }
                    OutboxThreadPatch::Archived {
                        entity_id,
                        archived,
                    } if entity_id == &tid_entity => {
                        thread.presentation.archived = *archived && !thread.presentation.hidden;
                    }
                    _ => {}
                }
            }
        }
    }
}

/// Resolves a pending outbox mutation against authoritative server state (`INV-10`).
pub(in crate::core::engine) fn decide_outbox_action(
    entry: &PendingMutation,
    server: &ReconcileServerState,
) -> OutboxDecision {
    if let Some(&server_ts_ms) = server
        .server_timestamps_ms
        .get(&(entry.entity_id.clone(), entry.op))
    {
        if server_ts_ms > entry.client_updated_at_ms {
            return OutboxDecision::DropStale { server_ts_ms };
        }
    }

    match &entry.payload {
        OutboxMutationPayload::SetMute { mute, duration_sec } => {
            if let Some(snap) = &server.mutes {
                if snap.authoritative {
                    let server_until = snap.mutes.get(&entry.entity_id).copied();
                    let converged = if !*mute || *duration_sec == 0 {
                        server_until.is_none()
                    } else if *duration_sec < 0 {
                        server_until == Some(-1)
                    } else {
                        false
                    };
                    if converged {
                        return OutboxDecision::DropConverged;
                    }
                }
            }
        }
        OutboxMutationPayload::Pin { pin } => {
            if let Some(pinned) = &server.pinned {
                let server_pinned = pinned.iter().any(|p| {
                    canonical_outbox_entity_id(&p.thread_id, p.is_group) == entry.entity_id
                });
                if server_pinned == *pin {
                    return OutboxDecision::DropConverged;
                }
            }
        }
        OutboxMutationPayload::MarkUnread { unread } => {
            if let Some(marks) = &server.manual_unreads {
                // `parse_manual_unread_marks` already normalizes groups to `g<id>` and DMs to `<id>`.
                let server_unread = marks.iter().any(|m| m.thread_id == entry.entity_id);
                if server_unread == *unread {
                    return OutboxDecision::DropConverged;
                }
            }
        }
        OutboxMutationPayload::SetArchived { archived } => {
            if let Some(snap) = &server.archived {
                let server_archived = snap.items.iter().any(|item| {
                    canonical_outbox_entity_id(&item.thread_id, item.is_group) == entry.entity_id
                });
                if server_archived == *archived {
                    return OutboxDecision::DropConverged;
                }
            }
        }
    }

    OutboxDecision::Replay
}

impl CoreEngine {
    pub(in crate::core::engine) async fn reconcile_outbox(
        self: &Arc<Self>,
        s: &Session,
        expected_uin: &str,
        expected_epoch: u64,
        preloaded: Option<ReconcileServerState>,
    ) -> OutboxReconcileReport {
        self.reconcile_outbox_with(
            &SessionThreadMutationTransport(s),
            expected_uin,
            expected_epoch,
            preloaded,
        )
        .await
    }

    pub(super) async fn reconcile_outbox_with<T: ThreadMutationTransport>(
        self: &Arc<Self>,
        transport: &T,
        expected_uin: &str,
        expected_epoch: u64,
        preloaded: Option<ReconcileServerState>,
    ) -> OutboxReconcileReport {
        let mut report = OutboxReconcileReport::default();
        let Some(_reconcile_guard) = AtomicFlagGuard::try_acquire(&self.outbox_reconciling) else {
            return report;
        };
        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return report;
        }
        let pending = match self
            .store
            .list_outbox_mutations_for(expected_uin, expected_epoch)
            .await
        {
            Ok(rows) => rows,
            Err(StoreError::StaleEpoch) => return report,
            Err(StoreError::Storage(err)) => {
                alolite_common::logger::log_error(
                    "core::outbox",
                    &format!("list pending mutations: {err}"),
                );
                return report;
            }
        };
        if pending.is_empty() {
            self.outbox_dirty.store(false, Ordering::Release);
            return report;
        }

        let Some(server) = self
            .pull_authoritative_server_state(
                transport,
                expected_uin,
                expected_epoch,
                &pending,
                preloaded.unwrap_or_default(),
            )
            .await
        else {
            return report;
        };

        for entry in pending {
            if !self
                .store
                .matches_account_epoch(expected_uin, expected_epoch)
            {
                break;
            }
            match decide_outbox_action(&entry, &server) {
                OutboxDecision::DropStale { server_ts_ms } => {
                    alolite_common::logger::log_tag(
                        "core::outbox",
                        alolite_common::logger::LogLevel::Info,
                        &format!(
                            "dropping stale outbox {:?} for {} (server_ts_ms={} > client_updated_at_ms={})",
                            entry.op, entry.entity_id, server_ts_ms, entry.client_updated_at_ms
                        ),
                    );
                    self.delete_outbox_entry_logged(
                        expected_uin,
                        expected_epoch,
                        &entry.entity_id,
                        entry.op,
                        entry.client_updated_at_ms,
                    )
                    .await;
                    if entry.op == OutboxOp::MarkUnread {
                        if let Some(marks) = &server.manual_unreads {
                            let server_unread =
                                marks.iter().any(|m| m.thread_id == entry.entity_id);
                            if let Err(StoreError::Storage(err)) = self
                                .store
                                .mark_thread_unread_for(
                                    expected_uin,
                                    expected_epoch,
                                    &entry.thread_id,
                                    server_unread,
                                )
                                .await
                            {
                                alolite_common::logger::log_error(
                                    "core::outbox",
                                    &format!("revert stale mark_unread: {err}"),
                                );
                            }
                            if self
                                .store
                                .matches_account_epoch(expected_uin, expected_epoch)
                            {
                                self.emit(CoreEvent::ThreadReadStateChanged {
                                    thread_id: entry.thread_id.clone(),
                                    last_seen_id: None,
                                    marked_unread: server_unread,
                                });
                                report.thread_patches.push(OutboxThreadPatch::MarkUnread {
                                    entity_id: entry.entity_id.clone(),
                                    unread: server_unread,
                                });
                            }
                        }
                    }
                    report.dropped_stale += 1;
                }
                OutboxDecision::DropConverged => {
                    self.delete_outbox_entry_logged(
                        expected_uin,
                        expected_epoch,
                        &entry.entity_id,
                        entry.op,
                        entry.client_updated_at_ms,
                    )
                    .await;
                    report.dropped_converged += 1;
                }
                OutboxDecision::Replay => {
                    if !self
                        .replay_single_outbox_entry(
                            transport,
                            expected_uin,
                            expected_epoch,
                            &entry,
                            &mut report,
                        )
                        .await
                    {
                        break;
                    }
                }
            }
        }

        if report.failed_transient == 0
            && self
                .store
                .matches_account_epoch(expected_uin, expected_epoch)
        {
            self.outbox_dirty.store(false, Ordering::Release);
        }
        report
    }

    async fn pull_authoritative_server_state<T: ThreadMutationTransport>(
        self: &Arc<Self>,
        transport: &T,
        expected_uin: &str,
        expected_epoch: u64,
        pending: &[PendingMutation],
        mut server: ReconcileServerState,
    ) -> Option<ReconcileServerState> {
        let need_mute = pending.iter().any(|p| p.op == OutboxOp::SetMute);
        let need_pin = pending.iter().any(|p| p.op == OutboxOp::Pin);
        let need_archived = pending.iter().any(|p| p.op == OutboxOp::SetArchived);
        let need_unread = pending.iter().any(|p| p.op == OutboxOp::MarkUnread);
        let now = unix_now();

        if need_mute && server.mutes.is_none() {
            match transport.get_mute_snapshot(now).await {
                Ok(snap) => {
                    if !self
                        .store
                        .matches_account_epoch(expected_uin, expected_epoch)
                    {
                        return None;
                    }
                    if snap.authoritative {
                        let normalized = self.sync_mute_snapshot_into_settings(snap.mutes.clone());
                        self.emit(CoreEvent::MuteSnapshotSynced(normalized));
                    }
                    server.ingest_mute_snapshot(snap);
                }
                Err(err) => {
                    self.handle_reconcile_error(
                        expected_uin,
                        expected_epoch,
                        "get_mute_snapshot",
                        &err,
                    )
                    .await;
                    return None;
                }
            }
        }

        if need_pin && server.pinned.is_none() {
            match transport.get_pinned_refs().await {
                Ok(pinned) => {
                    if !self
                        .store
                        .matches_account_epoch(expected_uin, expected_epoch)
                    {
                        return None;
                    }
                    self.apply_pinned_snapshot(expected_uin, expected_epoch, pinned.clone())
                        .await;
                    server.pinned = Some(pinned);
                }
                Err(err) => {
                    self.handle_reconcile_error(
                        expected_uin,
                        expected_epoch,
                        "get_pinned_refs",
                        &err,
                    )
                    .await;
                    return None;
                }
            }
        }

        if need_archived && server.archived.is_none() {
            match transport.get_archived_conversations(0).await {
                Ok(snap) => {
                    if !self
                        .store
                        .matches_account_epoch(expected_uin, expected_epoch)
                    {
                        return None;
                    }
                    self.apply_archived_snapshot(expected_uin, expected_epoch, snap.clone())
                        .await;
                    server.archived = Some(snap);
                }
                Err(err) => {
                    self.handle_reconcile_error(
                        expected_uin,
                        expected_epoch,
                        "get_archived_conversations",
                        &err,
                    )
                    .await;
                    return None;
                }
            }
        }

        if need_unread && server.manual_unreads.is_none() {
            match transport.fetch_manual_unread_marks().await {
                Ok(marks) => {
                    if !self
                        .store
                        .matches_account_epoch(expected_uin, expected_epoch)
                    {
                        return None;
                    }
                    server.manual_unreads = Some(marks);
                }
                Err(err) => {
                    self.handle_reconcile_error(
                        expected_uin,
                        expected_epoch,
                        "fetch_manual_unread_marks",
                        &err,
                    )
                    .await;
                    return None;
                }
            }
        }

        Some(server)
    }

    async fn replay_single_outbox_entry<T: ThreadMutationTransport>(
        self: &Arc<Self>,
        transport: &T,
        expected_uin: &str,
        expected_epoch: u64,
        entry: &PendingMutation,
        report: &mut OutboxReconcileReport,
    ) -> bool {
        let rpc_res = match &entry.payload {
            OutboxMutationPayload::SetMute { mute, duration_sec } => {
                transport
                    .set_muted(&entry.thread_id, entry.is_group, *duration_sec, *mute)
                    .await
            }
            OutboxMutationPayload::Pin { pin } => {
                transport
                    .update_pinned(&entry.thread_id, entry.is_group, *pin)
                    .await
            }
            OutboxMutationPayload::MarkUnread { unread } => {
                transport
                    .set_unread_mark(&entry.thread_id, entry.is_group, *unread)
                    .await
            }
            OutboxMutationPayload::SetArchived { archived } => {
                let local_version = match self
                    .store
                    .load_archived_list_version_for(expected_uin, expected_epoch)
                    .await
                {
                    Ok(v) => v,
                    Err(StoreError::StaleEpoch) => return false,
                    Err(StoreError::Storage(err)) => {
                        alolite_common::logger::log_error(
                            "core::outbox",
                            &format!("load archived version: {err}"),
                        );
                        0
                    }
                };
                match transport
                    .update_archived_conversation(
                        &entry.thread_id,
                        entry.is_group,
                        *archived,
                        local_version,
                    )
                    .await
                {
                    Ok(res) => {
                        if res.need_resync {
                            self.sync_archived_conversations_with(
                                transport,
                                expected_uin,
                                expected_epoch,
                                true,
                            )
                            .await;
                        } else if res.version > local_version {
                            match self
                                .store
                                .save_archived_list_version_for(
                                    expected_uin,
                                    expected_epoch,
                                    res.version,
                                )
                                .await
                            {
                                Ok(()) => {}
                                Err(StoreError::StaleEpoch) => return false,
                                Err(StoreError::Storage(err)) => {
                                    alolite_common::logger::log_error(
                                        "core::outbox",
                                        &format!("save archived version: {err}"),
                                    );
                                }
                            }
                        }
                        Ok(res.ack)
                    }
                    Err(err) => Err(err),
                }
            }
        };

        match rpc_res {
            Ok(ack) if ack.is_ok() => {
                self.delete_outbox_entry_logged(
                    expected_uin,
                    expected_epoch,
                    &entry.entity_id,
                    entry.op,
                    entry.client_updated_at_ms,
                )
                .await;
                if let Some(patch) = self
                    .apply_replayed_outbox_mutation(expected_uin, expected_epoch, entry)
                    .await
                {
                    report.thread_patches.push(patch);
                }
                report.replayed += 1;
                true
            }
            Ok(ack) => {
                if ack
                    .err_code()
                    .is_some_and(|c| SessionStatus::from_error_code(c) == SessionStatus::Expired)
                {
                    self.expire_session_during_reconcile(expected_uin, expected_epoch)
                        .await;
                    return false;
                }
                let code = ack.err_code().unwrap_or(-1);
                alolite_common::logger::log_error(
                    "core::outbox",
                    &format!(
                        "dropping rejected outbox {:?} for {} (code={code})",
                        entry.op, entry.entity_id
                    ),
                );
                self.delete_outbox_entry_logged(
                    expected_uin,
                    expected_epoch,
                    &entry.entity_id,
                    entry.op,
                    entry.client_updated_at_ms,
                )
                .await;
                report.dropped_permanent += 1;
                true
            }
            Err(err) => {
                if SessionStatus::from_error(&err) == SessionStatus::Expired {
                    self.expire_session_during_reconcile(expected_uin, expected_epoch)
                        .await;
                    return false;
                }
                if is_transient_offline_error(&err) && entry.attempt_count + 1 < MAX_OUTBOX_ATTEMPTS
                {
                    if let Err(StoreError::Storage(store_err)) = self
                        .store
                        .record_outbox_attempt_error_for(
                            expected_uin,
                            expected_epoch,
                            entry.entity_id.clone(),
                            entry.op,
                            err.to_string(),
                        )
                        .await
                    {
                        alolite_common::logger::log_error(
                            "core::outbox",
                            &format!("record attempt error: {store_err}"),
                        );
                    }
                    report.failed_transient += 1;
                    return false;
                }
                alolite_common::logger::log_error(
                    "core::outbox",
                    &format!(
                        "dropping non-retryable outbox {:?} for {}: {err}",
                        entry.op, entry.entity_id
                    ),
                );
                self.delete_outbox_entry_logged(
                    expected_uin,
                    expected_epoch,
                    &entry.entity_id,
                    entry.op,
                    entry.client_updated_at_ms,
                )
                .await;
                report.dropped_permanent += 1;
                true
            }
        }
    }

    async fn handle_reconcile_error(
        self: &Arc<Self>,
        expected_uin: &str,
        expected_epoch: u64,
        op_name: &str,
        err: &anyhow::Error,
    ) {
        if SessionStatus::from_error(err) == SessionStatus::Expired {
            self.expire_session_during_reconcile(expected_uin, expected_epoch)
                .await;
        } else {
            alolite_common::logger::log_error(
                "core::outbox",
                &format!("abort reconcile; {op_name}: {err}"),
            );
        }
    }

    async fn expire_session_during_reconcile(
        self: &Arc<Self>,
        expected_uin: &str,
        expected_epoch: u64,
    ) {
        let _expired = self
            .handle_expired_session_for_epoch(
                expected_uin,
                expected_epoch,
                "Phiên đăng nhập (zpw_sek) đã hết hạn trên máy chủ Zalo",
            )
            .await;
    }

    async fn delete_outbox_entry_logged(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        entity_id: &str,
        op: OutboxOp,
        max_client_ts_ms: i64,
    ) {
        if let Err(StoreError::Storage(err)) = self
            .store
            .delete_outbox_mutation_if_older_for(
                expected_uin,
                expected_epoch,
                entity_id.to_string(),
                op,
                max_client_ts_ms,
            )
            .await
        {
            alolite_common::logger::log_error(
                "core::outbox",
                &format!("delete outbox entry: {err}"),
            );
        }
    }

    async fn apply_replayed_outbox_mutation(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        entry: &PendingMutation,
    ) -> Option<OutboxThreadPatch> {
        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return None;
        }
        let canonical_id = self.canonical_thread_id(&entry.thread_id, entry.is_group);
        let aliases = thread_id_aliases(&entry.thread_id, entry.is_group);
        match &entry.payload {
            OutboxMutationPayload::Pin { pin } => {
                if let Err(StoreError::Storage(err)) = self
                    .store
                    .apply_thread_presentation_patches_for(
                        expected_uin,
                        expected_epoch,
                        vec![ThreadPresentationPatch::pinned(
                            &canonical_id,
                            entry.is_group,
                            *pin,
                        )],
                    )
                    .await
                {
                    alolite_common::logger::log_error(
                        "core::outbox",
                        &format!("apply replayed pin: {err}"),
                    );
                }
                if !self
                    .store
                    .matches_account_epoch(expected_uin, expected_epoch)
                {
                    return None;
                }
                let updated = self.update_settings_with(|settings| {
                    settings.pinned_threads.retain(|id| !aliases.contains(id));
                    if *pin {
                        settings.pinned_threads.push(canonical_id);
                    }
                });
                self.emit(CoreEvent::SettingsUpdated(updated));
                Some(OutboxThreadPatch::Pin {
                    entity_id: entry.entity_id.clone(),
                    pin: *pin,
                })
            }
            OutboxMutationPayload::SetMute { mute, duration_sec } => {
                let (muted, muted_until, settings_until) =
                    resolve_mute_state(*mute, *duration_sec, unix_now());
                if let Err(StoreError::Storage(err)) = self
                    .store
                    .apply_thread_presentation_patches_for(
                        expected_uin,
                        expected_epoch,
                        vec![ThreadPresentationPatch::muted(
                            &canonical_id,
                            entry.is_group,
                            muted,
                            muted_until,
                        )],
                    )
                    .await
                {
                    alolite_common::logger::log_error(
                        "core::outbox",
                        &format!("apply replayed mute: {err}"),
                    );
                }
                if !self
                    .store
                    .matches_account_epoch(expected_uin, expected_epoch)
                {
                    return None;
                }
                let updated = self.update_settings_with(|settings| {
                    for alias in &aliases {
                        settings.muted_threads.remove(alias);
                    }
                    if let Some(until) = settings_until {
                        settings.muted_threads.insert(canonical_id, until);
                    }
                });
                self.emit(CoreEvent::SettingsUpdated(updated));
                Some(OutboxThreadPatch::Mute {
                    entity_id: entry.entity_id.clone(),
                    muted,
                    muted_until,
                })
            }
            OutboxMutationPayload::MarkUnread { unread } => {
                if let Err(StoreError::Storage(err)) = self
                    .store
                    .mark_thread_unread_for(expected_uin, expected_epoch, &entry.thread_id, *unread)
                    .await
                {
                    alolite_common::logger::log_error(
                        "core::outbox",
                        &format!("apply replayed mark_unread: {err}"),
                    );
                }
                if !self
                    .store
                    .matches_account_epoch(expected_uin, expected_epoch)
                {
                    return None;
                }
                self.emit(CoreEvent::ThreadReadStateChanged {
                    thread_id: entry.thread_id.clone(),
                    last_seen_id: None,
                    marked_unread: *unread,
                });
                Some(OutboxThreadPatch::MarkUnread {
                    entity_id: entry.entity_id.clone(),
                    unread: *unread,
                })
            }
            OutboxMutationPayload::SetArchived { archived } => {
                let is_hidden = {
                    let settings = self.settings();
                    aliases
                        .iter()
                        .any(|id| settings.hidden_threads.contains(id))
                };
                if let Err(StoreError::Storage(err)) = self
                    .store
                    .apply_thread_presentation_patches_for(
                        expected_uin,
                        expected_epoch,
                        vec![ThreadPresentationPatch::archived(
                            &canonical_id,
                            entry.is_group,
                            *archived && !is_hidden,
                        )],
                    )
                    .await
                {
                    alolite_common::logger::log_error(
                        "core::outbox",
                        &format!("apply replayed archived: {err}"),
                    );
                }
                if !self
                    .store
                    .matches_account_epoch(expected_uin, expected_epoch)
                {
                    return None;
                }
                let updated = self.update_settings_with(|settings| {
                    for alias in &aliases {
                        settings.archived_threads.remove(alias);
                    }
                    if *archived {
                        settings.archived_threads.insert(canonical_id);
                    }
                });
                self.emit(CoreEvent::SettingsUpdated(updated));
                Some(OutboxThreadPatch::Archived {
                    entity_id: entry.entity_id.clone(),
                    archived: *archived && !is_hidden,
                })
            }
        }
    }
}
