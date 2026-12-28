use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::sync::atomic::{AtomicU32, AtomicU64};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use serde::Serialize;
use tokio::sync::Mutex;

use super::autoreply::{
    load_autoreply_rules, save_autoreply_rules, AutoReplyRule, AutoReplyRuleSet,
};
use super::events::{CoreEvent, CoreEventSink, NoopEventSink};
use crate::core::settings::AppSettings;
use alolite_call_media::engine::CallAudioMode;
use alolite_common::data_dir::AppPaths;
use alolite_common::keyring_store::MasterKeyStore;
use alolite_protocol::business::{QuickMessagesSnapshot, ServerAutoReplySnapshot};
use alolite_protocol::messaging::links::{UrlSafetyCache, SCAN_URL_CACHE_CAPACITY};
use alolite_protocol::messaging::polling::PollState;
use alolite_protocol::messaging::{ConversationLabelsSnapshot, Thread};
use alolite_protocol::session::Session;
use alolite_protocol::sync::SyncState;
use call::SessionCallSignalingTransport;
use store_handle::StoreHandle;

mod auth;
mod background;
mod board;
mod business;
pub mod call;
mod dispatch;
mod lifecycle;
mod maintenance;
mod media;
mod messaging;
mod messaging_actions;
mod messaging_cards;
mod messaging_groups;
mod messaging_media;
mod polls;
mod quick_messages;
mod social;
mod store_handle;
mod sync_pipeline;
mod threads;
pub mod zl_zip_importer;

pub use call::{CallManager, CallSnapshot};

#[cfg(test)]
mod tests;

const HIDDEN_PIN_UNLOCK_TTL: Duration = Duration::from_secs(15 * 60);
const HIDDEN_PIN_MAX_FAILURES: u32 = 5;
const HIDDEN_PIN_LOCKOUT_DURATION: Duration = Duration::from_secs(30);

#[derive(Debug, Default)]
pub(super) struct HiddenPinGate {
    unlocked_until: Option<std::time::Instant>,
    unlocked_epoch: u64,
    failed_attempts: u32,
    locked_out_until: Option<std::time::Instant>,
}

impl HiddenPinGate {
    pub(super) fn is_unlocked(&self, current_epoch: u64) -> bool {
        self.unlocked_epoch == current_epoch
            && self
                .unlocked_until
                .is_some_and(|until| std::time::Instant::now() < until)
    }

    pub(super) fn mark_unlocked(&mut self, current_epoch: u64) {
        self.unlocked_epoch = current_epoch;
        self.unlocked_until = Some(std::time::Instant::now() + HIDDEN_PIN_UNLOCK_TTL);
        self.failed_attempts = 0;
        self.locked_out_until = None;
    }

    pub(super) fn lock(&mut self) {
        self.unlocked_until = None;
    }

    pub(super) fn check_rate_limit(&self) -> Result<(), u64> {
        if let Some(until) = self.locked_out_until {
            let now = std::time::Instant::now();
            if now < until {
                return Err(until.saturating_duration_since(now).as_secs().max(1));
            }
        }
        Ok(())
    }

    pub(super) fn record_failure(&mut self) {
        self.failed_attempts = self.failed_attempts.saturating_add(1);
        if self.failed_attempts >= HIDDEN_PIN_MAX_FAILURES {
            self.locked_out_until = Some(std::time::Instant::now() + HIDDEN_PIN_LOCKOUT_DURATION);
            self.failed_attempts = 0;
        }
    }
}

pub type LocalHttpServerFuture =
    std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send>>;
pub type LocalHttpServerStarter =
    Arc<dyn Fn(Arc<CoreEngine>, u16) -> LocalHttpServerFuture + Send + Sync>;

#[derive(Debug, Clone, Serialize)]
pub struct CoreStatus {
    pub app: &'static str,
    pub version: &'static str,
    pub logged_in: bool,
    pub uin: String,
    pub display_name: String,
    pub threads_in_db: usize,
}

type SettingsWriterFn = Arc<dyn Fn(&AppSettings, &Path) + Send + Sync>;

struct SettingsState {
    current: AppSettings,
    settings_path: PathBuf,
    pending_disk_write: Option<(AppSettings, PathBuf)>,
    writer_active: bool,
}

pub(super) struct SettingsOwner {
    state: Arc<StdMutex<SettingsState>>,
    flushed: Arc<tokio::sync::Notify>,
    persist_to_disk: bool,
    writer: SettingsWriterFn,
}

impl SettingsOwner {
    pub(super) fn new(initial: AppSettings, settings_path: PathBuf, persist_to_disk: bool) -> Self {
        Self::with_writer(
            initial,
            settings_path,
            persist_to_disk,
            Arc::new(|snapshot, path| snapshot.save(path)),
        )
    }

    pub(super) fn with_writer(
        initial: AppSettings,
        settings_path: PathBuf,
        persist_to_disk: bool,
        writer: SettingsWriterFn,
    ) -> Self {
        Self {
            state: Arc::new(StdMutex::new(SettingsState {
                current: initial,
                settings_path,
                pending_disk_write: None,
                writer_active: false,
            })),
            flushed: Arc::new(tokio::sync::Notify::new()),
            persist_to_disk,
            writer,
        }
    }

    pub(super) fn persists_to_disk(&self) -> bool {
        self.persist_to_disk
    }

    pub(super) fn snapshot(&self) -> AppSettings {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .current
            .clone()
    }

    pub(super) fn update_with(&self, f: impl FnOnce(&mut AppSettings)) -> AppSettings {
        let mut should_spawn = false;
        let snapshot = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            f(&mut guard.current);
            let snap = guard.current.clone();
            if self.persist_to_disk {
                guard.pending_disk_write = Some((snap.clone(), guard.settings_path.clone()));
                if !guard.writer_active {
                    guard.writer_active = true;
                    should_spawn = true;
                }
            }
            snap
        };
        if should_spawn {
            self.spawn_disk_writer();
        }
        snapshot
    }

    pub(super) fn update_if_changed(
        &self,
        f: impl FnOnce(&mut AppSettings) -> bool,
    ) -> Option<AppSettings> {
        let mut should_spawn = false;
        let snapshot = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if !f(&mut guard.current) {
                return None;
            }
            let snap = guard.current.clone();
            if self.persist_to_disk {
                guard.pending_disk_write = Some((snap.clone(), guard.settings_path.clone()));
                if !guard.writer_active {
                    guard.writer_active = true;
                    should_spawn = true;
                }
            }
            snap
        };
        if should_spawn {
            self.spawn_disk_writer();
        }
        Some(snapshot)
    }

    pub(super) fn switch_path(
        &self,
        next_path: PathBuf,
        fallback_global_path: &Path,
    ) -> AppSettings {
        let loaded = if self.persist_to_disk {
            if next_path.exists() {
                AppSettings::load(&next_path)
            } else {
                AppSettings::load(fallback_global_path)
            }
        } else {
            self.snapshot()
        };
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.settings_path = next_path;
        guard.current = loaded.clone();
        guard.pending_disk_write = None;
        loaded
    }

    fn spawn_disk_writer(&self) {
        let state = Arc::clone(&self.state);
        let flushed = Arc::clone(&self.flushed);
        let writer = Arc::clone(&self.writer);
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(Self::drain_disk_writes(state, flushed, writer));
        } else {
            std::thread::spawn(move || {
                Self::drain_disk_writes_blocking(state, flushed, writer);
            });
        }
    }

    async fn drain_disk_writes(
        state: Arc<StdMutex<SettingsState>>,
        flushed: Arc<tokio::sync::Notify>,
        writer: SettingsWriterFn,
    ) {
        loop {
            let Some((next, path_clone)) = ({
                let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
                match guard.pending_disk_write.take() {
                    Some(pair) => Some(pair),
                    None => {
                        guard.writer_active = false;
                        flushed.notify_waiters();
                        None
                    }
                }
            }) else {
                return;
            };
            let writer_clone = Arc::clone(&writer);
            if let Err(err) = tokio::task::spawn_blocking(move || {
                writer_clone(&next, &path_clone);
            })
            .await
            {
                alolite_common::logger::log_error(
                    "settings",
                    &format!("settings writer task failed: {err}"),
                );
            }
        }
    }

    fn drain_disk_writes_blocking(
        state: Arc<StdMutex<SettingsState>>,
        flushed: Arc<tokio::sync::Notify>,
        writer: SettingsWriterFn,
    ) {
        loop {
            let Some((next, path)) = ({
                let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
                match guard.pending_disk_write.take() {
                    Some(pair) => Some(pair),
                    None => {
                        guard.writer_active = false;
                        flushed.notify_waiters();
                        None
                    }
                }
            }) else {
                return;
            };
            writer(&next, &path);
        }
    }

    pub(super) async fn flush(&self) {
        loop {
            let notified = self.flushed.notified();
            {
                let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if guard.pending_disk_write.is_none() && !guard.writer_active {
                    return;
                }
            }
            notified.await;
        }
    }
}

pub struct CoreEngine {
    pub(super) paths: AppPaths,
    // Tier 4 sync lock: critical sections only read/write in-memory Session fields (never I/O),
    // and StdMutex makes holding a guard across `.await` a compile-time `!Send` error while
    // preserving `ZeroizeOnDrop` secret hygiene.
    pub(super) session: Arc<StdMutex<Session>>,
    pub(super) startup_session_loaded: tokio::sync::OnceCell<()>,
    pub(super) cursor_gate: Arc<Mutex<()>>,
    pub(super) poll_state: Arc<Mutex<PollState>>,
    pub(super) known_threads: Arc<StdMutex<Vec<(String, String, bool)>>>,
    pub(super) store: StoreHandle,
    pub(super) sink: Arc<dyn CoreEventSink>,
    pub(super) is_polling: Arc<AtomicBool>,
    pub(super) outbox_reconciling: Arc<AtomicBool>,
    pub(super) archived_syncing: Arc<AtomicBool>,
    pub(super) outbox_dirty: Arc<AtomicBool>,
    pub(super) is_offline: Arc<AtomicBool>,
    pub(super) ws_reconnect_gen: Arc<AtomicU64>,
    pub(super) poll_failures: Arc<AtomicU32>,
    pub(super) poll_paused_until: Arc<AtomicU64>,
    // Background polling and WS stay idle until the server accepts credentials so a dead zpw_sek never loops.
    pub(super) session_verified: Arc<AtomicBool>,
    // Drops overlapping password logins so a concurrent submit never invalidates the first token server-side.
    pub(super) login_in_flight: Arc<AtomicBool>,
    pub(super) background_loops_started: AtomicBool,
    pub(super) current_qr_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    // INV-9: isolated from CoreEngine::session mutex.
    pub(super) call_manager: Arc<CallManager>,
    pub(super) sync_state: Arc<SyncState>,
    pub(super) autoreply_rules: Arc<StdMutex<AutoReplyRuleSet>>,
    // Serializes disk writes to autoreply_rules.json across concurrent mutations.
    pub(super) autoreply_io_lock: Mutex<()>,
    // Bounded deduplication cache of incoming message keys already handled by local auto-reply;
    // prevents duplicate replies when WebSocket push and HTTP polling deliver the same message.
    autoreply_seen: StdMutex<background::AutoreplySeenCache>,
    // Short-critical-section cache of GIF category id -> name for search fallback when server returns 212.
    pub(super) gif_category_names: StdMutex<HashMap<u64, String>>,
    pub(super) contact_aliases: StdMutex<HashMap<String, String>>,
    // Short-critical-section LRU cache for scanURL verdicts (max 100 entries); never held across `.await`.
    pub(super) url_safety_cache: StdMutex<UrlSafetyCache>,
    pub(super) alias_sync_lock: Mutex<()>,
    pub(super) conversation_labels: StdMutex<ConversationLabelsSnapshot>,
    pub(super) label_sync_lock: Mutex<()>,
    // Short-critical-section cache of synced zBusiness server auto-reply rules; never held across `.await`.
    pub(super) server_autoreply_rules: StdMutex<ServerAutoReplySnapshot>,
    // Serializes server auto-reply CRUD mutations to prevent out-of-order snapshot updates.
    pub(super) server_autoreply_lock: Mutex<()>,
    pub(super) biz_account_cache: StdMutex<
        HashMap<
            String,
            (
                alolite_protocol::business::BizAccountProfile,
                std::time::Instant,
            ),
        >,
    >,
    // Short-critical-section mirror of SQLCipher-backed quick messages; never held across `.await`.
    pub(super) quick_messages: StdMutex<QuickMessagesSnapshot>,
    // Serializes quick message sync and CRUD mutations to prevent out-of-order SQLite/snapshot updates.
    pub(super) quick_message_lock: Mutex<()>,
    pub(super) quick_messages_syncing: AtomicBool,
    pub(super) settings: SettingsOwner,
    pub(super) hidden_pin_gate: StdMutex<HiddenPinGate>,
    pub(super) update_downloading: Arc<AtomicBool>,
    update_coordinator: StdMutex<maintenance::UpdateCoordinator>,
    pub(super) media_pipeline: Arc<alolite_services::media_pipeline::MediaDownloadPipeline>,
    rendered_media: Arc<media::RenderedMediaCoordinator>,
    lifecycle: lifecycle::EngineLifecycle,
    pub(super) local_http_server: Option<LocalHttpServerStarter>,
}

pub struct CoreEngineBuilder {
    session: Session,
    paths: AppPaths,
    sink: Arc<dyn CoreEventSink>,
    db_path: Option<String>,
    key_store: MasterKeyStore,
    call_audio_mode: CallAudioMode,
    ring_timeout: Duration,
    media_watchdog_timeout: Duration,
    echo_probe_timeout: Duration,
    persist_settings: bool,
    local_http_server: Option<LocalHttpServerStarter>,
}

impl CoreEngineBuilder {
    #[must_use]
    pub fn paths(mut self, paths: AppPaths) -> Self {
        self.session.set_paths(paths.clone());
        self.paths = paths;
        self
    }

    #[must_use]
    pub fn sink(mut self, sink: Arc<dyn CoreEventSink>) -> Self {
        self.sink = sink;
        self
    }

    #[must_use]
    pub fn db_path(mut self, db_path: impl Into<String>) -> Self {
        self.db_path = Some(db_path.into());
        self
    }

    #[must_use]
    pub fn key_store(mut self, key_store: MasterKeyStore) -> Self {
        self.key_store = key_store;
        self
    }

    #[must_use]
    pub fn call_audio_mode(mut self, mode: CallAudioMode) -> Self {
        self.call_audio_mode = mode;
        self
    }

    #[must_use]
    pub fn ring_timeout(mut self, timeout: Duration) -> Self {
        self.ring_timeout = timeout;
        self
    }

    #[must_use]
    pub fn media_watchdog_timeout(mut self, timeout: Duration) -> Self {
        self.media_watchdog_timeout = timeout;
        self
    }

    #[must_use]
    pub fn echo_probe_timeout(mut self, timeout: Duration) -> Self {
        self.echo_probe_timeout = timeout;
        self
    }

    #[must_use]
    pub fn persist_settings(mut self, persist: bool) -> Self {
        self.persist_settings = persist;
        self
    }

    #[must_use]
    pub fn local_http_server(mut self, starter: LocalHttpServerStarter) -> Self {
        self.local_http_server = Some(starter);
        self
    }

    pub fn build(self) -> Arc<CoreEngine> {
        let paths = self.paths;
        let uin = self
            .session
            .login
            .as_ref()
            .map(|l| l.uin.clone())
            .unwrap_or_default();
        let settings_path = paths.settings_file();
        let settings = if self.persist_settings {
            AppSettings::load(&settings_path)
        } else {
            AppSettings::default()
        };
        settings.apply_privacy_blockers(&self.session.privacy);
        let session_arc = Arc::new(StdMutex::new(self.session));
        let media_pipeline = Arc::new(
            alolite_services::media_pipeline::MediaDownloadPipeline::new(
                paths.media_cas_dir(),
                alolite_services::media_resources::ACTIVE_JOBS,
            ),
        );
        let store = StoreHandle::with_key_store(paths.clone(), self.db_path, uin, self.key_store);
        store.set_preserve_recalled(settings.preserve_recalled_messages);
        let signaling = Arc::new(SessionCallSignalingTransport::new(Arc::clone(&session_arc)));
        alolite_call_media::set_dfn_weights_cache_path(paths.dfn3_weights_file());
        let call_manager = Arc::new(
            CallManager::with_wiring(
                self.ring_timeout,
                self.media_watchdog_timeout,
                self.echo_probe_timeout,
                self.call_audio_mode,
                signaling,
                Some(store.clone()),
                Arc::clone(&self.sink),
            )
            .with_dump_dir(paths.data_dir()),
        );
        let autoreply_rules =
            AutoReplyRuleSet::from_rules(load_autoreply_rules(paths.autoreply_file()));
        Arc::new(CoreEngine {
            paths,
            session: session_arc,
            startup_session_loaded: tokio::sync::OnceCell::new(),
            cursor_gate: Arc::new(Mutex::new(())),
            poll_state: Arc::new(Mutex::new(PollState::default())),
            known_threads: Arc::new(StdMutex::new(Vec::new())),
            store,
            sink: self.sink,
            is_polling: Arc::new(AtomicBool::new(false)),
            outbox_reconciling: Arc::new(AtomicBool::new(false)),
            archived_syncing: Arc::new(AtomicBool::new(false)),
            outbox_dirty: Arc::new(AtomicBool::new(true)),
            is_offline: Arc::new(AtomicBool::new(false)),
            ws_reconnect_gen: Arc::new(AtomicU64::new(0)),
            poll_failures: Arc::new(AtomicU32::new(0)),
            poll_paused_until: Arc::new(AtomicU64::new(0)),
            session_verified: Arc::new(AtomicBool::new(false)),
            login_in_flight: Arc::new(AtomicBool::new(false)),
            background_loops_started: AtomicBool::new(false),
            current_qr_task: Mutex::new(None),
            call_manager,
            sync_state: Arc::new(SyncState::default()),
            autoreply_rules: Arc::new(StdMutex::new(autoreply_rules)),
            autoreply_io_lock: Mutex::new(()),
            autoreply_seen: StdMutex::new(background::AutoreplySeenCache::default()),
            gif_category_names: StdMutex::new(HashMap::new()),
            contact_aliases: StdMutex::new(HashMap::new()),
            url_safety_cache: StdMutex::new(UrlSafetyCache::new(SCAN_URL_CACHE_CAPACITY)),
            alias_sync_lock: Mutex::new(()),
            conversation_labels: StdMutex::new(ConversationLabelsSnapshot::default()),
            label_sync_lock: Mutex::new(()),
            server_autoreply_rules: StdMutex::new(ServerAutoReplySnapshot::default()),
            server_autoreply_lock: Mutex::new(()),
            biz_account_cache: StdMutex::new(HashMap::new()),
            quick_messages: StdMutex::new(QuickMessagesSnapshot::default()),
            quick_message_lock: Mutex::new(()),
            quick_messages_syncing: AtomicBool::new(false),
            settings: SettingsOwner::new(settings, settings_path, self.persist_settings),
            hidden_pin_gate: StdMutex::new(HiddenPinGate::default()),
            update_downloading: Arc::new(AtomicBool::new(false)),
            update_coordinator: StdMutex::new(maintenance::UpdateCoordinator::default()),
            media_pipeline,
            rendered_media: Arc::new(media::RenderedMediaCoordinator::new()),
            lifecycle: lifecycle::EngineLifecycle::new(),
            local_http_server: self.local_http_server,
        })
    }
}

impl CoreEngine {
    pub fn builder(session: Session) -> CoreEngineBuilder {
        let paths = session.paths().clone();
        CoreEngineBuilder {
            session,
            paths,
            sink: Arc::new(NoopEventSink),
            db_path: None,
            key_store: MasterKeyStore::default(),
            call_audio_mode: CallAudioMode::System,
            ring_timeout: call::DEFAULT_RING_TIMEOUT,
            media_watchdog_timeout: call::DEFAULT_MEDIA_WATCHDOG_TIMEOUT,
            echo_probe_timeout: call::DEFAULT_ECHO_PROBE_TIMEOUT,
            persist_settings: true,
            local_http_server: None,
        }
    }

    #[must_use]
    pub fn call_audio_mode(&self) -> CallAudioMode {
        self.call_manager.audio_mode()
    }

    #[must_use]
    pub fn background_loops_started(&self) -> bool {
        self.background_loops_started.load(Ordering::Acquire)
    }

    #[must_use]
    pub fn paths(&self) -> &AppPaths {
        &self.paths
    }

    pub fn is_hidden_pin_unlocked(&self) -> bool {
        let (_, _, _, epoch) = self.store.snapshot_location();
        self.hidden_pin_gate
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_unlocked(epoch)
    }

    pub fn lock_hidden_chat_pin(&self) {
        self.hidden_pin_gate
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .lock();
    }

    pub fn is_hidden_thread_locked(&self, thread_id: &str) -> bool {
        let settings = self.settings();
        if !settings.hidden_chat_pin_configured || !settings.hidden_chat_pin_enabled {
            return false;
        }
        if self.is_hidden_pin_unlocked() {
            return false;
        }
        let bare = thread_id.strip_prefix("g_").unwrap_or(thread_id);
        let prefixed = format!("g_{bare}");
        settings.hidden_threads.contains(thread_id)
            || settings.hidden_threads.contains(bare)
            || settings.hidden_threads.contains(&prefixed)
    }

    pub(super) fn switch_account_settings(&self, uin: &str) {
        self.lock_hidden_chat_pin();
        let paths = self.paths();
        let next_path = paths.account_settings_file(uin);
        let global_path = paths.settings_file();
        let loaded = self.settings.switch_path(next_path, &global_path);
        if let Ok(guard) = self.session.lock() {
            loaded.apply_privacy_blockers(&guard.privacy);
        }
        self.emit(CoreEvent::SettingsUpdated(loaded));
    }

    pub fn settings(&self) -> AppSettings {
        self.settings.snapshot()
    }

    pub(super) fn update_settings_with(&self, f: impl FnOnce(&mut AppSettings)) -> AppSettings {
        self.settings.update_with(f)
    }

    pub async fn flush_settings(&self) {
        self.settings.flush().await;
    }

    /// Cancels tracked background/account tasks, stops any active call, flushes pending settings,
    /// and checkpoints/drains SQLite pools within a bounded `timeout`.
    pub async fn shutdown(&self, timeout: Duration) {
        let deadline = tokio::time::Instant::now() + timeout;
        self.lifecycle.signal_shutdown();
        if let Ok(mut guard) = self.current_qr_task.try_lock() {
            if let Some(task) = guard.take() {
                task.abort();
            }
        }
        let lifecycle_budget = if timeout >= Duration::from_millis(100) {
            timeout / 2
        } else {
            timeout
        };
        self.lifecycle.shutdown(lifecycle_budget).await;

        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if !remaining.is_zero() {
            let call_budget = remaining.min(Duration::from_millis(150));
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort call teardown during bounded shutdown"
            )]
            let _ = tokio::time::timeout(call_budget, self.call_manager.end_call()).await;
        }

        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if !remaining.is_zero() {
            let settings_budget = remaining.min(Duration::from_millis(150));
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort settings flush during bounded shutdown"
            )]
            let _ = tokio::time::timeout(settings_budget, self.flush_settings()).await;
        }

        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if !remaining.is_zero() {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort SQLite pool shutdown within remaining budget"
            )]
            let _ = tokio::time::timeout(remaining, self.store.shutdown()).await;
        }
    }

    pub fn autoreply_rules(&self) -> Vec<AutoReplyRule> {
        self.autoreply_rules
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .rules()
            .to_vec()
    }

    async fn mutate_autoreply_rules<F>(&self, mutate: F) -> anyhow::Result<Vec<AutoReplyRule>>
    where
        F: FnOnce(&mut AutoReplyRuleSet) -> anyhow::Result<()>,
    {
        // Serialize disk writes so concurrent add/clear/save calls never drop updates or reuse IDs,
        // while keeping the sync `StdMutex` lock free of I/O and `.await`.
        let _io_guard = self.autoreply_io_lock.lock().await;
        let mut draft = self
            .autoreply_rules
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        mutate(&mut draft)?;
        let snapshot = draft.rules().to_vec();
        let to_save = snapshot.clone();
        let path = self.paths.autoreply_file();
        tokio::task::spawn_blocking(move || save_autoreply_rules(&path, &to_save)).await??;
        *self
            .autoreply_rules
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = draft;
        Ok(snapshot)
    }

    pub async fn save_autoreply_rules(&self, rules: Vec<AutoReplyRule>) -> anyhow::Result<()> {
        self.mutate_autoreply_rules(|set| {
            set.replace(rules);
            Ok(())
        })
        .await?;
        Ok(())
    }

    pub async fn add_autoreply_rule(
        &self,
        keyword: &str,
        reply_text: &str,
        match_mode: &str,
    ) -> anyhow::Result<Vec<AutoReplyRule>> {
        self.mutate_autoreply_rules(|set| {
            set.add(keyword, reply_text, match_mode)?;
            Ok(())
        })
        .await
    }

    /// Clears rules while keeping the monotonic ID sequence advancing.
    pub async fn clear_autoreply_rules(&self) -> anyhow::Result<Vec<AutoReplyRule>> {
        self.mutate_autoreply_rules(|set| {
            set.clear();
            Ok(())
        })
        .await
    }

    pub fn session_arc(&self) -> &Arc<StdMutex<Session>> {
        &self.session
    }

    pub(super) fn lock_session(&self) -> std::sync::MutexGuard<'_, Session> {
        self.session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn session_snapshot(&self) -> Session {
        self.lock_session().clone()
    }

    pub fn emit(&self, event: CoreEvent) {
        self.sink.emit(event);
    }

    pub fn is_session_verified(&self) -> bool {
        self.session_verified.load(Ordering::Relaxed)
    }

    pub(super) fn set_session_verified(&self, verified: bool) {
        self.session_verified.store(verified, Ordering::Relaxed);
    }

    pub fn set_known_threads(&self, threads: Vec<(String, String, bool)>) {
        if let Ok(mut g) = self.known_threads.lock() {
            *g = threads;
        }
    }

    pub(super) fn set_known_threads_from_threads(&self, threads: &[Thread]) {
        sync_pipeline::replace_known_threads(&self.known_threads, threads);
    }

    pub(super) fn known_threads_snapshot(&self) -> Vec<(String, String, bool)> {
        sync_pipeline::snapshot_known_threads(&self.known_threads)
    }

    pub(super) fn contact_aliases_snapshot(&self) -> HashMap<String, String> {
        self.contact_aliases
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub(super) fn replace_contact_aliases(&self, aliases: HashMap<String, String>) {
        if let Ok(mut g) = self.contact_aliases.lock() {
            *g = aliases;
        }
    }

    pub(super) fn clear_contact_aliases(&self) {
        if let Ok(mut g) = self.contact_aliases.lock() {
            g.clear();
        }
    }

    pub(super) fn conversation_labels_snapshot(&self) -> ConversationLabelsSnapshot {
        self.conversation_labels
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub(super) fn replace_conversation_labels(&self, snapshot: ConversationLabelsSnapshot) {
        if let Ok(mut g) = self.conversation_labels.lock() {
            *g = snapshot;
        }
    }

    pub(super) fn clear_conversation_labels(&self) {
        if let Ok(mut g) = self.conversation_labels.lock() {
            *g = ConversationLabelsSnapshot::default();
        }
    }

    pub(super) fn apply_cached_aliases_to_threads(&self, threads: &mut [Thread], send2me_id: &str) {
        let aliases = self.contact_aliases_snapshot();
        alolite_protocol::social::aliases::apply_contact_aliases_to_threads(
            threads, &aliases, send2me_id,
        );
    }

    pub async fn status(&self) -> CoreStatus {
        let (logged_in, uin, display_name) = {
            let s = self.lock_session();
            let logged = s.has_live_credentials() && !s.is_expired_marked();
            let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
            let dname = s
                .login
                .as_ref()
                .map(|l| l.display_name.clone())
                .unwrap_or_default();
            (logged, uin, dname)
        };
        let thread_count = self.store.thread_count_for(&uin).await;

        CoreStatus {
            app: "alolite",
            version: env!("CARGO_PKG_VERSION"),
            logged_in,
            uin,
            display_name,
            threads_in_db: thread_count,
        }
    }
}

pub(super) fn merge_thread_headers(
    list: &mut Vec<Thread>,
    incoming: Vec<Thread>,
    force_group: bool,
) {
    for item in incoming {
        if let Some(ex) = list.iter_mut().find(|t| {
            t.id == item.id
                || ((force_group || (t.is_group && item.is_group))
                    && alolite_protocol::wire::strip_group_prefix(&t.id)
                        == alolite_protocol::wire::strip_group_prefix(&item.id))
        }) {
            if !item.name.is_empty()
                && (!alolite_protocol::messaging::threads::is_generic_thread_name(&item.name)
                    || alolite_protocol::messaging::threads::is_generic_thread_name(&ex.name))
            {
                ex.name = item.name;
            }
            if alolite_protocol::messaging::threads::should_replace_avatar(
                ex.avatar.as_deref(),
                item.avatar.as_deref(),
            ) {
                ex.avatar = item.avatar;
            }
            if let Some(phone) = item.phone.filter(|p| !p.trim().is_empty()) {
                ex.phone = Some(phone);
            }
            ex.is_group = if force_group {
                true
            } else {
                ex.is_group || item.is_group
            };
        } else {
            list.push(item);
        }
    }
}

#[cfg(test)]
mod merge_headers_tests {
    use super::*;

    #[test]
    fn merge_thread_headers_preserves_and_updates_phone_from_incoming_friend() {
        let mut cached = vec![Thread {
            id: "u1".into(),
            name: "Anh Huy".into(),
            phone: None,
            ..Default::default()
        }];
        let friends = vec![Thread {
            id: "u1".into(),
            name: "Anh Huy".into(),
            phone: Some("0964362980".into()),
            ..Default::default()
        }];
        merge_thread_headers(&mut cached, friends, false);
        assert_eq!(cached[0].phone.as_deref(), Some("0964362980"));
    }
}
