//! Core application engine owning the single live [`Session`], WebSocket/poll loops,
//! SQLite persistence, and image/sticker decoding independent of any GUI framework.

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
use crate::common::data_dir::AppPaths;
use crate::core::settings::AppSettings;
use crate::protocol::messaging::polling::PollState;
use crate::protocol::messaging::Thread;
use crate::protocol::session::Session;
use crate::protocol::sync::SyncState;
use crate::services::call_media::engine::CallAudioMode;
use call::SessionCallSignalingTransport;
use store_handle::StoreHandle;

mod auth;
mod background;
pub mod call;
mod dispatch;
mod maintenance;
mod media;
mod messaging;
mod social;
mod store_handle;
mod sync_pipeline;
mod threads;

pub use call::{CallManager, CallSnapshot};

#[cfg(test)]
mod tests;

/// Summary returned by [`CoreEngine::status`].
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
    pending_disk_write: Option<AppSettings>,
    writer_active: bool,
}

/// Single serialized owner for [`AppSettings`] mutations and non-blocking `app_settings.json` persistence.
pub(super) struct SettingsOwner {
    state: Arc<StdMutex<SettingsState>>,
    flushed: Arc<tokio::sync::Notify>,
    settings_path: PathBuf,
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
                pending_disk_write: None,
                writer_active: false,
            })),
            flushed: Arc::new(tokio::sync::Notify::new()),
            settings_path,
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
                guard.pending_disk_write = Some(snap.clone());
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
                guard.pending_disk_write = Some(snap.clone());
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

    fn spawn_disk_writer(&self) {
        let state = Arc::clone(&self.state);
        let flushed = Arc::clone(&self.flushed);
        let path = self.settings_path.clone();
        let writer = Arc::clone(&self.writer);
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(Self::drain_disk_writes(state, flushed, path, writer));
        } else {
            std::thread::spawn(move || {
                Self::drain_disk_writes_blocking(state, flushed, path, writer);
            });
        }
    }

    async fn drain_disk_writes(
        state: Arc<StdMutex<SettingsState>>,
        flushed: Arc<tokio::sync::Notify>,
        path: PathBuf,
        writer: SettingsWriterFn,
    ) {
        loop {
            let next = {
                let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
                match guard.pending_disk_write.take() {
                    Some(s) => s,
                    None => {
                        guard.writer_active = false;
                        flushed.notify_waiters();
                        return;
                    }
                }
            };
            let path_clone = path.clone();
            let writer_clone = Arc::clone(&writer);
            let _ = tokio::task::spawn_blocking(move || {
                writer_clone(&next, &path_clone);
            })
            .await;
        }
    }

    fn drain_disk_writes_blocking(
        state: Arc<StdMutex<SettingsState>>,
        flushed: Arc<tokio::sync::Notify>,
        path: PathBuf,
        writer: SettingsWriterFn,
    ) {
        loop {
            let next = {
                let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
                match guard.pending_disk_write.take() {
                    Some(s) => s,
                    None => {
                        guard.writer_active = false;
                        flushed.notify_waiters();
                        return;
                    }
                }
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

/// UI-independent runtime owning the active Zalo session, polling/WebSocket sync, and SQLite access.
pub struct CoreEngine {
    pub(super) paths: AppPaths,
    pub(super) session: Arc<Mutex<Session>>,
    pub(super) startup_session_loaded: tokio::sync::OnceCell<()>,
    pub(super) poll_state: Arc<Mutex<PollState>>,
    pub(super) known_threads: Arc<StdMutex<Vec<(String, String, bool)>>>,
    pub(super) store: StoreHandle,
    pub(super) sink: Arc<dyn CoreEventSink>,
    pub(super) is_polling: Arc<AtomicBool>,
    pub(super) poll_failures: Arc<AtomicU32>,
    /// Epoch seconds before which background polling stays paused after repeated failures.
    pub(super) poll_paused_until: Arc<AtomicU64>,
    /// Set once the server accepted the current credentials; background polling stays idle
    /// until then so a restored-but-dead `zpw_sek` never produces long-poll traffic.
    pub(super) session_verified: Arc<AtomicBool>,
    /// Set while a password login is running; a concurrent submit is dropped instead of
    /// minting a second session that invalidates the first.
    pub(super) login_in_flight: Arc<AtomicBool>,
    pub(super) current_qr_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// Coordinates the single 1-1 ZRTC call outside `CoreEngine::session` mutex (`INV-9`).
    pub(super) call_manager: Arc<CallManager>,
    /// Per-engine synchronization flags, temp key, status note, and ephemeral RSA keys.
    pub(super) sync_state: Arc<SyncState>,
    /// Cached auto-reply rules and monotonic ID allocator loaded at startup and updated on save.
    pub(super) autoreply_rules: Arc<StdMutex<AutoReplyRuleSet>>,
    /// Serializes disk writes to `autoreply_rules.json` so concurrent mutations never race.
    pub(super) autoreply_io_lock: Mutex<()>,
    /// Serialized owner for application settings and `app_settings.json` persistence (`INV-3`).
    pub(super) settings: SettingsOwner,
}

/// Fluent builder for constructing a [`CoreEngine`] with explicit [`AppPaths`],
/// [`CallAudioMode`], SQLite override, event sink, and call timeouts.
pub struct CoreEngineBuilder {
    session: Session,
    paths: AppPaths,
    sink: Arc<dyn CoreEventSink>,
    db_path: Option<String>,
    call_audio_mode: CallAudioMode,
    ring_timeout: Duration,
    media_watchdog_timeout: Duration,
    echo_probe_timeout: Duration,
    persist_settings: bool,
}

impl CoreEngineBuilder {
    /// Override the [`AppPaths`] used for SQLite, settings, auto-reply rules, and call dumps.
    #[must_use]
    pub fn paths(mut self, paths: AppPaths) -> Self {
        self.session.set_paths(paths.clone());
        self.paths = paths;
        self
    }

    /// Attach an event sink receiving [`CoreEvent`] notifications (default: [`NoopEventSink`]).
    #[must_use]
    pub fn sink(mut self, sink: Arc<dyn CoreEventSink>) -> Self {
        self.sink = sink;
        self
    }

    /// Pin the engine to an explicit SQLite path or `:memory:` instead of `accounts/<uin>_history.db`.
    #[must_use]
    pub fn db_path(mut self, db_path: impl Into<String>) -> Self {
        self.db_path = Some(db_path.into());
        self
    }

    /// Select the audio device backend mode (`System` for desktop, `Null` for headless/tests).
    #[must_use]
    pub fn call_audio_mode(mut self, mode: CallAudioMode) -> Self {
        self.call_audio_mode = mode;
        self
    }

    /// Override the incoming/outgoing call ring timeout.
    #[must_use]
    pub fn ring_timeout(mut self, timeout: Duration) -> Self {
        self.ring_timeout = timeout;
        self
    }

    /// Override the active-call media watchdog timeout.
    #[must_use]
    pub fn media_watchdog_timeout(mut self, timeout: Duration) -> Self {
        self.media_watchdog_timeout = timeout;
        self
    }

    /// Override the ZRTP echo probe timeout.
    #[must_use]
    pub fn echo_probe_timeout(mut self, timeout: Duration) -> Self {
        self.echo_probe_timeout = timeout;
        self
    }

    /// Control whether `AppSettings` are loaded from and saved to disk (default: `true`).
    #[must_use]
    pub fn persist_settings(mut self, persist: bool) -> Self {
        self.persist_settings = persist;
        self
    }

    /// Construct the configured [`CoreEngine`].
    pub fn build(self) -> Arc<CoreEngine> {
        let paths = self.paths;
        let uin = self
            .session
            .login
            .as_ref()
            .map(|l| l.uin.clone())
            .unwrap_or_default();
        let session_arc = Arc::new(Mutex::new(self.session));
        let store = StoreHandle::new(paths.clone(), self.db_path, uin);
        let signaling = Arc::new(SessionCallSignalingTransport::new(Arc::clone(&session_arc)));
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
        let settings_path = paths.settings_file();
        let settings = if self.persist_settings {
            AppSettings::load(&settings_path)
        } else {
            AppSettings::default()
        };
        Arc::new(CoreEngine {
            paths,
            session: session_arc,
            startup_session_loaded: tokio::sync::OnceCell::new(),
            poll_state: Arc::new(Mutex::new(PollState::default())),
            known_threads: Arc::new(StdMutex::new(Vec::new())),
            store,
            sink: self.sink,
            is_polling: Arc::new(AtomicBool::new(false)),
            poll_failures: Arc::new(AtomicU32::new(0)),
            poll_paused_until: Arc::new(AtomicU64::new(0)),
            session_verified: Arc::new(AtomicBool::new(false)),
            login_in_flight: Arc::new(AtomicBool::new(false)),
            current_qr_task: Mutex::new(None),
            call_manager,
            sync_state: Arc::new(SyncState::default()),
            autoreply_rules: Arc::new(StdMutex::new(autoreply_rules)),
            autoreply_io_lock: Mutex::new(()),
            settings: SettingsOwner::new(settings, settings_path, self.persist_settings),
        })
    }
}

impl CoreEngine {
    /// Start building a [`CoreEngine`] bound to `session`.
    pub fn builder(session: Session) -> CoreEngineBuilder {
        let paths = session.paths().clone();
        CoreEngineBuilder {
            session,
            paths,
            sink: Arc::new(NoopEventSink),
            db_path: None,
            call_audio_mode: CallAudioMode::System,
            ring_timeout: call::DEFAULT_RING_TIMEOUT,
            media_watchdog_timeout: call::DEFAULT_MEDIA_WATCHDOG_TIMEOUT,
            echo_probe_timeout: call::DEFAULT_ECHO_PROBE_TIMEOUT,
            persist_settings: true,
        }
    }

    /// Return the configured [`CallAudioMode`] for 1-1 ZRTC calls.
    #[must_use]
    pub fn call_audio_mode(&self) -> CallAudioMode {
        self.call_manager.audio_mode()
    }

    /// Return the immutable [`AppPaths`] bound to this engine.
    #[must_use]
    pub fn paths(&self) -> &AppPaths {
        &self.paths
    }

    /// Return a snapshot of the current [`AppSettings`].
    pub fn settings(&self) -> AppSettings {
        self.settings.snapshot()
    }

    pub(super) fn update_settings_with(&self, f: impl FnOnce(&mut AppSettings)) -> AppSettings {
        self.settings.update_with(f)
    }

    /// Wait until all queued background `app_settings.json` writes have flushed to disk.
    pub async fn flush_settings(&self) {
        self.settings.flush().await;
    }

    /// Return the cached auto-reply rule list.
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

    /// Persist and replace the cached auto-reply rule list without blocking the Tokio worker (`INV-3`).
    ///
    /// # Errors
    /// Returns an error if writing `autoreply_rules.json` fails.
    pub async fn save_autoreply_rules(&self, rules: Vec<AutoReplyRule>) -> anyhow::Result<()> {
        self.mutate_autoreply_rules(|set| {
            set.replace(rules);
            Ok(())
        })
        .await?;
        Ok(())
    }

    /// Append a new auto-reply rule with a monotonic `rule_<n>` ID and persist to disk (`INV-3`).
    ///
    /// # Errors
    /// Returns an error when `keyword`/`reply_text` is empty or persisting to disk fails.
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

    /// Remove all auto-reply rules while keeping the monotonic ID sequence advancing (`INV-3`).
    ///
    /// # Errors
    /// Returns an error if persisting the cleared list to disk fails.
    pub async fn clear_autoreply_rules(&self) -> anyhow::Result<Vec<AutoReplyRule>> {
        self.mutate_autoreply_rules(|set| {
            set.clear();
            Ok(())
        })
        .await
    }

    /// Access the shared [`Session`] mutex.
    pub fn session_arc(&self) -> &Arc<Mutex<Session>> {
        &self.session
    }

    /// Emit an event directly to the attached UI sink.
    pub fn emit(&self, event: CoreEvent) {
        self.sink.emit(event);
    }

    /// Whether the server accepted the current credentials during this run.
    pub fn is_session_verified(&self) -> bool {
        self.session_verified.load(Ordering::Relaxed)
    }

    pub(super) fn set_session_verified(&self, verified: bool) {
        self.session_verified.store(verified, Ordering::Relaxed);
    }

    /// Publish the current known `(id, name, is_group)` threads to background polling.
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

    /// Return current session status and stored thread count.
    pub async fn status(&self) -> CoreStatus {
        let (logged_in, uin, display_name) = {
            let s = self.session.lock().await;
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
                    && crate::protocol::wire::strip_group_prefix(&t.id)
                        == crate::protocol::wire::strip_group_prefix(&item.id))
        }) {
            if !item.name.is_empty()
                && (!crate::protocol::messaging::threads::is_generic_thread_name(&item.name)
                    || crate::protocol::messaging::threads::is_generic_thread_name(&ex.name))
            {
                ex.name = item.name;
            }
            if crate::protocol::messaging::threads::should_replace_avatar(
                ex.avatar.as_deref(),
                item.avatar.as_deref(),
            ) {
                ex.avatar = item.avatar;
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
