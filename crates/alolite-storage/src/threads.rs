use alolite_protocol::messaging::model::DeliveryState;
use alolite_protocol::messaging::unread::compare_ids;
use alolite_protocol::messaging::RecallPolicy;
use std::collections::{BTreeSet, HashMap};
use std::sync::LazyLock;

use anyhow::Result;
use rusqlite::{params, OptionalExtension};
use serde::Serialize;

use alolite_protocol::messaging::polling::PollState;
use alolite_protocol::messaging::threads::{is_generic_thread_name, Thread};
use alolite_protocol::messaging::unread::UnreadState;
use alolite_protocol::socket::WsQueueState;
use alolite_protocol::wire::strip_group_prefix;

pub(crate) use super::hydration::merge_unread_monotonic;
pub use super::hydration::HydrateRepairs;
use super::messages::MessageUpsertStmts;
pub use super::models::CachedMessageWireData;

use super::models::{MessageStore, StoredMessage, StoredThread};

const UNREAD_STATE_COLS: &str =
    "last_seen_id, unread_ids_json, mention_ids_json, is_marked_unread, is_muted, muted_until, last_seen_react_id";

const UPSERT_THREAD_GENERIC_SQL: &str = "INSERT INTO threads (thread_id, name, is_group, last_ts)
     VALUES (?1, ?2, ?3, ?4)
     ON CONFLICT(thread_id) DO UPDATE SET
         name = CASE WHEN trim(threads.name) = '' THEN excluded.name ELSE threads.name END,
         is_group = excluded.is_group,
         last_ts = MAX(COALESCE(last_ts, 0), excluded.last_ts)";

const UPSERT_THREAD_NAMED_SQL: &str = "INSERT INTO threads (thread_id, name, is_group, last_ts)
     VALUES (?1, ?2, ?3, ?4)
     ON CONFLICT(thread_id) DO UPDATE SET
         name = excluded.name,
         is_group = excluded.is_group,
         last_ts = MAX(COALESCE(last_ts, 0), excluded.last_ts)";

const WRITE_THREAD_UNREAD_SQL: &str = "UPDATE threads
     SET last_seen_id = ?2,
         unread_ids_json = ?3,
         mention_ids_json = ?4,
         is_marked_unread = ?5,
         is_muted = ?6,
         muted_until = ?7,
         last_seen_react_id = ?8
     WHERE thread_id = ?1";

const LOAD_SYNC_STATE_SQL: &str = "SELECT value FROM sync_state WHERE key = ?1";

const SAVE_SYNC_STATE_SQL: &str = "INSERT INTO sync_state (key, value) VALUES (?1, ?2)
     ON CONFLICT(key) DO UPDATE SET value = excluded.value";

static ALL_THREADS_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "SELECT {} FROM threads ORDER BY last_ts DESC",
        StoredThread::SELECT_COLS
    )
});

static LOAD_THREAD_UNREADS_SQL: LazyLock<String> =
    LazyLock::new(|| format!("SELECT thread_id, {UNREAD_STATE_COLS} FROM threads"));

static LOAD_THREAD_UNREAD_SINGLE_SQL: LazyLock<String> =
    LazyLock::new(|| format!("SELECT {UNREAD_STATE_COLS} FROM threads WHERE thread_id = ?1"));

static FIND_THREAD_META_EXACT_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "SELECT {} FROM threads WHERE thread_id = ?1",
        StoredThread::SELECT_COLS
    )
});

static FIND_THREAD_META_ALIAS_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "SELECT {} FROM threads
         WHERE is_group != 0 AND thread_id IN (?1, ?2, ?3, ?4)
         ORDER BY CASE thread_id
             WHEN ?1 THEN 0
             WHEN ?2 THEN 1
             WHEN ?3 THEN 2
             ELSE 3
         END
         LIMIT 1",
        StoredThread::SELECT_COLS
    )
});

fn is_newer_watermark(candidate: &str, current: &str) -> bool {
    if candidate.is_empty() {
        return false;
    }
    if current.is_empty() {
        return true;
    }
    compare_ids(candidate, current).is_some_and(|ord| ord.is_gt())
}

fn map_unread_state_row(row: &rusqlite::Row<'_>, offset: usize) -> rusqlite::Result<UnreadState> {
    let last_seen_id: Option<String> = row.get(offset)?;
    let unread_json: String = row.get(offset + 1).unwrap_or_else(|_| "[]".into());
    let mention_json: String = row.get(offset + 2).unwrap_or_else(|_| "[]".into());
    let marked_unread: i64 = row.get(offset + 3).unwrap_or(0);
    let muted: i64 = row.get(offset + 4).unwrap_or(0);
    let muted_until: Option<i64> = row.get(offset + 5)?;
    let last_seen_react_id: Option<String> = row.get(offset + 6)?;
    let unread_ids: BTreeSet<String> = serde_json::from_str(&unread_json).unwrap_or_default();
    let mention_ids: BTreeSet<String> = serde_json::from_str(&mention_json).unwrap_or_default();
    Ok(UnreadState {
        last_seen_id,
        unread_ids,
        mention_ids,
        muted: muted != 0,
        muted_until,
        marked_unread: marked_unread != 0,
        last_seen_react_id,
        unread_reaction: None,
        fresh: false,
        settings_fresh: false,
    })
}

pub(super) fn upsert_thread_on_conn(conn: &rusqlite::Connection, t: &StoredThread) -> Result<()> {
    // Guard against clobbering a real name already persisted in SQLite with `"Nhóm <gid>"` / `"Người dùng <uid>"`.
    let sql = if is_generic_thread_name(&t.name) {
        UPSERT_THREAD_GENERIC_SQL
    } else {
        UPSERT_THREAD_NAMED_SQL
    };
    let mut stmt = conn.prepare_cached(sql)?;
    stmt.execute(params![
        t.thread_id,
        t.name,
        i64::from(t.is_group),
        t.last_ts,
    ])?;
    Ok(())
}

impl MessageStore {
    pub fn delete_thread(&mut self, thread_id: &str) -> Result<()> {
        if thread_id.is_empty() {
            return Ok(());
        }
        self.delete_thread_aliases(&[thread_id.to_string()])
    }

    pub fn delete_thread_aliases(&mut self, aliases: &[String]) -> Result<()> {
        let non_empty: Vec<&str> = aliases
            .iter()
            .map(String::as_str)
            .filter(|id| !id.is_empty())
            .collect();
        if non_empty.is_empty() {
            return Ok(());
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        for id in non_empty {
            tx.execute("DELETE FROM messages WHERE thread_id = ?1", params![id])?;
            tx.execute("DELETE FROM threads WHERE thread_id = ?1", params![id])?;
            tx.execute(
                "DELETE FROM pending_mutations WHERE entity_id = ?1",
                params![id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn upsert_thread(&mut self, t: &StoredThread) -> Result<()> {
        upsert_thread_on_conn(&self.conn, t)
    }

    pub fn all_threads(&self) -> Result<Vec<StoredThread>> {
        let mut stmt = self.conn.prepare_cached(ALL_THREADS_SQL.as_str())?;
        let rows = stmt.query_map([], StoredThread::from_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn load_thread_unreads(&self) -> Result<HashMap<String, UnreadState>> {
        let mut stmt = self.conn.prepare_cached(LOAD_THREAD_UNREADS_SQL.as_str())?;
        let rows = stmt.query_map([], |row| {
            let thread_id: String = row.get(0)?;
            let state = map_unread_state_row(row, 1)?;
            Ok((thread_id, state))
        })?;
        let mut map = HashMap::new();
        for r in rows {
            let (tid, state) = r?;
            map.insert(tid, state);
        }
        Ok(map)
    }

    /// `INV-6`: `last_seen_id` is monotonic and never regresses to an older numeric ID.
    pub fn mark_thread_seen(&mut self, thread_id: &str, last_msg_id: &str) -> Result<()> {
        if thread_id.is_empty() {
            return Ok(());
        }
        let existing = self.load_thread_unread_single(thread_id)?;
        let mut state = existing.unwrap_or_default();
        if !last_msg_id.is_empty() {
            state.advance_seen(last_msg_id);
        }
        state.unread_ids.clear();
        state.mention_ids.clear();
        state.marked_unread = false;
        self.write_thread_unread(thread_id, &state)
    }

    /// `INV-6`: `last_seen_react_id` is monotonic and never regresses to an older numeric ID.
    pub fn mark_thread_reactions_seen(
        &mut self,
        thread_id: &str,
        last_react_id: &str,
    ) -> Result<()> {
        if thread_id.is_empty() || last_react_id.is_empty() {
            return Ok(());
        }
        let mut state = self
            .load_thread_unread_single(thread_id)?
            .unwrap_or_default();
        state.advance_seen_react(last_react_id);
        self.write_thread_unread(thread_id, &state)
    }

    pub fn set_thread_marked_unread(&mut self, thread_id: &str, marked_unread: bool) -> Result<()> {
        if thread_id.is_empty() {
            return Ok(());
        }
        let mut state = self
            .load_thread_unread_single(thread_id)?
            .unwrap_or_default();
        state.marked_unread = marked_unread;
        self.write_thread_unread(thread_id, &state)
    }

    fn resolve_existing_thread_id(&self, thread_id: &str, is_group: bool) -> Result<String> {
        Ok(self
            .find_thread_meta(thread_id, is_group)?
            .map_or_else(|| thread_id.to_string(), |st| st.thread_id))
    }

    pub fn set_thread_muted(
        &mut self,
        thread_id: &str,
        is_group: bool,
        muted: bool,
        muted_until: Option<i64>,
    ) -> Result<()> {
        if thread_id.is_empty() {
            return Ok(());
        }
        let target_id = self.resolve_existing_thread_id(thread_id, is_group)?;
        let mut state = self
            .load_thread_unread_single(&target_id)?
            .unwrap_or_default();
        state.muted = muted;
        state.muted_until = muted_until;
        self.write_thread_unread(&target_id, &state)
    }

    pub fn set_thread_archived(
        &mut self,
        thread_id: &str,
        is_group: bool,
        archived: bool,
    ) -> Result<()> {
        if thread_id.is_empty() {
            return Ok(());
        }
        let target_id = self.resolve_existing_thread_id(thread_id, is_group)?;
        self.conn.execute(
            "UPDATE threads SET is_archived = ?2 WHERE thread_id = ?1",
            params![target_id, i64::from(archived)],
        )?;
        Ok(())
    }

    pub fn load_archived_thread_ids(&self) -> Result<std::collections::HashSet<String>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT thread_id FROM threads WHERE is_archived != 0")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut out = std::collections::HashSet::new();
        for row in rows {
            out.insert(row?);
        }
        Ok(out)
    }

    pub(crate) fn load_thread_unread_single(&self, thread_id: &str) -> Result<Option<UnreadState>> {
        let mut stmt = self
            .conn
            .prepare_cached(LOAD_THREAD_UNREAD_SINGLE_SQL.as_str())?;
        stmt.query_row(params![thread_id], |row| map_unread_state_row(row, 0))
            .optional()
            .map_err(Into::into)
    }

    pub(crate) fn load_delivery_watermarks(&self) -> Result<HashMap<String, (String, String)>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT thread_id, delivered_msg_id, read_msg_id
             FROM threads
             WHERE delivered_msg_id <> '' OR read_msg_id <> ''",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                (
                    row.get::<_, String>(1).unwrap_or_default(),
                    row.get::<_, String>(2).unwrap_or_default(),
                ),
            ))
        })?;
        let mut out = HashMap::new();
        for row in rows {
            let (tid, pair) = row?;
            out.insert(tid, pair);
        }
        Ok(out)
    }

    pub(crate) fn load_delivery_watermark_single(
        &self,
        thread_id: &str,
    ) -> Result<Option<(String, String)>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT delivered_msg_id, read_msg_id FROM threads WHERE thread_id = ?1",
        )?;
        stmt.query_row(params![thread_id], |row| {
            Ok((
                row.get::<_, String>(0).unwrap_or_default(),
                row.get::<_, String>(1).unwrap_or_default(),
            ))
        })
        .optional()
        .map_err(Into::into)
    }

    pub fn update_delivery_watermark(
        &mut self,
        thread_id: &str,
        msg_id: &str,
        delivery: DeliveryState,
    ) -> Result<bool> {
        if thread_id.is_empty()
            || msg_id.is_empty()
            || !matches!(delivery, DeliveryState::Delivered | DeliveryState::Read)
        {
            return Ok(false);
        }
        super::db::with_immediate_tx_on_conn(&self.conn, |conn| {
            conn.execute(
                "INSERT OR IGNORE INTO threads (thread_id, name, is_group, last_ts)
                 VALUES (?1, '', 0, 0)",
                params![thread_id],
            )?;
            let (cur_delivered, cur_read): (String, String) = conn
                .query_row(
                    "SELECT delivered_msg_id, read_msg_id FROM threads WHERE thread_id = ?1",
                    params![thread_id],
                    |row| {
                        Ok((
                            row.get::<_, String>(0).unwrap_or_default(),
                            row.get::<_, String>(1).unwrap_or_default(),
                        ))
                    },
                )
                .unwrap_or_default();

            let next_delivered = if is_newer_watermark(msg_id, &cur_delivered) {
                msg_id
            } else {
                &cur_delivered
            };
            let next_read =
                if delivery == DeliveryState::Read && is_newer_watermark(msg_id, &cur_read) {
                    msg_id
                } else {
                    &cur_read
                };

            if next_delivered == cur_delivered && next_read == cur_read {
                return Ok(false);
            }

            conn.execute(
                "UPDATE threads
                 SET delivered_msg_id = ?2,
                     read_msg_id = ?3
                 WHERE thread_id = ?1",
                params![thread_id, next_delivered, next_read],
            )?;
            Ok(true)
        })
    }

    fn write_thread_unread(&self, thread_id: &str, state: &UnreadState) -> Result<()> {
        write_thread_unread_on_conn(&self.conn, thread_id, state)
    }

    fn load_sync_state_json<T: serde::de::DeserializeOwned>(
        &self,
        key: &str,
        log_tag: &str,
    ) -> Result<Option<T>> {
        let mut stmt = self.conn.prepare_cached(LOAD_SYNC_STATE_SQL)?;
        let raw: Option<String> = stmt.query_row([key], |row| row.get(0)).optional()?;
        Ok(raw.and_then(|s| match serde_json::from_str::<T>(&s) {
            Ok(val) => Some(val),
            Err(e) => {
                alolite_common::logger::log_error(log_tag, &e.to_string());
                None
            }
        }))
    }

    pub fn load_poll_state(&self) -> Result<Option<PollState>> {
        self.load_sync_state_json("poll_state", "storage::load_poll_state")
    }

    pub fn load_ws_queue_state(&self) -> Result<Option<WsQueueState>> {
        self.load_sync_state_json("ws_queue_state", "storage::load_ws_queue_state")
    }

    pub fn load_archived_list_version(&self) -> Result<i64> {
        Ok(self
            .load_sync_state_json::<i64>(
                "archived_list_version",
                "storage::load_archived_list_version",
            )?
            .unwrap_or(0))
    }

    pub fn save_archived_list_version(&self, version: i64) -> Result<()> {
        save_sync_state_json_on_conn(&self.conn, "archived_list_version", &version.max(0))
    }

    pub(crate) fn find_thread_meta(
        &self,
        thread_id: &str,
        is_group: bool,
    ) -> Result<Option<StoredThread>> {
        let mut exact_stmt = self
            .conn
            .prepare_cached(FIND_THREAD_META_EXACT_SQL.as_str())?;
        let exact = exact_stmt
            .query_row(params![thread_id], StoredThread::from_row)
            .optional()?;
        if exact.is_some() || !is_group {
            return Ok(exact);
        }

        let clean = strip_group_prefix(thread_id).trim();
        let g_lower = format!("g{clean}");
        let g_upper = format!("G{clean}");
        let group_prefixed = format!("group_{clean}");
        let mut alias_stmt = self
            .conn
            .prepare_cached(FIND_THREAD_META_ALIAS_SQL.as_str())?;
        alias_stmt
            .query_row(
                params![clean, g_lower, g_upper, group_prefixed],
                StoredThread::from_row,
            )
            .optional()
            .map_err(Into::into)
    }
}

fn write_thread_unread_on_conn(
    conn: &rusqlite::Connection,
    thread_id: &str,
    state: &UnreadState,
) -> Result<()> {
    let unread_json = serde_json::to_string(&state.unread_ids)?;
    let mention_json = serde_json::to_string(&state.mention_ids)?;
    let mut stmt = conn.prepare_cached(WRITE_THREAD_UNREAD_SQL)?;
    stmt.execute(params![
        thread_id,
        state.last_seen_id,
        unread_json,
        mention_json,
        i64::from(state.marked_unread),
        i64::from(state.muted),
        state.muted_until,
        state.last_seen_react_id,
    ])?;
    Ok(())
}

fn save_sync_state_json_on_conn<T: Serialize>(
    conn: &rusqlite::Connection,
    key: &str,
    value: &T,
) -> Result<()> {
    let json = serde_json::to_string(value)?;
    let mut stmt = conn.prepare_cached(SAVE_SYNC_STATE_SQL)?;
    stmt.execute(params![key, json])?;
    Ok(())
}

pub fn persist_threads(store: &mut MessageStore, threads: &[Thread]) -> Result<usize> {
    persist_threads_with_policy(store, threads, RecallPolicy::Overwrite)
}

pub fn persist_threads_with_policy(
    store: &mut MessageStore,
    threads: &[Thread],
    policy: RecallPolicy,
) -> Result<usize> {
    persist_threads_with_poll_state_and_policy(store, threads, None, policy)
}

/// `INV-6`: `last_seen_id` stays monotonic and `PollState` commits in the same SQLite transaction.
pub fn persist_threads_with_poll_state(
    store: &mut MessageStore,
    threads: &[Thread],
    poll_state: Option<&PollState>,
) -> Result<usize> {
    persist_threads_with_poll_state_and_policy(store, threads, poll_state, RecallPolicy::Overwrite)
}

/// `INV-6`: `last_seen_id` stays monotonic and `PollState` commits in the same SQLite transaction.
pub fn persist_threads_with_poll_state_and_policy(
    store: &mut MessageStore,
    threads: &[Thread],
    poll_state: Option<&PollState>,
    policy: RecallPolicy,
) -> Result<usize> {
    persist_threads_with_sync_state(store, threads, "poll_state", poll_state, policy)
}

/// `INV-6`: `last_seen_id` stays monotonic and `WsQueueState` commits in the same SQLite transaction.
pub fn persist_threads_with_ws_state(
    store: &mut MessageStore,
    threads: &[Thread],
    ws_state: Option<&WsQueueState>,
) -> Result<usize> {
    persist_threads_with_ws_state_and_policy(store, threads, ws_state, RecallPolicy::Overwrite)
}

/// `INV-6`: `last_seen_id` stays monotonic and `WsQueueState` commits in the same SQLite transaction.
pub fn persist_threads_with_ws_state_and_policy(
    store: &mut MessageStore,
    threads: &[Thread],
    ws_state: Option<&WsQueueState>,
    policy: RecallPolicy,
) -> Result<usize> {
    persist_threads_with_sync_state(store, threads, "ws_queue_state", ws_state, policy)
}

fn persist_threads_with_sync_state<T: Serialize>(
    store: &mut MessageStore,
    threads: &[Thread],
    state_key: &str,
    sync_state: Option<&T>,
    policy: RecallPolicy,
) -> Result<usize> {
    store.with_immediate_tx(|store| {
        let count = if threads.is_empty() {
            0
        } else {
            persist_threads_inner(store, threads, policy)?
        };
        if let Some(st) = sync_state {
            save_sync_state_json_on_conn(&store.conn, state_key, st)?;
        }
        Ok(count)
    })
}

fn is_bare_default_unread(u: &UnreadState) -> bool {
    u.last_seen_id.is_none()
        && u.last_seen_react_id.is_none()
        && u.unread_reaction.is_none()
        && u.unread_ids.is_empty()
        && u.mention_ids.is_empty()
        && !u.marked_unread
        && !u.muted
        && !u.fresh
        && !u.settings_fresh
}

fn persist_threads_inner(
    store: &mut MessageStore,
    threads: &[Thread],
    policy: RecallPolicy,
) -> Result<usize> {
    let mut new_count = 0;
    let needs_unreads = threads.iter().any(|t| !is_bare_default_unread(&t.unread));
    let existing_unreads = if needs_unreads {
        store.load_thread_unreads().unwrap_or_default()
    } else {
        HashMap::new()
    };
    let mut msg_stmts = MessageUpsertStmts::prepare(&store.conn)?;
    for t in threads {
        let last_ts = t
            .messages
            .iter()
            .filter(|m| m.text != "sendBubbleMessage")
            .map(|m| m.ts)
            .max()
            .unwrap_or(0);
        let st = StoredThread {
            thread_id: t.id.clone(),
            name: t.name.clone(),
            is_group: t.is_group,
            last_ts,
        };
        upsert_thread_on_conn(&store.conn, &st)?;

        // Preserve existing SQLite UnreadState when a caller (e.g. archive ingest) passes Default::default().
        if !is_bare_default_unread(&t.unread) {
            match existing_unreads.get(&t.id) {
                Some(existing) => {
                    let mut merged = existing.clone();
                    if merge_unread_monotonic(&mut merged, &t.unread) {
                        write_thread_unread_on_conn(&store.conn, &t.id, &merged)?;
                    }
                }
                None => {
                    let mut merged = UnreadState::default();
                    merge_unread_monotonic(&mut merged, &t.unread);
                    write_thread_unread_on_conn(&store.conn, &t.id, &merged)?;
                }
            }
        }

        for m in t.messages.iter().filter(|m| m.text != "sendBubbleMessage") {
            let mut sm = StoredMessage::from(m);
            sm.thread_id = t.id.clone();
            if sm.msg_id.is_empty() {
                sm.msg_id = format!("{}_{}", t.id, sm.ts);
            }
            if msg_stmts.upsert_with_policy(&sm, policy)? {
                new_count += 1;
            }
        }
    }
    Ok(new_count)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]
mod tests {
    use super::*;
    use alolite_protocol::messaging::ChatMessage;

    #[test]
    fn test_persist_threads_and_upsert_thread() {
        let mut store = MessageStore::open(":memory:").unwrap();

        let t1 = Thread {
            id: "123".into(),
            name: "Alice".into(),
            is_group: false,
            messages: vec![ChatMessage {
                id: "m_1".into(),
                sender: "Alice".into(),
                text: "Hi".into(),
                time: "10:00".into(),
                is_outgoing: false,
                ts: 1000,
                ..Default::default()
            }],
            ..Default::default()
        };

        let t2 = Thread {
            id: "456".into(),
            name: "Nhóm bạn".into(),
            is_group: true,
            messages: vec![
                ChatMessage {
                    id: "m_2".into(),
                    sender: "Bob".into(),
                    text: "Alo".into(),
                    time: "10:01".into(),
                    is_outgoing: false,
                    ts: 2000,
                    ..Default::default()
                },
                ChatMessage {
                    id: "m_skip".into(),
                    sender: "Tôi".into(),
                    text: "sendBubbleMessage".into(),
                    time: "10:02".into(),
                    is_outgoing: true,
                    ts: 3000,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        let new_msgs = persist_threads(&mut store, &[t1, t2]).unwrap();
        assert_eq!(new_msgs, 2);

        let threads = store.all_threads().unwrap();
        assert_eq!(threads.len(), 2);
        assert_eq!(threads[0].thread_id, "456");
        assert_eq!(threads[0].last_ts, 2000);
        assert!(threads[0].is_group);

        assert_eq!(threads[1].thread_id, "123");
        assert_eq!(threads[1].last_ts, 1000);
        assert!(!threads[1].is_group);
    }

    #[test]
    fn upsert_thread_preserves_real_name_when_incoming_is_generic() {
        let mut store = MessageStore::open(":memory:").unwrap();
        store
            .upsert_thread(&StoredThread {
                thread_id: "123456".into(),
                name: "Team AloLite".into(),
                is_group: true,
                last_ts: 1000,
            })
            .unwrap();

        store
            .upsert_thread(&StoredThread {
                thread_id: "123456".into(),
                name: "Nhóm 123456".into(),
                is_group: true,
                last_ts: 2000,
            })
            .unwrap();

        let threads = store.all_threads().unwrap();
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0].name, "Team AloLite");
        assert_eq!(threads[0].last_ts, 2000);

        store
            .upsert_thread(&StoredThread {
                thread_id: "123456".into(),
                name: "Team AloLite V2".into(),
                is_group: true,
                last_ts: 3000,
            })
            .unwrap();

        let threads = store.all_threads().unwrap();
        assert_eq!(threads[0].name, "Team AloLite V2");
    }

    #[test]
    fn unread_cursor_and_poll_state_commit_atomically_inv6() {
        let mut store = MessageStore::open(":memory:").unwrap();
        let ps = PollState {
            last_action_id: "999888777".into(),
            last_action_id_other: "111222333".into(),
            ..Default::default()
        };

        let mut t = Thread {
            id: "g_55".into(),
            name: "Core".into(),
            is_group: true,
            messages: vec![ChatMessage {
                id: "500".into(),
                sender: "Bob".into(),
                text: "Hello".into(),
                ts: 1700000500,
                is_outgoing: false,
                ..Default::default()
            }],
            ..Default::default()
        };
        t.unread.advance_seen("500");

        persist_threads_with_poll_state(&mut store, &[t], Some(&ps)).unwrap();

        let loaded_ps = store.load_poll_state().unwrap().unwrap();
        assert_eq!(loaded_ps.last_action_id, "999888777"); // (INV-6)
        assert_eq!(loaded_ps.last_action_id_other, "111222333");
    }

    #[test]
    fn ws_queue_state_persists_atomically_and_roundtrips() {
        let mut store = MessageStore::open(":memory:").unwrap();
        assert_eq!(store.load_ws_queue_state().unwrap(), None);

        let mut ws = WsQueueState::default();
        ws.update_from_payload(
            510,
            1,
            &serde_json::json!({
                "data": {
                    "lastActionId": "14762018147282",
                    "queueStatus": {
                        "510_1": { "lastId": "14762018147282", "ids": ["14762018147282"] }
                    }
                }
            }),
        );

        let t = Thread {
            id: "peer_ws".into(),
            name: "Alice".into(),
            messages: vec![ChatMessage {
                id: "14762018147282".into(),
                sender: "Alice".into(),
                text: "Realtime".into(),
                ts: 1700000900,
                is_outgoing: false,
                ..Default::default()
            }],
            ..Default::default()
        };

        let inserted = persist_threads_with_ws_state(&mut store, &[t], Some(&ws)).unwrap();
        assert_eq!(inserted, 1);

        let loaded_ws = store.load_ws_queue_state().unwrap().unwrap();
        assert_eq!(loaded_ws, ws);
        assert_eq!(
            loaded_ws.cursor_for(510, 1).0,
            serde_json::json!("14762018147282")
        );
    }

    #[test]
    fn find_thread_meta_resolves_group_prefixes_via_primary_key_index() {
        let mut store = MessageStore::open_in_memory().unwrap();
        store
            .upsert_thread(&StoredThread {
                thread_id: "g778899".into(),
                name: "Platform Group".into(),
                is_group: true,
                last_ts: 5000,
            })
            .unwrap();
        store
            .upsert_thread(&StoredThread {
                thread_id: "778899".into(),
                name: "Direct Contact".into(),
                is_group: false,
                last_ts: 4000,
            })
            .unwrap();

        // Exact match takes precedence, while group alias probes ignore non-group rows.
        let direct = store.find_thread_meta("778899", false).unwrap().unwrap();
        assert_eq!(direct.name, "Direct Contact");

        let by_group_prefix = store
            .find_thread_meta("group_778899", true)
            .unwrap()
            .unwrap();
        assert_eq!(by_group_prefix.thread_id, "g778899");
        assert_eq!(by_group_prefix.name, "Platform Group");

        let by_upper_prefix = store.find_thread_meta("G778899", true).unwrap().unwrap();
        assert_eq!(by_upper_prefix.thread_id, "g778899");

        // Verify EXPLAIN QUERY PLAN uses the primary key index rather than a full table scan.
        let plan_sql = format!(
            "EXPLAIN QUERY PLAN SELECT {} FROM threads
             WHERE is_group != 0 AND thread_id IN (?1, ?2, ?3, ?4)
             ORDER BY CASE thread_id WHEN ?1 THEN 0 WHEN ?2 THEN 1 WHEN ?3 THEN 2 ELSE 3 END
             LIMIT 1",
            StoredThread::SELECT_COLS
        );
        let mut stmt = store.conn.prepare(&plan_sql).unwrap();
        let plans: Vec<String> = stmt
            .query_map(
                params!["778899", "g778899", "G778899", "group_778899"],
                |r| r.get(3),
            )
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        let joined = plans.join(" | ");
        assert!(
            joined.contains("SEARCH threads USING INDEX sqlite_autoindex_threads_1"),
            "expected PK index search in query plan, got: {joined}"
        );
    }

    #[test]
    fn delete_thread_aliases_is_idempotent_and_clears_messages_across_aliases() {
        let mut store = MessageStore::open(":memory:").unwrap();
        let now = 1_700_000_100_000;
        store
            .upsert_thread(&StoredThread {
                thread_id: "g555001".into(),
                name: "Dev Group".into(),
                is_group: true,
                last_ts: now,
            })
            .unwrap();
        store
            .upsert_thread(&StoredThread {
                thread_id: "800002".into(),
                name: "Keep Peer".into(),
                is_group: false,
                last_ts: now,
            })
            .unwrap();
        store
            .upsert_message(&StoredMessage {
                msg_id: "m-1".into(),
                thread_id: "g555001".into(),
                sender_id: "800004".into(),
                sender_name: "Alice".into(),
                text: "hello".into(),
                msg_type: "webchat".into(),
                ts: now,
                is_outgoing: false,
                raw_json: "{}".into(),
                is_recalled: false,
            })
            .unwrap();
        store
            .upsert_message(&StoredMessage {
                msg_id: "m-keep".into(),
                thread_id: "800002".into(),
                sender_id: "800002".into(),
                sender_name: "Peer".into(),
                text: "stay".into(),
                msg_type: "webchat".into(),
                ts: now,
                is_outgoing: false,
                raw_json: "{}".into(),
                is_recalled: false,
            })
            .unwrap();

        let aliases = vec!["555001".into(), "g555001".into(), "group_555001".into()];
        store.delete_thread_aliases(&aliases).unwrap();
        // Second call must be a clean no-op (idempotent local removal).
        store.delete_thread_aliases(&aliases).unwrap();

        assert!(store.messages_for("g555001", 10).unwrap().is_empty());
        let remaining = store.all_threads().unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].thread_id, "800002");
        assert_eq!(store.messages_for("800002", 10).unwrap().len(), 1);
    }
}
