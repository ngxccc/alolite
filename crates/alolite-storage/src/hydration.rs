use anyhow::Result;
use rusqlite::params;

use alolite_protocol::messaging::model::{DeliveryState, MessageKind};
use alolite_protocol::messaging::threads::{
    deduplicate_threads, is_generic_thread_name, ChatMessage, SidebarPresentation, Thread,
    RECALLED_PLACEHOLDER,
};
use alolite_protocol::messaging::unread::{compare_ids, UnreadState};
use alolite_protocol::wire::strip_group_prefix;

use super::models::{normalize_ts_ms, stored_message_to_chat_message, MessageCursor, MessageStore};

/// Deferred SQLite self-healing repairs collected during read-only thread hydration.
#[derive(Debug, Default, Clone)]
pub struct HydrateRepairs {
    pub cloud_migrations: Vec<(String, String)>,
    pub reset_last_ts_ids: Vec<String>,
}

impl HydrateRepairs {
    pub fn is_empty(&self) -> bool {
        self.cloud_migrations.is_empty() && self.reset_last_ts_ids.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SummarySyncMode {
    Hydrate,
    Monotonic,
    Rebuild,
}

pub(crate) fn sort_messages_by_ts(messages: &mut [ChatMessage]) {
    messages.sort_by_key(|m| normalize_ts_ms(m.ts));
}

pub(crate) fn format_message_preview(msg: &ChatMessage) -> String {
    if msg.is_recalled_message() {
        return RECALLED_PLACEHOLDER.to_string();
    }
    msg.text.replace('\n', " ")
}

fn apply_non_empty_summary(
    preview_out: &mut String,
    time_out: &mut String,
    presentation: &mut SidebarPresentation,
    newest: &ChatMessage,
) {
    let preview = format_message_preview(newest);
    if !preview.is_empty() {
        *preview_out = preview;
    }
    if !newest.time.is_empty() {
        *time_out = newest.time.clone();
    }
    presentation.last_message_ts = newest.ts;
    if !newest.id.is_empty() {
        presentation.last_message_id = newest.id.clone();
    }
    if !newest.sender.is_empty() {
        presentation.last_sender = newest.sender.clone();
    }
    presentation.last_outgoing = newest.is_outgoing;
}

pub(crate) fn sync_thread_summary(thread: &mut Thread, mode: SummarySyncMode) {
    match mode {
        SummarySyncMode::Hydrate => {
            if let Some(newest) = thread.messages.last() {
                apply_non_empty_summary(
                    &mut thread.preview,
                    &mut thread.time,
                    &mut thread.presentation,
                    newest,
                );
            }
        }
        SummarySyncMode::Monotonic => {
            if let Some(newest) = thread.messages.last() {
                if normalize_ts_ms(newest.ts)
                    >= normalize_ts_ms(thread.presentation.last_message_ts)
                {
                    apply_non_empty_summary(
                        &mut thread.preview,
                        &mut thread.time,
                        &mut thread.presentation,
                        newest,
                    );
                }
            }
        }
        SummarySyncMode::Rebuild => {
            sort_messages_by_ts(&mut thread.messages);
            if let Some(newest) = thread.messages.last() {
                thread.preview = format_message_preview(newest);
                thread.time = newest.time.clone();
                thread.presentation.last_message_ts = newest.ts;
                thread.presentation.last_message_id = newest.id.clone();
                thread.presentation.last_sender = newest.sender.clone();
                thread.presentation.last_outgoing = newest.is_outgoing;
            } else {
                thread.preview.clear();
                thread.time.clear();
                thread.presentation.last_message_ts = 0;
                thread.presentation.last_message_id.clear();
                thread.presentation.last_sender.clear();
                thread.presentation.last_outgoing = false;
            }
        }
    }
}

pub(crate) fn merge_unread_monotonic(target: &mut UnreadState, incoming: &UnreadState) -> bool {
    let mut changed = false;
    if let Some(point) = &incoming.last_seen_id {
        let prev_seen = target.last_seen_id.as_deref().map(str::to_owned);
        let prev_unread_len = target.unread_ids.len();
        let prev_mention_len = target.mention_ids.len();
        target.advance_seen(point);
        if target.last_seen_id != prev_seen
            || target.unread_ids.len() != prev_unread_len
            || target.mention_ids.len() != prev_mention_len
        {
            changed = true;
        }
    }
    for id in &incoming.unread_ids {
        let newer = target
            .last_seen_id
            .as_deref()
            .is_none_or(|point| compare_ids(id, point).is_some_and(|o| o.is_gt()));
        if newer && target.unread_ids.insert(id.clone()) {
            changed = true;
        }
    }
    for id in &incoming.mention_ids {
        if target.unread_ids.contains(id) && target.mention_ids.insert(id.clone()) {
            changed = true;
        }
    }
    if incoming.settings_fresh || (target.last_seen_id.is_none() && incoming.last_seen_id.is_some())
    {
        if target.muted != incoming.muted
            || target.muted_until != incoming.muted_until
            || target.marked_unread != incoming.marked_unread
        {
            target.muted = incoming.muted;
            target.muted_until = incoming.muted_until;
            target.marked_unread = incoming.marked_unread;
            changed = true;
        }
    } else if incoming.marked_unread && !target.marked_unread {
        target.marked_unread = true;
        changed = true;
    }
    if let Some(react_point) = incoming.last_seen_react_id.as_deref() {
        let prev = target.last_seen_react_id.as_deref().map(str::to_owned);
        target.advance_seen_react(react_point);
        if target.last_seen_react_id != prev {
            changed = true;
        }
    }
    if let Some(candidate) = incoming.unread_reaction.clone() {
        if target.record_unread_reaction(candidate) {
            changed = true;
        }
    }
    changed
}

fn merge_hydrated_message(existing: &mut ChatMessage, cm: ChatMessage) {
    let cm_recalled = cm.is_recalled_message();
    if existing.sender_id.is_none() && cm.sender_id.is_some() {
        existing.sender_id = cm.sender_id;
    }
    if existing.sender.chars().all(|c| c.is_ascii_digit())
        && !cm.sender.is_empty()
        && !cm.sender.chars().all(|c| c.is_ascii_digit())
    {
        existing.sender = cm.sender;
    }
    if existing.sticker_id.is_none() && cm.sticker_id.is_some() {
        existing.sticker_id = cm.sticker_id;
        existing.sticker_cate_id = cm.sticker_cate_id;
        existing.sticker_type = cm.sticker_type;
    }
    if existing.reply_to_text.is_none() && cm.reply_to_text.is_some() {
        existing.reply_to_id = cm.reply_to_id;
        existing.reply_to_sender = cm.reply_to_sender;
        existing.reply_to_text = cm.reply_to_text;
    }
    if existing.link_url.is_none() && cm.link_url.is_some() {
        existing.link_url = cm.link_url;
        existing.link_title = cm.link_title;
        existing.link_desc = cm.link_desc;
        existing.link_thumb = cm.link_thumb;
        existing.link_src = cm.link_src;
        if !cm.text.is_empty() {
            existing.text = cm.text;
        }
    }
    if existing.reactions.is_empty() && !cm.reactions.is_empty() {
        existing.reactions = cm.reactions;
    }
    if existing.client_message_id.is_empty() && !cm.client_message_id.is_empty() {
        existing.client_message_id = cm.client_message_id;
    }
    if existing.kind == MessageKind::Unknown && cm.kind != MessageKind::Unknown {
        existing.kind = cm.kind;
    }
    if existing.call_outcome.is_none() && cm.call_outcome.is_some() {
        existing.call_outcome = cm.call_outcome;
    }
    if existing.call_duration_secs.is_none() && cm.call_duration_secs.is_some() {
        existing.call_duration_secs = cm.call_duration_secs;
    }
    if existing.rich_card.is_none() && cm.rich_card.is_some() {
        existing.rich_card = cm.rich_card;
    }
    if let Some(mentions) = cm.wire_ref.fields.get("mentions") {
        existing
            .wire_ref
            .fields
            .entry("mentions".into())
            .or_insert_with(|| mentions.clone());
    }
    existing.is_pinned = existing.is_pinned || cm.is_pinned;
    existing.is_starred = existing.is_starred || cm.is_starred;
    existing.is_recalled = existing.is_recalled || cm_recalled;
}

impl MessageStore {
    pub fn hydrate_threads(
        &self,
        threads: &mut Vec<Thread>,
        limit_per_thread: usize,
    ) -> Result<usize> {
        let (loaded, repairs) = self.hydrate_threads_readonly(threads, limit_per_thread)?;
        if !repairs.is_empty() {
            self.apply_hydrate_repairs(&repairs);
        }
        Ok(loaded)
    }

    pub fn apply_hydrate_repairs(&self, repairs: &HydrateRepairs) {
        for (old_id, live_id) in &repairs.cloud_migrations {
            if let Err(err) = self
                .conn
                .prepare_cached("UPDATE messages SET thread_id = ?1 WHERE thread_id = ?2")
                .and_then(|mut stmt| stmt.execute(params![live_id, old_id]))
            {
                alolite_common::logger::log_tag(
                    "store",
                    alolite_common::logger::LogLevel::Warn,
                    &format!("hydrate repair cloud message migration failed ({old_id}): {err}"),
                );
            }
            if let Err(err) = self
                .conn
                .prepare_cached("DELETE FROM threads WHERE thread_id = ?1")
                .and_then(|mut stmt| stmt.execute(params![old_id]))
            {
                alolite_common::logger::log_tag(
                    "store",
                    alolite_common::logger::LogLevel::Warn,
                    &format!("hydrate repair cloud thread cleanup failed ({old_id}): {err}"),
                );
            }
        }
        for tid in &repairs.reset_last_ts_ids {
            if let Err(err) = self
                .conn
                .prepare_cached("UPDATE threads SET last_ts = 0 WHERE thread_id = ?1")
                .and_then(|mut stmt| stmt.execute(params![tid]))
            {
                alolite_common::logger::log_tag(
                    "store",
                    alolite_common::logger::LogLevel::Warn,
                    &format!("hydrate repair last_ts reset failed ({tid}): {err}"),
                );
            }
        }
    }

    /// Read-only hydration safe for `query_only = ON` pooled connections; returns deferred SQL repairs.
    pub fn hydrate_threads_readonly(
        &self,
        threads: &mut Vec<Thread>,
        limit_per_thread: usize,
    ) -> Result<(usize, HydrateRepairs)> {
        let mut repairs = HydrateRepairs::default();
        deduplicate_threads(threads, None);

        let unreads = self.load_thread_unreads().unwrap_or_default();
        let delivery_watermarks = self.load_delivery_watermarks().unwrap_or_default();
        let archived_ids = self.load_archived_thread_ids().unwrap_or_default();
        let stored_threads = self.all_threads().unwrap_or_default();
        for st in stored_threads {
            if st.thread_id.is_empty() || st.thread_id == "0" {
                continue;
            }
            let stored_unread = unreads.get(&st.thread_id).cloned().unwrap_or_default();
            let st_is_group = st.is_group
                || st.thread_id.starts_with("group_")
                || st
                    .thread_id
                    .strip_prefix('g')
                    .is_some_and(|rest| rest.len() > 1 && rest.chars().all(|c| c.is_ascii_digit()));
            if let Some(existing) = threads.iter_mut().find(|t| {
                t.id == st.thread_id
                    || (st_is_group
                        && t.is_group
                        && strip_group_prefix(&t.id) == strip_group_prefix(&st.thread_id))
            }) {
                if is_generic_thread_name(&existing.name)
                    && !st.name.is_empty()
                    && !is_generic_thread_name(&st.name)
                {
                    existing.name = st.name;
                }
                existing.is_group = existing.is_group || st_is_group;
                merge_unread_monotonic(&mut existing.unread, &stored_unread);
                existing.presentation.muted = existing.unread.is_muted();
                if !existing.presentation.hidden && archived_ids.contains(&st.thread_id) {
                    existing.presentation.archived = true;
                }
            } else if !st_is_group
                && st.name.contains("Cloud của tôi")
                && threads
                    .iter()
                    .any(|t| !t.is_group && t.name.contains("Cloud của tôi"))
            {
                // Migrate stale session-scoped `send2me_id` ("Cloud của tôi") in SQLite to the active session's `id`.
                // Normal contacts/groups must NEVER be merged by display name alone (#63).
                if let Some(live_id) = threads
                    .iter()
                    .find(|t| !t.is_group && t.name.contains("Cloud của tôi"))
                    .map(|t| t.id.clone())
                {
                    repairs.cloud_migrations.push((st.thread_id, live_id));
                }
            } else {
                let muted = stored_unread.is_muted();
                let mut t = Thread {
                    presentation: Default::default(),
                    unread: stored_unread,
                    id: st.thread_id.clone(),
                    name: if st_is_group
                        && (st.name.is_empty() || st.name.starts_with("Người dùng g"))
                    {
                        format!("Nhóm {}", strip_group_prefix(&st.thread_id))
                    } else if st.name.is_empty() {
                        format!("Người dùng {}", st.thread_id)
                    } else {
                        st.name
                    },
                    preview: String::new(),
                    time: String::new(),
                    avatar: None,
                    phone: None,
                    is_group: st_is_group,
                    messages: Vec::new(),
                    pinned_messages: Vec::new(),
                };
                t.presentation.muted = muted;
                t.presentation.archived = archived_ids.contains(&st.thread_id);
                threads.push(t);
            }
        }

        // Primary-key lookups for the messages actually in memory. One DEFERRED read-only
        // transaction avoids per-SELECT autocommit file-lock churn (~50 us on Windows).
        let tx = self.conn.unchecked_transaction()?;
        let mut owner_of = self
            .conn
            .prepare_cached("SELECT thread_id FROM messages WHERE msg_id = ?1")?;

        let mut loaded_count = 0;
        for t in threads.iter_mut() {
            let before = t.messages.len();
            let tid = t.id.clone();
            t.messages.retain(|m| {
                owner_of
                    .query_row(params![m.id], |r| r.get::<_, String>(0))
                    .map_or(true, |owner| owner == tid)
            });
            if t.messages.len() != before && t.messages.is_empty() {
                t.preview.clear();
                t.time.clear();
                repairs.reset_last_ts_ids.push(t.id.clone());
            }
            let saved_msgs = self.messages_for(&t.id, limit_per_thread)?;
            for sm in saved_msgs {
                let cm = stored_message_to_chat_message(sm);
                if let Some(existing) = t.messages.iter_mut().find(|existing| {
                    (!existing.id.is_empty() && existing.id == cm.id)
                        || (existing.text == cm.text
                            && existing.is_outgoing == cm.is_outgoing
                            && (existing.ts == cm.ts
                                || (existing.ts != 0
                                    && cm.ts != 0
                                    && (existing.ts - cm.ts).abs() < 5000)))
                }) {
                    merge_hydrated_message(existing, cm);
                } else {
                    t.messages.push(cm);
                    loaded_count += 1;
                }
            }
            if !t.messages.is_empty() {
                if let Some((delivered_id, read_id)) = delivery_watermarks.get(&t.id) {
                    apply_delivery_watermarks(&mut t.messages, delivered_id, read_id);
                }
                sort_messages_by_ts(&mut t.messages);
                sync_thread_summary(t, SummarySyncMode::Hydrate);
            }
        }
        drop(owner_of);
        tx.commit()?;
        deduplicate_threads(threads, None);
        Ok((loaded_count, repairs))
    }

    /// Hydrates a single thread with one cursor-paginated page from SQLite without scanning other threads.
    pub fn hydrate_thread_page_readonly(
        &self,
        thread_id: &str,
        is_group: bool,
        cursor: Option<&MessageCursor>,
        limit: usize,
    ) -> Result<(Thread, bool, Option<MessageCursor>)> {
        let stored_meta = self.find_thread_meta(thread_id, is_group)?;
        let resolved_id = stored_meta
            .as_ref()
            .map(|st| st.thread_id.as_str())
            .unwrap_or(thread_id);
        let stored_unread = self
            .load_thread_unread_single(resolved_id)?
            .unwrap_or_default();
        let page = self.messages_page(resolved_id, cursor, limit)?;
        let mut messages: Vec<ChatMessage> = page
            .messages
            .into_iter()
            .map(stored_message_to_chat_message)
            .collect();
        if let Ok(Some((delivered_id, read_id))) = self.load_delivery_watermark_single(resolved_id)
        {
            apply_delivery_watermarks(&mut messages, &delivered_id, &read_id);
        }
        sort_messages_by_ts(&mut messages);

        let resolved_is_group = stored_meta
            .as_ref()
            .map_or(is_group, |st| st.is_group || is_group);
        let name = stored_meta
            .as_ref()
            .map(|st| st.name.as_str())
            .filter(|n| !n.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("Người dùng {thread_id}"));
        let muted = stored_unread.is_muted();

        let mut thread = Thread {
            presentation: Default::default(),
            unread: stored_unread,
            id: thread_id.to_string(),
            name,
            preview: String::new(),
            time: String::new(),
            avatar: None,
            phone: None,
            is_group: resolved_is_group,
            messages,
            pinned_messages: Vec::new(),
        };
        thread.presentation.muted = muted;
        if cursor.is_none() {
            sync_thread_summary(&mut thread, SummarySyncMode::Hydrate);
        }
        Ok((thread, page.has_more, page.next_cursor))
    }
}

fn apply_delivery_watermarks(messages: &mut [ChatMessage], delivered_id: &str, read_id: &str) {
    if delivered_id.is_empty() && read_id.is_empty() {
        return;
    }
    for m in messages.iter_mut() {
        if !m.is_outgoing || m.id.is_empty() {
            continue;
        }
        if !read_id.is_empty() && compare_ids(&m.id, read_id).is_some_and(|ord| ord.is_le()) {
            m.delivery = m.delivery.merge(DeliveryState::Read);
        } else if !delivered_id.is_empty()
            && compare_ids(&m.id, delivered_id).is_some_and(|ord| ord.is_le())
        {
            m.delivery = m.delivery.merge(DeliveryState::Delivered);
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]
mod tests {
    use super::*;
    use crate::models::{StoredMessage, StoredThread};
    use crate::threads::persist_threads;

    #[test]
    fn local_time_when_hydrating_seconds_and_milliseconds() {
        let mut store = MessageStore::open(":memory:").unwrap();
        store
            .upsert_thread(&StoredThread {
                thread_id: "thread-1".into(),
                name: "Example".into(),
                is_group: false,
                last_ts: 1793467800000,
            })
            .unwrap();
        for (id, ts) in [("msg-0001", 1793467800), ("msg-0002", 1793467800000)] {
            store
                .upsert_message(&StoredMessage {
                    msg_id: id.into(),
                    thread_id: "thread-1".into(),
                    sender_id: "user-1".into(),
                    sender_name: "Example".into(),
                    text: "hello".into(),
                    msg_type: "chat.text".into(),
                    ts,
                    is_outgoing: false,
                    raw_json: String::new(),
                    is_recalled: false,
                })
                .unwrap();
        }
        let mut threads = Vec::new();
        assert_eq!(store.hydrate_threads(&mut threads, 10).unwrap(), 2);
        let expected = alolite_common::clock::message_time(1793467800000);
        assert_eq!(threads[0].time, expected);
        for message in &threads[0].messages {
            assert_eq!(message.time, expected);
        }
        assert_eq!(
            store.messages_for("thread-1", 10).unwrap()[0].ts,
            1793467800
        );
    }

    #[test]
    fn unread_last_seen_id_is_monotonic_across_hydrate_and_persist_inv6() {
        let mut store = MessageStore::open(":memory:").unwrap();
        let mut unread = UnreadState::default();
        unread.advance_seen("100");
        unread.observe(&[ChatMessage {
            id: "105".into(),
            sender: "Alice".into(),
            text: "New msg".into(),
            ts: 1700000105,
            is_outgoing: false,
            ..Default::default()
        }]);
        assert_eq!(unread.count(), 1);

        let thread = Thread {
            id: "u_10".into(),
            name: "Alice".into(),
            unread,
            messages: vec![ChatMessage {
                id: "105".into(),
                sender: "Alice".into(),
                text: "New msg".into(),
                ts: 1700000105,
                is_outgoing: false,
                ..Default::default()
            }],
            ..Default::default()
        };
        persist_threads(&mut store, &[thread]).unwrap();

        store.mark_thread_seen("u_10", "105").unwrap();
        let mut restarted: Vec<Thread> = Vec::new();
        store.hydrate_threads(&mut restarted, 20).unwrap();
        assert_eq!(restarted.len(), 1);
        assert_eq!(restarted[0].unread.last_seen_id.as_deref(), Some("105")); // (INV-6)
        assert_eq!(restarted[0].unread.count(), 0);

        let mut older_unread = UnreadState::default();
        older_unread.advance_seen("90");
        let older_thread = Thread {
            id: "u_10".into(),
            name: "Alice".into(),
            unread: older_unread,
            ..Default::default()
        };
        persist_threads(&mut store, &[older_thread]).unwrap();

        let mut after_older: Vec<Thread> = Vec::new();
        store.hydrate_threads(&mut after_older, 20).unwrap();
        assert_eq!(after_older[0].unread.last_seen_id.as_deref(), Some("105")); // (INV-6)
    }

    #[test]
    fn delivery_watermarks_survive_hydrate_and_page_loads_monotonically() {
        let mut store = MessageStore::open(":memory:").unwrap();
        store
            .upsert_thread(&StoredThread {
                thread_id: "u_20".into(),
                name: "Bob".into(),
                is_group: false,
                last_ts: 1700000300,
            })
            .unwrap();
        for (id, ts, is_outgoing) in [
            ("100", 1700000100, true),
            ("105", 1700000200, false),
            ("110", 1700000300, true),
        ] {
            store
                .upsert_message(&StoredMessage {
                    msg_id: id.into(),
                    thread_id: "u_20".into(),
                    sender_id: if is_outgoing { "9999" } else { "u_20" }.into(),
                    sender_name: "User".into(),
                    text: format!("msg {id}"),
                    msg_type: "chat.text".into(),
                    ts,
                    is_outgoing,
                    raw_json: String::new(),
                    is_recalled: false,
                })
                .unwrap();
        }

        assert!(store
            .update_delivery_watermark("u_20", "110", DeliveryState::Delivered)
            .unwrap());
        assert!(store
            .update_delivery_watermark("u_20", "100", DeliveryState::Read)
            .unwrap());
        // Older Delivered watermark must not regress Read or overwrite newer Delivered.
        assert!(!store
            .update_delivery_watermark("u_20", "95", DeliveryState::Read)
            .unwrap());

        let mut threads = Vec::new();
        store.hydrate_threads(&mut threads, 20).unwrap();
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0].messages[0].delivery, DeliveryState::Read);
        assert_eq!(threads[0].messages[1].delivery, DeliveryState::Unknown);
        assert_eq!(threads[0].messages[2].delivery, DeliveryState::Delivered);

        let (page_thread, _, _) = store
            .hydrate_thread_page_readonly("u_20", false, None, 20)
            .unwrap();
        assert_eq!(page_thread.messages[0].delivery, DeliveryState::Read);
        assert_eq!(page_thread.messages[1].delivery, DeliveryState::Unknown);
        assert_eq!(page_thread.messages[2].delivery, DeliveryState::Delivered);
    }
}
