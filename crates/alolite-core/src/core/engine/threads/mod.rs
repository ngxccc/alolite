use super::CoreEngine;
use crate::core::events::CoreEvent;
use crate::protocol::messaging::Thread;
use crate::protocol::session::Session;
use crate::protocol::wire::strip_group_prefix;

mod mutations;
pub(in crate::core::engine) mod outbox;
pub(in crate::core::engine) mod prefs;
mod sync;
#[cfg(test)]
mod tests;

pub(super) fn apply_synced_profile(
    session: &mut Session,
    uid: &str,
    name: &str,
    avatar: Option<&str>,
) -> Option<String> {
    let clean_avatar = avatar.map(str::trim).filter(|a| !a.is_empty());
    let li = session.login.as_mut()?;
    li.uin = uid.to_string();
    if !name.is_empty() {
        li.display_name = name.to_string();
    }
    if let Some(ava) = clean_avatar {
        li.avatar = ava.to_string();
    }
    (!li.avatar.is_empty()).then(|| li.avatar.clone())
}

pub(super) fn thread_id_aliases(thread_id: &str, is_group: bool) -> Vec<String> {
    let mut aliases = Vec::with_capacity(4);
    if !thread_id.is_empty() {
        aliases.push(thread_id.to_string());
    }
    if is_group {
        let clean = strip_group_prefix(thread_id).trim();
        if !clean.is_empty() {
            for cand in [
                clean.to_string(),
                format!("g{clean}"),
                format!("group_{clean}"),
            ] {
                if !aliases.contains(&cand) {
                    aliases.push(cand);
                }
            }
        }
    }
    aliases
}

impl CoreEngine {
    pub(super) fn canonical_thread_id(&self, thread_id: &str, is_group: bool) -> String {
        let known = self.known_threads_snapshot();
        prefs::resolve_canonical_id(&known, thread_id, is_group)
    }

    pub(super) fn normalize_mute_map(
        &self,
        mutes: std::collections::HashMap<String, i64>,
    ) -> std::collections::HashMap<String, i64> {
        let known = self.known_threads_snapshot();
        mutes
            .into_iter()
            .map(|(k, until)| {
                let is_group = prefs::is_group_id(&known, &k);
                (prefs::resolve_canonical_id(&known, &k, is_group), until)
            })
            .collect()
    }

    pub(super) fn sync_mute_snapshot_into_settings(
        &self,
        mutes: std::collections::HashMap<String, i64>,
    ) -> std::collections::HashMap<String, i64> {
        let normalized = self.normalize_mute_map(mutes);
        if let Some(updated) = self.settings.update_if_changed(|settings| {
            if settings.muted_threads == normalized {
                return false;
            }
            settings.muted_threads = normalized.clone();
            true
        }) {
            self.emit(CoreEvent::SettingsUpdated(updated));
        }
        normalized
    }

    pub async fn list_threads(&self, preview_msgs_per_thread: usize) -> Vec<Thread> {
        self.store.list_threads(preview_msgs_per_thread).await
    }

    pub async fn persist_threads(&self, threads_snapshot: Vec<Thread>) {
        self.store.persist_threads(threads_snapshot).await;
    }
}
