use anyhow::Result;

use super::thread_id_aliases;
use crate::clock::unix_now;
use crate::core::engine::CoreEngine;
use crate::core::events::CoreEvent;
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

    pub(in crate::core::engine) async fn sync_pinned_conversations(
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

    pub(in crate::core::engine) async fn sync_hidden_conversations(&self, s: &Session) {
        match get_hidden_conversations(s).await {
            Ok(snapshot) => self.apply_hidden_chat_snapshot(snapshot).await,
            Err(e) => {
                crate::logger::log_error("core::sync_hidden_conversations", &e.to_string());
            }
        }
    }

    pub(in crate::core::engine) async fn write_hidden_pin_file(
        &self,
        pin_hash: String,
    ) -> std::io::Result<()> {
        let pin_path = self.paths.data_dir().join("hidden_pin.sha256");
        tokio::task::spawn_blocking(move || std::fs::write(&pin_path, &pin_hash))
            .await
            .unwrap_or_else(|e| Err(std::io::Error::other(e)))
    }

    pub(in crate::core::engine) async fn remove_hidden_pin_file(&self) {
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

    pub(in crate::core::engine) async fn read_hidden_pin_file(&self) -> String {
        let pin_path = self.paths.data_dir().join("hidden_pin.sha256");
        tokio::task::spawn_blocking(move || std::fs::read_to_string(&pin_path).unwrap_or_default())
            .await
            .unwrap_or_default()
    }

    pub(in crate::core::engine) async fn apply_hidden_chat_snapshot(
        &self,
        snapshot: HiddenChatSnapshot,
    ) {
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

    pub(in crate::core::engine) async fn apply_hidden_chat_controls(
        &self,
        events: Vec<HiddenChatControlEvent>,
    ) {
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
}
