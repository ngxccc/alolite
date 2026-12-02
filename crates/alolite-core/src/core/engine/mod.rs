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

use super::autoreply::{load_autoreply_rules, save_autoreply_rules, AutoReplyRule};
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
        snapshot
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
    /// Cached auto-reply rules loaded at engine startup and updated on save.
    pub(super) autoreply_rules: Arc<StdMutex<Vec<AutoReplyRule>>>,
    /// Serialized owner for application settings and `app_settings.json` persistence (`INV-3`).
    pub(super) settings: SettingsOwner,
}

impl CoreEngine {
    /// Create a UI-agnostic engine resolving per-account SQLite paths dynamically (`accounts/<uin>_history.db`).
    pub fn new(session: Session, sink: Arc<dyn CoreEventSink>) -> Arc<Self> {
        let paths = session.paths().clone();
        let uin = session
            .login
            .as_ref()
            .map(|l| l.uin.clone())
            .unwrap_or_default();
        let session_arc = Arc::new(Mutex::new(session));
        let store = StoreHandle::new(paths.clone(), None, uin);
        let signaling = Arc::new(SessionCallSignalingTransport::new(Arc::clone(&session_arc)));
        let call_manager = Arc::new(
            CallManager::with_wiring(
                call::DEFAULT_RING_TIMEOUT,
                call::DEFAULT_MEDIA_WATCHDOG_TIMEOUT,
                call::DEFAULT_ECHO_PROBE_TIMEOUT,
                CallAudioMode::System,
                signaling,
                Some(store.clone()),
                Arc::clone(&sink),
            )
            .with_dump_dir(paths.data_dir()),
        );
        let autoreply_rules = load_autoreply_rules(paths.autoreply_file());
        let settings = AppSettings::load(paths.settings_file());
        let settings_path = paths.settings_file();
        Arc::new(Self {
            paths,
            session: session_arc,
            startup_session_loaded: tokio::sync::OnceCell::new(),
            poll_state: Arc::new(Mutex::new(PollState::default())),
            known_threads: Arc::new(StdMutex::new(Vec::new())),
            store,
            sink,
            is_polling: Arc::new(AtomicBool::new(false)),
            poll_failures: Arc::new(AtomicU32::new(0)),
            poll_paused_until: Arc::new(AtomicU64::new(0)),
            session_verified: Arc::new(AtomicBool::new(false)),
            login_in_flight: Arc::new(AtomicBool::new(false)),
            current_qr_task: Mutex::new(None),
            call_manager,
            sync_state: Arc::new(SyncState::default()),
            autoreply_rules: Arc::new(StdMutex::new(autoreply_rules)),
            settings: SettingsOwner::new(settings, settings_path, true),
        })
    }

    /// Create an engine pinned to an explicit SQLite file path (used by `--mcp` and tests).
    pub fn with_db_path(
        session: Session,
        db_path: impl Into<String>,
        sink: Arc<dyn CoreEventSink>,
    ) -> Arc<Self> {
        Self::with_call_timeouts(
            session,
            db_path,
            sink,
            call::DEFAULT_RING_TIMEOUT,
            call::DEFAULT_MEDIA_WATCHDOG_TIMEOUT,
            call::DEFAULT_ECHO_PROBE_TIMEOUT,
        )
    }

    /// Create an engine pinned to an explicit SQLite file path and custom call timeouts (for tests).
    pub fn with_call_timeouts(
        session: Session,
        db_path: impl Into<String>,
        sink: Arc<dyn CoreEventSink>,
        ring_timeout: Duration,
        media_watchdog_timeout: Duration,
        echo_probe_timeout: Duration,
    ) -> Arc<Self> {
        let paths = session.paths().clone();
        let uin = session
            .login
            .as_ref()
            .map(|l| l.uin.clone())
            .unwrap_or_default();
        let session_arc = Arc::new(Mutex::new(session));
        let store = StoreHandle::new(paths.clone(), Some(db_path.into()), uin);
        let signaling = Arc::new(SessionCallSignalingTransport::new(Arc::clone(&session_arc)));
        let call_manager = Arc::new(
            CallManager::with_wiring(
                ring_timeout,
                media_watchdog_timeout,
                echo_probe_timeout,
                CallAudioMode::Null,
                signaling,
                Some(store.clone()),
                Arc::clone(&sink),
            )
            .with_dump_dir(paths.data_dir()),
        );
        let autoreply_rules = load_autoreply_rules(paths.autoreply_file());
        let settings_path = paths.settings_file();
        Arc::new(Self {
            paths,
            session: session_arc,
            startup_session_loaded: tokio::sync::OnceCell::new(),
            poll_state: Arc::new(Mutex::new(PollState::default())),
            known_threads: Arc::new(StdMutex::new(Vec::new())),
            store,
            sink,
            is_polling: Arc::new(AtomicBool::new(false)),
            poll_failures: Arc::new(AtomicU32::new(0)),
            poll_paused_until: Arc::new(AtomicU64::new(0)),
            session_verified: Arc::new(AtomicBool::new(false)),
            login_in_flight: Arc::new(AtomicBool::new(false)),
            current_qr_task: Mutex::new(None),
            call_manager,
            sync_state: Arc::new(SyncState::default()),
            autoreply_rules: Arc::new(StdMutex::new(autoreply_rules)),
            settings: SettingsOwner::new(AppSettings::default(), settings_path, false),
        })
    }

    /// Create an engine for headless CLI/MCP usage with a no-op UI sink.
    pub fn headless(session: Session, db_path: impl Into<String>) -> Arc<Self> {
        Self::with_db_path(session, db_path, Arc::new(NoopEventSink))
    }

    /// Create an engine for headless CLI/MCP usage backed by the default per-account `Store` path.
    pub fn headless_default(session: Session) -> Arc<Self> {
        Self::new(session, Arc::new(NoopEventSink))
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
            .clone()
    }

    /// Persist and update the cached auto-reply rule list without blocking the Tokio worker (`INV-3`).
    pub async fn save_autoreply_rules(&self, rules: Vec<AutoReplyRule>) -> anyhow::Result<()> {
        let to_save = rules.clone();
        let path = self.paths.autoreply_file();
        tokio::task::spawn_blocking(move || save_autoreply_rules(&path, &to_save)).await??;
        *self
            .autoreply_rules
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = rules;
        Ok(())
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
