use std::sync::Arc;

use super::{SessionThreadMutationTransport, ThreadMutationTransport};
use crate::core::engine::store_handle::StoreError;
use crate::core::engine::threads::prefs::{
    compute_hidden_control_diff, compute_hidden_diff, compute_pinned_control_diff,
    compute_pinned_diff, SyncControlEffects, ThreadPresentationPatch,
};
use crate::core::engine::CoreEngine;
use crate::core::events::CoreEvent;
use alolite_common::clock::normalize_ts_ms;
use alolite_protocol::messaging::threads::{
    HiddenChatControlEvent, HiddenChatSnapshot, PinnedControlEvent, PinnedThreadRef,
};
use alolite_protocol::session::Session;
use alolite_storage::{canonical_outbox_entity_id, OutboxOp};

impl CoreEngine {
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

    pub(in crate::core::engine::threads) async fn sync_pinned_conversations_with<
        T: ThreadMutationTransport,
    >(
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
                alolite_common::logger::log_error(
                    "core::sync_pinned_conversations",
                    &e.to_string(),
                );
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

    pub(in crate::core::engine::threads) async fn sync_hidden_conversations_with<
        T: ThreadMutationTransport,
    >(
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
                alolite_common::logger::log_error(
                    "core::sync_hidden_conversations",
                    &e.to_string(),
                );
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
        mut effects: SyncControlEffects,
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
                std::mem::take(&mut effects.hidden_chat_events),
            )
            .await;
            if !self
                .store
                .matches_account_epoch(expected_uin, expected_epoch)
            {
                return false;
            }
        }
        if let Some(aliases) = effects.aliases.take() {
            self.replace_contact_aliases(aliases.clone());
            self.emit(CoreEvent::ContactAliasesSynced(aliases));
        }
        self.apply_pinned_control_effects(s, expected_uin, expected_epoch, &mut effects)
            .await;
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
                std::mem::take(&mut effects.archived_chat_events),
            )
            .await;
        }
        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return false;
        }
        self.apply_mute_control_effects(expected_uin, expected_epoch, &mut effects)
            .await;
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

    async fn apply_pinned_control_effects(
        &self,
        s: &Session,
        expected_uin: &str,
        expected_epoch: u64,
        effects: &mut SyncControlEffects,
    ) {
        if let Some(pinned) = effects.pinned.take() {
            self.apply_pinned_snapshot(expected_uin, expected_epoch, pinned)
                .await;
        } else if effects.sync_pinned_snapshot {
            self.sync_pinned_conversations(s, expected_uin, expected_epoch)
                .await;
        } else if !effects.pinned_events.is_empty() {
            let pinned_events = std::mem::take(&mut effects.pinned_events);
            let mut stale_pin_keys: Vec<(String, OutboxOp, i64)> = Vec::new();
            for ev in &pinned_events {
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
                    alolite_common::logger::log_error(
                        "core::outbox",
                        &format!("prune stale pin outbox: {err}"),
                    );
                }
            }
            self.apply_pinned_controls(expected_uin, expected_epoch, pinned_events)
                .await;
        }
    }

    async fn apply_mute_control_effects(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        effects: &mut SyncControlEffects,
    ) {
        if let Some(mutes) = effects.mutes.take() {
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
                alolite_common::logger::log_error(
                    "core::outbox",
                    &format!("prune stale mute outbox: {err}"),
                );
            }
        }
        if !effects.mute_events.is_empty() {
            let normalized_events: Vec<_> = std::mem::take(&mut effects.mute_events)
                .into_iter()
                .map(|mut ev| {
                    ev.thread_id = self.canonical_thread_id(&ev.thread_id, ev.is_group);
                    ev
                })
                .collect();
            let patches: Vec<_> = normalized_events
                .iter()
                .map(|ev| {
                    ThreadPresentationPatch::muted(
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
                alolite_common::logger::log_error("core::apply_mute_events", &err.to_string());
            }
            self.emit(CoreEvent::MuteEventsReceived(normalized_events));
        }
    }
}
