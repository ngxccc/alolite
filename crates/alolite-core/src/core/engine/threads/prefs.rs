use std::collections::{HashMap, HashSet};

use md5::{Digest, Md5};
use subtle::ConstantTimeEq;

use super::thread_id_aliases;
use crate::core::settings::AppSettings;
use alolite_protocol::messaging::threads::{
    ArchivedChatControlEvent, ArchivedThreadRef, HiddenChatControlEvent, HiddenChatSnapshot,
    PinnedControlEvent, PinnedThreadRef,
};
use alolite_protocol::messaging::unread::MuteControlEvent;
use alolite_protocol::messaging::Thread;
use alolite_protocol::messaging::ThreadKey;
use alolite_protocol::sync::MobileSyncControlEvent;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::core::engine) struct ThreadPresentationPatch {
    pub thread_id: String,
    pub is_group: bool,
    pub pinned: Option<bool>,
    pub muted: Option<(bool, Option<i64>)>,
    pub hidden: Option<bool>,
    pub archived: Option<bool>,
}

impl ThreadPresentationPatch {
    pub fn pinned(thread_id: impl Into<String>, is_group: bool, pinned: bool) -> Self {
        Self {
            thread_id: thread_id.into(),
            is_group,
            pinned: Some(pinned),
            muted: None,
            hidden: None,
            archived: None,
        }
    }

    pub fn muted(
        thread_id: impl Into<String>,
        is_group: bool,
        muted: bool,
        muted_until: Option<i64>,
    ) -> Self {
        Self {
            thread_id: thread_id.into(),
            is_group,
            pinned: None,
            muted: Some((muted, muted_until)),
            hidden: None,
            archived: None,
        }
    }

    pub fn hidden(thread_id: impl Into<String>, is_group: bool, hidden: bool) -> Self {
        Self {
            thread_id: thread_id.into(),
            is_group,
            pinned: None,
            muted: None,
            hidden: Some(hidden),
            archived: None,
        }
    }

    pub fn archived(thread_id: impl Into<String>, is_group: bool, archived: bool) -> Self {
        Self {
            thread_id: thread_id.into(),
            is_group,
            pinned: None,
            muted: None,
            hidden: None,
            archived: Some(archived),
        }
    }
}

// Zalo's hidden-chat PIN RPC (`update_hidden_pin`) mandates a lowercase MD5 hex digest
// of the 4-digit PIN on the wire; local verification uses constant-time equality.
pub(in crate::core::engine) struct HiddenPinPolicy;

impl HiddenPinPolicy {
    pub fn validate_and_hash(
        raw_pin: &str,
    ) -> Result<String, alolite_common::error::TypedCoreError> {
        let trimmed = raw_pin.trim();
        if trimmed.len() != 4 || !trimmed.chars().all(|c| c.is_ascii_digit()) {
            return Err(alolite_common::error::TypedCoreError::with_reason(
                alolite_common::error::CoreErrorCode::InvalidInput,
                alolite_common::error::CoreErrorReason::InvalidHiddenChatPin,
                "hidden chat PIN must be exactly 4 digits",
            ));
        }
        Ok(Self::hash_md5_hex(trimmed))
    }

    pub fn hash_local_salted(
        raw_pin: &str,
    ) -> Result<String, alolite_common::error::TypedCoreError> {
        let trimmed = raw_pin.trim();
        if trimmed.len() != 4 || !trimmed.chars().all(|c| c.is_ascii_digit()) {
            return Err(alolite_common::error::TypedCoreError::with_reason(
                alolite_common::error::CoreErrorCode::InvalidInput,
                alolite_common::error::CoreErrorReason::InvalidHiddenChatPin,
                "hidden chat PIN must be exactly 4 digits",
            ));
        }
        let mut salt = [0u8; 16];
        getrandom::fill(&mut salt).map_err(|_err| {
            alolite_common::error::TypedCoreError::with_reason(
                alolite_common::error::CoreErrorCode::Storage,
                alolite_common::error::CoreErrorReason::HiddenPinSaveFailed,
                "failed to generate salt for hidden chat PIN",
            )
        })?;
        let digest = Self::stretch_pin_hmac(&salt, trimmed);
        Ok(format!(
            "v2${}${}",
            alolite_common::hex_lower(&salt),
            alolite_common::hex_lower(&digest)
        ))
    }

    pub fn verify(stored_hash: &str, raw_pin: &str) -> bool {
        let stored = stored_hash.trim();
        if stored.is_empty() {
            return false;
        }
        let trimmed = raw_pin.trim();
        if let Some(rest) = stored.strip_prefix("v2$") {
            let mut parts = rest.split('$');
            let (Some(salt_hex), Some(digest_hex), None) =
                (parts.next(), parts.next(), parts.next())
            else {
                return false;
            };
            let Some(salt) = Self::decode_hex_16(salt_hex) else {
                return false;
            };
            let candidate = alolite_common::hex_lower(&Self::stretch_pin_hmac(&salt, trimmed));
            return digest_hex.as_bytes().ct_eq(candidate.as_bytes()).into();
        }
        let candidate = Self::hash_md5_hex(trimmed);
        stored.as_bytes().ct_eq(candidate.as_bytes()).into()
    }

    #[allow(clippy::expect_used, reason = "HMAC-SHA256 accepts keys of any length")]
    fn stretch_pin_hmac(salt: &[u8; 16], pin: &str) -> [u8; 32] {
        use hmac::{Hmac, KeyInit, Mac};
        use sha2::Sha256;
        type HmacSha256 = Hmac<Sha256>;
        // 100,000-round PBKDF2-like HMAC-SHA256 stretching raises brute-force cost on 4-digit PINs.
        let mut state = [0u8; 32];
        let mut mac =
            HmacSha256::new_from_slice(pin.as_bytes()).expect("HMAC accepts any key size");
        mac.update(salt);
        mac.update(b"alolite-hidden-pin-v2");
        state.copy_from_slice(&mac.finalize().into_bytes());
        for round in 0u32..100_000 {
            let mut mac =
                HmacSha256::new_from_slice(pin.as_bytes()).expect("HMAC accepts any key size");
            mac.update(&state);
            mac.update(&round.to_le_bytes());
            state.copy_from_slice(&mac.finalize().into_bytes());
        }
        state
    }

    fn decode_hex_16(hex: &str) -> Option<[u8; 16]> {
        if hex.len() != 32 {
            return None;
        }
        let mut out = [0u8; 16];
        for (i, chunk) in hex.as_bytes().as_chunks::<2>().0.iter().enumerate() {
            let hi = (chunk[0] as char).to_digit(16)?;
            let lo = (chunk[1] as char).to_digit(16)?;
            out[i] = ((hi << 4) | lo) as u8;
        }
        Some(out)
    }

    fn hash_md5_hex(pin: &str) -> String {
        let mut hasher = Md5::new();
        hasher.update(pin.as_bytes());
        hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }
}

pub(in crate::core::engine) fn resolve_mute_state(
    mute: bool,
    duration_sec: i64,
    now_unix: i64,
) -> (bool, Option<i64>, Option<i64>) {
    if mute && duration_sec != 0 {
        if duration_sec < 0 {
            (true, None, Some(-1))
        } else {
            let until = now_unix.saturating_add(duration_sec);
            (true, Some(until), Some(until))
        }
    } else {
        (false, None, None)
    }
}

pub(in crate::core::engine) fn resolve_canonical_id(
    known_threads: &[(String, String, bool)],
    thread_id: &str,
    is_group: bool,
) -> String {
    let key = ThreadKey::new(thread_id, is_group);
    if let Some((id, _, _)) = known_threads
        .iter()
        .find(|(id, _, grp)| id == thread_id || key.matches_thread(id, *grp))
    {
        return id.clone();
    }
    thread_id.to_string()
}

pub(in crate::core::engine) fn is_group_id(
    known_threads: &[(String, String, bool)],
    thread_id: &str,
) -> bool {
    if thread_id.starts_with('g') || thread_id.starts_with("group_") {
        return true;
    }
    let key = ThreadKey::group(thread_id);
    known_threads
        .iter()
        .any(|(id, _, grp)| *grp && (id == thread_id || key.matches_thread(id, true)))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::core::engine) struct PinnedDiff {
    pub next_pinned: Vec<String>,
    pub patches: Vec<ThreadPresentationPatch>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::core::engine) enum HiddenPinFileAction {
    NoChange,
    Write(String),
    Remove,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::core::engine) struct HiddenDiff {
    pub next_hidden: HashSet<String>,
    pub pin_action: HiddenPinFileAction,
    pub pin_configured: Option<bool>,
    pub patches: Vec<ThreadPresentationPatch>,
}

pub(in crate::core::engine) fn compute_pinned_diff(
    prev_pinned: &[String],
    server_refs: &[PinnedThreadRef],
    known_threads: &[(String, String, bool)],
) -> PinnedDiff {
    let mut normalized = Vec::with_capacity(server_refs.len());
    let mut group_flags = HashMap::with_capacity(server_refs.len());
    for item in server_refs {
        let canonical_id = resolve_canonical_id(known_threads, &item.thread_id, item.is_group);
        if !normalized.contains(&canonical_id) {
            group_flags.insert(canonical_id.clone(), item.is_group);
            normalized.push(canonical_id);
        }
    }

    let mut patches = Vec::new();
    for removed in prev_pinned {
        if !normalized.contains(removed) {
            let is_group = is_group_id(known_threads, removed);
            patches.push(ThreadPresentationPatch::pinned(removed, is_group, false));
        }
    }
    for added in &normalized {
        if !prev_pinned.contains(added) {
            let is_group = group_flags.get(added).copied().unwrap_or(false);
            patches.push(ThreadPresentationPatch::pinned(added, is_group, true));
        }
    }

    PinnedDiff {
        next_pinned: normalized,
        patches,
    }
}

pub(in crate::core::engine) fn compute_pinned_control_diff(
    prev_pinned: &[String],
    events: &mut [PinnedControlEvent],
    known_threads: &[(String, String, bool)],
) -> PinnedDiff {
    events.sort_by_key(|e| e.ts);
    let mut next_pinned = prev_pinned.to_vec();
    let mut patches = Vec::new();

    for ev in events.iter() {
        for item in &ev.items {
            let canonical_id = resolve_canonical_id(known_threads, &item.thread_id, item.is_group);
            let aliases = thread_id_aliases(&item.thread_id, item.is_group);
            next_pinned.retain(|id| id != &canonical_id && !aliases.contains(id));
            if ev.pin {
                next_pinned.push(canonical_id.clone());
            }
            patches.push(ThreadPresentationPatch::pinned(
                canonical_id,
                item.is_group,
                ev.pin,
            ));
        }
    }

    PinnedDiff {
        next_pinned,
        patches,
    }
}

pub(in crate::core::engine) fn compute_hidden_diff(
    prev_hidden: &HashSet<String>,
    snapshot: HiddenChatSnapshot,
    known_threads: &[(String, String, bool)],
) -> HiddenDiff {
    let (pin_action, has_pin) = match snapshot.pin_hash {
        Some(pin_hash) => (HiddenPinFileAction::Write(pin_hash), true),
        None => (HiddenPinFileAction::Remove, false),
    };

    let mut server_set = HashSet::with_capacity(snapshot.threads.len());
    let mut group_flags = HashMap::with_capacity(snapshot.threads.len());
    for item in snapshot.threads {
        let canonical_id = resolve_canonical_id(known_threads, &item.thread_id, item.is_group);
        group_flags.insert(canonical_id.clone(), item.is_group);
        server_set.insert(canonical_id);
    }

    let mut patches = Vec::new();
    for removed in prev_hidden.difference(&server_set) {
        let is_group = is_group_id(known_threads, removed);
        patches.push(ThreadPresentationPatch::hidden(removed, is_group, false));
    }
    for added in server_set.difference(prev_hidden) {
        let is_group = group_flags.get(added).copied().unwrap_or(false);
        patches.push(ThreadPresentationPatch::hidden(added, is_group, true));
    }

    HiddenDiff {
        next_hidden: server_set,
        pin_action,
        pin_configured: Some(has_pin),
        patches,
    }
}

pub(in crate::core::engine) fn compute_hidden_control_diff(
    prev_hidden: &HashSet<String>,
    events: Vec<HiddenChatControlEvent>,
    known_threads: &[(String, String, bool)],
) -> HiddenDiff {
    let mut hidden_set = prev_hidden.clone();
    let mut pin_action = HiddenPinFileAction::NoChange;
    let mut pin_configured = None;
    let mut patches = Vec::new();

    for ev in events {
        match ev {
            HiddenChatControlEvent::AddRemove {
                add_items,
                del_items,
            } => {
                for item in del_items {
                    let canonical_id =
                        resolve_canonical_id(known_threads, &item.thread_id, item.is_group);
                    for alias in thread_id_aliases(&item.thread_id, item.is_group) {
                        hidden_set.remove(&alias);
                    }
                    hidden_set.remove(&canonical_id);
                    patches.push(ThreadPresentationPatch::hidden(
                        canonical_id,
                        item.is_group,
                        false,
                    ));
                }
                for item in add_items {
                    let canonical_id =
                        resolve_canonical_id(known_threads, &item.thread_id, item.is_group);
                    for alias in thread_id_aliases(&item.thread_id, item.is_group) {
                        hidden_set.remove(&alias);
                    }
                    hidden_set.insert(canonical_id.clone());
                    patches.push(ThreadPresentationPatch::hidden(
                        canonical_id,
                        item.is_group,
                        true,
                    ));
                }
            }
            HiddenChatControlEvent::ChangePin { pin_hash } => {
                pin_action = HiddenPinFileAction::Write(pin_hash);
                pin_configured = Some(true);
            }
            HiddenChatControlEvent::Reset => {
                pin_action = HiddenPinFileAction::Remove;
                for prev_id in hidden_set.drain() {
                    let is_group = is_group_id(known_threads, &prev_id);
                    patches.push(ThreadPresentationPatch::hidden(prev_id, is_group, false));
                }
                pin_configured = Some(false);
            }
        }
    }

    HiddenDiff {
        next_hidden: hidden_set,
        pin_action,
        pin_configured,
        patches,
    }
}

pub(in crate::core::engine) fn project_thread_presentation(
    threads: &mut [Thread],
    settings: &AppSettings,
    send2me_id: &str,
    now_ts: i64,
) {
    if !send2me_id.is_empty() {
        for t in threads.iter_mut() {
            if !t.is_group && t.name.contains("Cloud của tôi") {
                t.id = send2me_id.to_string();
            }
        }
    }
    let has_prefs = !settings.pinned_threads.is_empty()
        || !settings.hidden_threads.is_empty()
        || !settings.archived_threads.is_empty()
        || !settings.muted_threads.is_empty();
    if !has_prefs {
        for t in threads.iter_mut() {
            t.presentation.archived = false;
            if t.unread.is_muted() {
                t.presentation.muted = true;
            }
        }
        return;
    }
    let pinned_set: HashSet<&str> = settings.pinned_threads.iter().map(String::as_str).collect();
    for t in threads.iter_mut() {
        if !t.is_group {
            let id = t.id.as_str();
            if pinned_set.contains(id) {
                t.presentation.pinned = true;
            }
            if settings.hidden_threads.contains(id) {
                t.presentation.hidden = true;
            }
            t.presentation.archived =
                !t.presentation.hidden && settings.archived_threads.contains(id);
            if let Some(&until) = settings.muted_threads.get(id) {
                if until == -1 || until > now_ts {
                    t.presentation.muted = true;
                    t.unread.muted = true;
                    t.unread.muted_until = (until > 0).then_some(until);
                }
            } else if t.unread.is_muted() {
                t.presentation.muted = true;
            }
            continue;
        }
        let aliases = thread_id_aliases(&t.id, true);
        if aliases.iter().any(|id| pinned_set.contains(id.as_str())) {
            t.presentation.pinned = true;
        }
        if aliases
            .iter()
            .any(|id| settings.hidden_threads.contains(id))
        {
            t.presentation.hidden = true;
        }
        t.presentation.archived = !t.presentation.hidden
            && aliases
                .iter()
                .any(|id| settings.archived_threads.contains(id));
        if let Some(&until) = aliases.iter().find_map(|id| settings.muted_threads.get(id)) {
            if until == -1 || until > now_ts {
                t.presentation.muted = true;
                t.unread.muted = true;
                t.unread.muted_until = (until > 0).then_some(until);
            }
        } else if t.unread.is_muted() {
            t.presentation.muted = true;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::core::engine) struct ArchivedDiff {
    pub next_archived: HashSet<String>,
    pub patches: Vec<ThreadPresentationPatch>,
}

pub(in crate::core::engine) fn compute_archived_diff(
    prev_archived: &HashSet<String>,
    server_items: &[ArchivedThreadRef],
    hidden_threads: &HashSet<String>,
    known_threads: &[(String, String, bool)],
) -> ArchivedDiff {
    let mut server_set = HashSet::with_capacity(server_items.len());
    let mut group_flags = HashMap::with_capacity(server_items.len());
    for item in server_items {
        let canonical_id = resolve_canonical_id(known_threads, &item.thread_id, item.is_group);
        group_flags.insert(canonical_id.clone(), item.is_group);
        server_set.insert(canonical_id);
    }

    let mut patches = Vec::new();
    for removed in prev_archived.difference(&server_set) {
        let is_group = is_group_id(known_threads, removed);
        patches.push(ThreadPresentationPatch::archived(removed, is_group, false));
    }
    for added in server_set.difference(prev_archived) {
        let is_group = group_flags.get(added).copied().unwrap_or(false);
        let aliases = thread_id_aliases(added, is_group);
        let is_hidden = aliases.iter().any(|id| hidden_threads.contains(id));
        patches.push(ThreadPresentationPatch::archived(
            added, is_group, !is_hidden,
        ));
    }

    ArchivedDiff {
        next_archived: server_set,
        patches,
    }
}

#[derive(Debug, Default)]
pub(in crate::core::engine) struct SyncControlEffects {
    pub sync_hidden_snapshot: bool,
    pub sync_pinned_snapshot: bool,
    pub sync_archived_snapshot: bool,
    pub sync_aliases_from_server: bool,
    pub sync_labels_from_server: bool,
    pub aliases: Option<HashMap<String, String>>,
    pub pinned: Option<Vec<PinnedThreadRef>>,
    pub pinned_events: Vec<PinnedControlEvent>,
    pub hidden_chat_events: Vec<HiddenChatControlEvent>,
    pub archived_chat_events: Vec<ArchivedChatControlEvent>,
    pub mutes: Option<HashMap<String, i64>>,
    pub mute_events: Vec<MuteControlEvent>,
    pub mute_control_timestamps_ms: HashMap<String, i64>,
    pub sync_controls: Vec<MobileSyncControlEvent>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use alolite_protocol::messaging::threads::HiddenChatThreadRef;

    #[test]
    fn hidden_pin_policy_validates_hashes_and_verifies_when_4_digits() {
        assert!(HiddenPinPolicy::validate_and_hash("123").is_err());
        assert!(HiddenPinPolicy::validate_and_hash("12345").is_err());
        assert!(HiddenPinPolicy::validate_and_hash("12ab").is_err());

        let hash = HiddenPinPolicy::validate_and_hash(" 1234 ").unwrap();
        assert_eq!(hash, "81dc9bdb52d04dc20036dbd8313ed055");
        assert!(HiddenPinPolicy::verify(&hash, "1234"));
        assert!(HiddenPinPolicy::verify(&format!("{hash}\n"), " 1234 "));
        assert!(!HiddenPinPolicy::verify(&hash, "0000"));
        assert!(!HiddenPinPolicy::verify("", "1234"));
    }

    #[test]
    fn resolve_mute_state_handles_permanent_timed_and_unmute() {
        assert_eq!(resolve_mute_state(true, -1, 1000), (true, None, Some(-1)));
        assert_eq!(
            resolve_mute_state(true, 3600, 1000),
            (true, Some(4600), Some(4600))
        );
        assert_eq!(resolve_mute_state(true, 0, 1000), (false, None, None));
        assert_eq!(resolve_mute_state(false, -1, 1000), (false, None, None));
    }

    #[test]
    fn compute_pinned_diff_resolves_aliases_and_emits_only_changes() {
        let known = vec![("555".to_string(), "Group".to_string(), true)];
        let prev = vec!["100".to_string(), "555".to_string()];
        let server = vec![
            PinnedThreadRef {
                thread_id: "g555".to_string(),
                is_group: true,
            },
            PinnedThreadRef {
                thread_id: "200".to_string(),
                is_group: false,
            },
        ];

        let diff = compute_pinned_diff(&prev, &server, &known);
        assert_eq!(diff.next_pinned, vec!["555".to_string(), "200".to_string()]);
        assert_eq!(
            diff.patches,
            vec![
                ThreadPresentationPatch::pinned("100", false, false),
                ThreadPresentationPatch::pinned("200", false, true),
            ]
        );
    }

    #[test]
    fn compute_pinned_control_diff_orders_by_ts_and_deduplicates() {
        let known = vec![("555".to_string(), "Group".to_string(), true)];
        let prev = vec!["g555".to_string()];
        let mut events = vec![
            PinnedControlEvent {
                pin: false,
                ts: 20,
                items: vec![PinnedThreadRef {
                    thread_id: "group_555".to_string(),
                    is_group: true,
                }],
            },
            PinnedControlEvent {
                pin: true,
                ts: 10,
                items: vec![PinnedThreadRef {
                    thread_id: "300".to_string(),
                    is_group: false,
                }],
            },
        ];

        let diff = compute_pinned_control_diff(&prev, &mut events, &known);
        assert_eq!(diff.next_pinned, vec!["300".to_string()]);
        assert_eq!(diff.patches.len(), 2);
        assert_eq!(diff.patches[0].thread_id, "300");
        assert_eq!(diff.patches[0].pinned, Some(true));
        assert_eq!(diff.patches[1].thread_id, "555");
        assert_eq!(diff.patches[1].pinned, Some(false));
    }

    #[test]
    fn compute_hidden_diff_and_reset_detect_bare_group_ids_via_known_threads() {
        let known = vec![("777".to_string(), "Bare Group".to_string(), true)];
        let prev: HashSet<String> = ["777".to_string()].into_iter().collect();

        let reset = compute_hidden_control_diff(&prev, vec![HiddenChatControlEvent::Reset], &known);
        assert!(reset.next_hidden.is_empty());
        assert_eq!(reset.pin_action, HiddenPinFileAction::Remove);
        assert_eq!(reset.pin_configured, Some(false));
        assert_eq!(
            reset.patches,
            vec![ThreadPresentationPatch::hidden("777", true, false)]
        );

        let snap = compute_hidden_diff(
            &prev,
            HiddenChatSnapshot {
                pin_hash: Some("abc".to_string()),
                threads: vec![HiddenChatThreadRef {
                    thread_id: "g777".to_string(),
                    is_group: true,
                }],
            },
            &known,
        );
        assert_eq!(snap.next_hidden, prev);
        assert_eq!(snap.pin_action, HiddenPinFileAction::Write("abc".into()));
        assert!(snap.patches.is_empty());
    }

    #[test]
    fn project_thread_presentation_applies_cloud_id_pinned_hidden_and_active_mute() {
        let mut settings = AppSettings {
            pinned_threads: vec!["g555".to_string()],
            ..Default::default()
        };
        settings.hidden_threads.insert("u1".to_string());
        settings.muted_threads.insert("u1".to_string(), -1);
        settings.muted_threads.insert("u2".to_string(), 500);
        settings.muted_threads.insert("u3".to_string(), 2000);

        let mut threads = vec![
            Thread {
                id: "old_cloud".to_string(),
                name: "Cloud của tôi".to_string(),
                is_group: false,
                ..Default::default()
            },
            Thread {
                id: "555".to_string(),
                name: "Group".to_string(),
                is_group: true,
                ..Default::default()
            },
            Thread {
                id: "u1".to_string(),
                name: "Alice".to_string(),
                ..Default::default()
            },
            Thread {
                id: "u2".to_string(),
                name: "Expired Mute".to_string(),
                ..Default::default()
            },
            Thread {
                id: "u3".to_string(),
                name: "Timed Mute".to_string(),
                ..Default::default()
            },
        ];

        project_thread_presentation(&mut threads, &settings, "cloud_999", 1000);

        assert_eq!(threads[0].id, "cloud_999");
        assert!(threads[1].presentation.pinned);
        assert!(threads[2].presentation.hidden);
        assert!(threads[2].presentation.muted);
        assert!(threads[2].unread.muted);
        assert_eq!(threads[2].unread.muted_until, None);
        assert!(!threads[3].presentation.muted);
        assert!(threads[4].presentation.muted);
        assert_eq!(threads[4].unread.muted_until, Some(2000));
    }

    #[test]
    fn hidden_pin_salted_v2_hashes_uniquely_and_verifies_with_legacy_compat() {
        let h1 = HiddenPinPolicy::hash_local_salted("1234").expect("v2 hash 1");
        let h2 = HiddenPinPolicy::hash_local_salted("1234").expect("v2 hash 2");
        assert!(h1.starts_with("v2$"));
        assert_ne!(h1, h2, "salted hashes must differ for identical PINs");
        assert!(HiddenPinPolicy::verify(&h1, "1234"));
        assert!(HiddenPinPolicy::verify(&h2, "1234"));
        assert!(!HiddenPinPolicy::verify(&h1, "4321"));
        assert!(!HiddenPinPolicy::verify("v2$bad$hash", "1234"));
    }
}
