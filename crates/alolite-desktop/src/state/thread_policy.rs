//! Shared per-thread mute, hidden, and metadata policy state for desktop UI controllers
//! (`UnreadBadgeTracker` and `DesktopNotificationTracker`).
//!
//! Designed as a value-type state machine embedded independently inside each tracker so
//! every tracker stays standalone, lock-free, and unit-testable with single-apply semantics
//! per event (no shared `Arc<Mutex<...>>` double-mutation across controllers).

use std::collections::{HashMap, HashSet};

use alolite_core::clock;
use alolite_core::core::events::CoreEvent;
use alolite_core::core::settings::AppSettings;
use alolite_core::protocol::messaging::Thread;

/// Cached per-thread policy metadata (display name, group flag, mute/hidden state).
#[derive(Debug, Clone, Default)]
pub struct ThreadPolicyMeta {
    pub name: String,
    pub avatar: Option<String>,
    pub unread_muted: bool,
    pub unread_muted_until: Option<i64>,
    pub settings_fresh: bool,
    pub presentation_muted: bool,
    pub presentation_hidden: bool,
}

impl ThreadPolicyMeta {
    pub fn from_thread(thread: &Thread) -> Self {
        Self {
            name: thread.name.clone(),
            avatar: thread.avatar.clone(),
            unread_muted: thread.unread.muted,
            unread_muted_until: thread.unread.muted_until,
            settings_fresh: thread.unread.settings_fresh,
            presentation_muted: thread.presentation.muted,
            presentation_hidden: thread.presentation.hidden,
        }
    }

    pub fn merge_thread(&mut self, incoming: &Thread) {
        if !incoming.name.trim().is_empty() {
            self.name = incoming.name.clone();
        }
        if incoming
            .avatar
            .as_deref()
            .is_some_and(|url| !url.trim().is_empty())
        {
            self.avatar = incoming.avatar.clone();
        }
        if incoming.unread.settings_fresh {
            self.unread_muted = incoming.unread.muted;
            self.unread_muted_until = incoming.unread.muted_until;
            self.settings_fresh = true;
            self.presentation_muted = incoming.presentation.muted;
            self.presentation_hidden = incoming.presentation.hidden;
        } else {
            if incoming.unread.muted {
                self.unread_muted = true;
                self.unread_muted_until = incoming.unread.muted_until;
            }
            if incoming.presentation.muted {
                self.presentation_muted = true;
            }
            if incoming.presentation.hidden {
                self.presentation_hidden = true;
            }
        }
    }

    pub fn is_muted_at(&self, settings_muted_until: Option<i64>, now_unix: i64) -> bool {
        if let Some(until) = settings_muted_until {
            return until == -1 || until > now_unix;
        }
        if self.unread_muted {
            return self.unread_muted_until.is_none_or(|until| until > now_unix);
        }
        if self.settings_fresh {
            return false;
        }
        self.presentation_muted
    }
}

/// Owns `muted_threads`, `hidden_threads`, and per-thread policy metadata across `CoreEvent`s.
#[derive(Debug, Clone, Default)]
pub struct ThreadPolicyState {
    muted_threads: HashMap<String, i64>,
    hidden_threads: HashSet<String>,
    threads: HashMap<String, ThreadPolicyMeta>,
}

impl ThreadPolicyState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Merges a bootstrap snapshot without discarding earlier live events, then reconciles settings.
    pub fn seed_from_snapshot(&mut self, threads: &[Thread], settings: &AppSettings) {
        self.seed_from_snapshot_at(threads, settings, clock::unix_now());
    }

    /// Deterministic variant of [`Self::seed_from_snapshot`] at a specific unix timestamp.
    pub fn seed_from_snapshot_at(
        &mut self,
        threads: &[Thread],
        settings: &AppSettings,
        now_unix: i64,
    ) {
        for thread in threads {
            self.upsert_thread(thread);
        }
        self.apply_settings_at(settings, now_unix);
    }

    /// Applies updated `AppSettings` (muted & hidden thread sets) and reconciles cached flags.
    #[allow(
        dead_code,
        reason = "public state API for standalone callers and unit tests"
    )]
    pub fn apply_settings(&mut self, settings: &AppSettings) {
        self.apply_settings_at(settings, clock::unix_now());
    }

    /// Deterministic variant of [`Self::apply_settings`] at a specific unix timestamp.
    pub fn apply_settings_at(&mut self, settings: &AppSettings, now_unix: i64) {
        self.muted_threads.clone_from(&settings.muted_threads);
        let prev_hidden =
            std::mem::replace(&mut self.hidden_threads, settings.hidden_threads.clone());
        for (id, meta) in &mut self.threads {
            if self.hidden_threads.contains(id) {
                meta.presentation_hidden = true;
            } else if prev_hidden.contains(id) {
                meta.presentation_hidden = false;
            }
            reconcile_meta_mute(meta, self.muted_threads.get(id).copied(), now_unix);
        }
    }

    /// Applies a `CoreEvent` to policy state using the current wall-clock unix timestamp.
    /// Returns `true` when mute/hidden/thread metadata may have changed.
    #[allow(
        dead_code,
        reason = "public state API for standalone callers and unit tests"
    )]
    pub fn apply_event(&mut self, event: &CoreEvent) -> bool {
        self.apply_event_at(event, clock::unix_now())
    }

    /// Deterministic variant of [`Self::apply_event`] at a specific unix timestamp.
    /// Returns `true` when mute/hidden/thread metadata may have changed.
    pub fn apply_event_at(&mut self, event: &CoreEvent, now_unix: i64) -> bool {
        match event {
            CoreEvent::ThreadsUpdated(threads)
            | CoreEvent::PhoneSyncFinished { threads, .. }
            | CoreEvent::WsMessagesReceived(threads) => {
                for thread in threads {
                    self.upsert_thread(thread);
                }
                true
            }
            CoreEvent::AccountSwitched { threads, .. } => {
                self.clear();
                for thread in threads {
                    self.threads
                        .insert(thread.id.clone(), ThreadPolicyMeta::from_thread(thread));
                }
                true
            }
            CoreEvent::ThreadDeleted { thread_id, aliases } => {
                self.threads.remove(thread_id);
                for alias in aliases {
                    self.threads.remove(alias);
                }
                true
            }
            CoreEvent::SettingsUpdated(settings) => {
                self.apply_settings_at(settings, now_unix);
                true
            }
            CoreEvent::MuteSnapshotSynced(map) => {
                self.muted_threads.clone_from(map);
                for (id, meta) in &mut self.threads {
                    reconcile_meta_mute(meta, self.muted_threads.get(id).copied(), now_unix);
                }
                true
            }
            CoreEvent::MuteEventsReceived(events) => {
                for ev in events {
                    let active = ev.muted && ev.muted_until.is_none_or(|until| until > now_unix);
                    if active {
                        let until = ev.muted_until.unwrap_or(-1);
                        self.muted_threads.insert(ev.thread_id.clone(), until);
                    } else {
                        self.muted_threads.remove(&ev.thread_id);
                    }
                    if let Some(meta) = self.threads.get_mut(&ev.thread_id) {
                        meta.unread_muted = active;
                        meta.unread_muted_until = if active { ev.muted_until } else { None };
                        meta.settings_fresh = true;
                        meta.presentation_muted = active;
                    }
                }
                true
            }
            CoreEvent::LoggedOut | CoreEvent::LocalDataWiped | CoreEvent::SessionExpired(_) => {
                self.clear();
                true
            }
            _ => false,
        }
    }

    pub fn upsert_thread(&mut self, thread: &Thread) {
        self.threads
            .entry(thread.id.clone())
            .and_modify(|meta| meta.merge_thread(thread))
            .or_insert_with(|| ThreadPolicyMeta::from_thread(thread));
    }

    pub fn clear(&mut self) {
        self.threads.clear();
        self.muted_threads.clear();
        self.hidden_threads.clear();
    }

    /// Returns `true` when `thread_id` is hidden via settings or cached thread presentation.
    pub fn is_hidden(&self, thread_id: &str) -> bool {
        if !thread_id.is_empty() && self.hidden_threads.contains(thread_id) {
            return true;
        }
        self.threads
            .get(thread_id)
            .is_some_and(|meta| meta.presentation_hidden)
    }

    /// Returns `true` when `thread_id` is muted at `now_unix` (seconds).
    pub fn is_muted_at(&self, thread_id: &str, now_unix: i64) -> bool {
        let settings_muted_until = self.muted_threads.get(thread_id).copied();
        if let Some(meta) = self.threads.get(thread_id) {
            meta.is_muted_at(settings_muted_until, now_unix)
        } else {
            settings_muted_until.is_some_and(|until| until == -1 || until > now_unix)
        }
    }

    /// Returns the earliest future temporary mute expiry timestamp (unix seconds) for `thread_id`.
    pub fn next_mute_expiry_for(&self, thread_id: &str, now_unix: i64) -> Option<i64> {
        let mut earliest: Option<i64> = None;
        let candidates = [
            self.muted_threads.get(thread_id).copied(),
            self.threads
                .get(thread_id)
                .and_then(|meta| meta.unread_muted_until),
        ];
        for until in candidates.into_iter().flatten() {
            if until > now_unix {
                earliest = Some(earliest.map_or(until, |cur| cur.min(until)));
            }
        }
        earliest
    }

    /// Returns the cached display name for `thread_id`, if known.
    pub fn thread_name(&self, thread_id: &str) -> Option<&str> {
        self.threads.get(thread_id).map(|meta| meta.name.as_str())
    }

    /// Returns the cached avatar URL for `thread_id`, if known.
    pub fn thread_avatar(&self, thread_id: &str) -> Option<&str> {
        self.threads
            .get(thread_id)
            .and_then(|meta| meta.avatar.as_deref())
    }
}

fn reconcile_meta_mute(
    meta: &mut ThreadPolicyMeta,
    settings_muted_until: Option<i64>,
    now_unix: i64,
) {
    if let Some(until) = settings_muted_until {
        let active = until == -1 || until > now_unix;
        meta.unread_muted = active;
        meta.unread_muted_until = if until > 0 { Some(until) } else { None };
        meta.settings_fresh = true;
        meta.presentation_muted = active;
    } else {
        meta.unread_muted = false;
        meta.unread_muted_until = None;
        meta.settings_fresh = true;
        meta.presentation_muted = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alolite_core::protocol::messaging::unread::MuteControlEvent;

    fn make_thread(id: &str, name: &str) -> Thread {
        Thread {
            id: id.to_string(),
            name: name.to_string(),
            ..Thread::default()
        }
    }

    #[test]
    fn tracks_permanent_temporary_and_expired_mutes_and_hidden_threads() {
        let mut policy = ThreadPolicyState::new();
        let mut settings = AppSettings::default();
        settings.muted_threads.insert("perm".into(), -1);
        settings.muted_threads.insert("temp".into(), 2_000);
        settings.muted_threads.insert("expired".into(), 500);
        settings.hidden_threads.insert("hidden_settings".into());

        let mut pres_hidden = make_thread("hidden_pres", "Hidden Pres");
        pres_hidden.presentation.hidden = true;

        policy.seed_from_snapshot_at(
            &[
                make_thread("perm", "Perm"),
                make_thread("temp", "Temp"),
                make_thread("expired", "Expired"),
                make_thread("hidden_settings", "Hidden Settings"),
                pres_hidden,
            ],
            &settings,
            1_000,
        );

        assert!(policy.is_muted_at("perm", 1_000));
        assert!(policy.is_muted_at("temp", 1_000));
        assert!(!policy.is_muted_at("temp", 2_000));
        assert!(!policy.is_muted_at("expired", 1_000));
        assert_eq!(policy.next_mute_expiry_for("temp", 1_000), Some(2_000));
        assert_eq!(policy.next_mute_expiry_for("temp", 2_000), None);
        assert_eq!(policy.next_mute_expiry_for("perm", 1_000), None);

        assert!(policy.is_hidden("hidden_settings"));
        assert!(policy.is_hidden("hidden_pres"));
        assert!(!policy.is_hidden("perm"));
    }

    #[test]
    fn mute_events_and_settings_update_reconcile_cached_flags() {
        let mut policy = ThreadPolicyState::new();
        let mut settings = AppSettings::default();
        settings.hidden_threads.insert("t1".into());
        policy.seed_from_snapshot_at(&[make_thread("t1", "Alpha")], &settings, 1_000);
        assert!(policy.is_hidden("t1"));
        assert!(!policy.is_muted_at("t1", 1_000));

        // Unhide via SettingsUpdated clears cached presentation_hidden.
        assert!(policy.apply_event_at(&CoreEvent::SettingsUpdated(AppSettings::default()), 1_001));
        assert!(!policy.is_hidden("t1"));

        // Dynamic WS MuteEventsReceived mutes and unmutes immediately.
        assert!(policy.apply_event_at(
            &CoreEvent::MuteEventsReceived(vec![MuteControlEvent {
                thread_id: "t1".into(),
                is_group: false,
                muted: true,
                muted_until: Some(3_000),
                settings_until: Some(3_000),
            }]),
            1_002,
        ));
        assert!(policy.is_muted_at("t1", 1_002));
        assert_eq!(policy.next_mute_expiry_for("t1", 1_002), Some(3_000));

        assert!(policy.apply_event_at(
            &CoreEvent::MuteEventsReceived(vec![MuteControlEvent {
                thread_id: "t1".into(),
                is_group: false,
                muted: false,
                muted_until: None,
                settings_until: None,
            }]),
            1_003,
        ));
        assert!(!policy.is_muted_at("t1", 1_003));
        assert_eq!(policy.next_mute_expiry_for("t1", 1_003), None);
    }

    #[test]
    fn account_switch_and_logout_clear_stale_policy_and_preserve_nonempty_names() {
        let mut policy = ThreadPolicyState::new();
        let mut settings = AppSettings::default();
        settings.muted_threads.insert("shared".into(), -1);
        settings.hidden_threads.insert("shared".into());
        policy.seed_from_snapshot_at(&[make_thread("shared", "Old Name")], &settings, 1_000);
        assert_eq!(policy.thread_name("shared"), Some("Old Name"));

        // Empty incoming name must preserve cached title.
        policy.apply_event_at(
            &CoreEvent::ThreadsUpdated(vec![make_thread("shared", "")]),
            1_001,
        );
        assert_eq!(policy.thread_name("shared"), Some("Old Name"));

        // AccountSwitched resets old mute/hidden state and seeds new account's threads.
        let mut new_muted = make_thread("b_only", "Account B");
        new_muted.presentation.muted = true;
        policy.apply_event_at(
            &CoreEvent::AccountSwitched {
                uin: "222".into(),
                name: "B".into(),
                avatar: None,
                threads: vec![new_muted],
                contact_aliases: HashMap::new(),
            },
            1_002,
        );
        assert!(!policy.is_muted_at("shared", 1_002));
        assert!(!policy.is_hidden("shared"));
        assert!(policy.is_muted_at("b_only", 1_002));
        assert_eq!(policy.thread_name("b_only"), Some("Account B"));

        // LoggedOut clears everything.
        policy.apply_event_at(&CoreEvent::LoggedOut, 1_003);
        assert!(!policy.is_muted_at("b_only", 1_003));
        assert_eq!(policy.thread_name("b_only"), None);
    }
}
