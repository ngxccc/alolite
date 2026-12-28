use std::sync::LazyLock;

use anyhow::Result;
use rusqlite::{params, CachedStatement, Connection, OptionalExtension};

use super::models::{MessageCursor, MessagePage, MessageStore, StoredMessage, StoredThread};
use super::threads::upsert_thread_on_conn;
use alolite_common::strip_vn_diacritics;
use alolite_protocol::messaging::{RecallPolicy, RECALLED_PLACEHOLDER};

const INSERT_MESSAGE_SQL: &str = "INSERT OR IGNORE INTO messages (msg_id, thread_id, sender_id, sender_name, text, msg_type, ts, is_outgoing, raw_json, text_folded, sender_name_folded, is_recalled, client_msg_id)
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)";

// Guard with `IS NOT` so idempotent re-upserts with identical content skip disk writes and FTS5 update triggers.
const UPDATE_MESSAGE_SQL: &str = "UPDATE messages
     SET raw_json = ?1, msg_type = ?2, text = ?4, text_folded = ?5, sender_name = ?6, sender_name_folded = ?7,
         client_msg_id = CASE WHEN ?8 <> '' THEN ?8 ELSE client_msg_id END
     WHERE msg_id = ?3
       AND is_recalled = 0
       AND (raw_json IS NOT ?1 OR msg_type IS NOT ?2 OR text IS NOT ?4 OR text_folded IS NOT ?5 OR sender_name IS NOT ?6 OR sender_name_folded IS NOT ?7 OR (?8 <> '' AND client_msg_id IS NOT ?8))";

const UPDATE_MESSAGE_RECALL_PRESERVE_SQL: &str = "UPDATE messages
     SET is_recalled = 1
     WHERE msg_id = ?1 AND is_recalled = 0";

const UPDATE_MESSAGE_RECALL_OVERWRITE_SQL: &str = "UPDATE messages
     SET is_recalled = 1, msg_type = 'chat.undo', text = ?2, text_folded = ?3, raw_json = ''
     WHERE msg_id = ?1
       AND (is_recalled = 0 OR msg_type IS NOT 'chat.undo' OR text IS NOT ?2 OR text_folded IS NOT ?3 OR raw_json <> '')";

const FIND_MESSAGE_ID_BY_CLIENT_ID_SQL: &str = "SELECT msg_id
     FROM messages
     WHERE msg_id = ?2 AND thread_id = ?1
     UNION ALL
     SELECT msg_id
     FROM messages
     WHERE thread_id = ?1 AND client_msg_id = ?2 AND client_msg_id <> ''
     LIMIT 1";

static FIND_MESSAGE_BY_ID_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "SELECT {}
         FROM messages
         WHERE thread_id = ?1 AND msg_id = ?2
         LIMIT 1",
        StoredMessage::SELECT_COLS
    )
});

static FIND_MESSAGE_BY_CLIENT_ID_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "SELECT {}
         FROM messages
         WHERE thread_id = ?1 AND client_msg_id = ?2 AND client_msg_id <> ''
         ORDER BY ts DESC
         LIMIT 1",
        StoredMessage::SELECT_COLS
    )
});

const MESSAGE_COUNT_SQL: &str = "SELECT count(*) FROM messages";

const OLDEST_MSG_ID_SQL: &str = "SELECT msg_id FROM messages
     WHERE thread_id = ?1 AND msg_id <> '' AND msg_id NOT GLOB '*[^0-9]*'
     ORDER BY ts ASC LIMIT 1";

static SEARCH_MESSAGES_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "SELECT {}
         FROM messages_fts
         JOIN messages m ON m.rowid = messages_fts.rowid
         WHERE messages_fts MATCH ?1
           AND (?3 = 1 OR m.is_recalled = 0)
           AND m.msg_type NOT IN ('chat.list.action', 'MSG_OA')
         ORDER BY m.ts DESC
         LIMIT ?2",
        StoredMessage::SELECT_COLS_QUALIFIED
    )
});

static MESSAGES_PAGE_LATEST_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "SELECT {}
         FROM messages
         WHERE thread_id = ?1
         ORDER BY ts DESC, msg_id DESC
         LIMIT ?2",
        StoredMessage::SELECT_COLS
    )
});

static MESSAGES_PAGE_BEFORE_TUPLE_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "SELECT {}
         FROM messages
         WHERE thread_id = ?1 AND (ts, msg_id) < (?2, ?3)
         ORDER BY ts DESC, msg_id DESC
         LIMIT ?4",
        StoredMessage::SELECT_COLS
    )
});

static MESSAGES_PAGE_BEFORE_TS_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "SELECT {}
         FROM messages
         WHERE thread_id = ?1 AND ts < ?2
         ORDER BY ts DESC, msg_id DESC
         LIMIT ?3",
        StoredMessage::SELECT_COLS
    )
});

pub(super) struct MessageUpsertStmts<'conn> {
    insert: CachedStatement<'conn>,
    update: CachedStatement<'conn>,
    recall_preserve: CachedStatement<'conn>,
    recall_overwrite: CachedStatement<'conn>,
    find_by_client_id: CachedStatement<'conn>,
}

impl<'conn> MessageUpsertStmts<'conn> {
    pub(super) fn prepare(conn: &'conn Connection) -> Result<Self> {
        Ok(Self {
            insert: conn.prepare_cached(INSERT_MESSAGE_SQL)?,
            update: conn.prepare_cached(UPDATE_MESSAGE_SQL)?,
            recall_preserve: conn.prepare_cached(UPDATE_MESSAGE_RECALL_PRESERVE_SQL)?,
            recall_overwrite: conn.prepare_cached(UPDATE_MESSAGE_RECALL_OVERWRITE_SQL)?,
            find_by_client_id: conn.prepare_cached(FIND_MESSAGE_ID_BY_CLIENT_ID_SQL)?,
        })
    }

    pub(super) fn upsert_with_policy(
        &mut self,
        msg: &StoredMessage,
        policy: RecallPolicy,
    ) -> Result<bool> {
        let is_recalled = msg.is_recalled
            || matches!(msg.msg_type.as_str(), "chat.undo" | "undo" | "31")
            || msg.text.trim() == RECALLED_PLACEHOLDER;
        // For incoming recalls, resolve an existing row by client_message_id (or msg_id alias)
        // before inserting so cliMsgId-only recalls update the original row instead of duplicating it.
        if is_recalled {
            let mut matched_id: Option<String> = None;
            let mut candidates: Vec<String> = Vec::new();
            if !msg.msg_id.is_empty() {
                candidates.push(msg.msg_id.clone());
            }
            if let Some(cid) = msg.client_message_id() {
                if !cid.is_empty() && !candidates.contains(&cid) {
                    candidates.push(cid);
                }
            }
            for cand in &candidates {
                if let Ok(found) = self
                    .find_by_client_id
                    .query_row(params![msg.thread_id, cand], |row| row.get::<_, String>(0))
                {
                    matched_id = Some(found);
                    break;
                }
            }
            if let Some(target_msg_id) = matched_id {
                match policy {
                    RecallPolicy::Preserve => {
                        self.recall_preserve.execute(params![target_msg_id])?;
                    }
                    RecallPolicy::Overwrite => {
                        let placeholder_folded = strip_vn_diacritics(RECALLED_PLACEHOLDER);
                        self.recall_overwrite.execute(params![
                            target_msg_id,
                            RECALLED_PLACEHOLDER,
                            placeholder_folded,
                        ])?;
                    }
                }
                return Ok(false);
            }
        }
        let text_folded = strip_vn_diacritics(&msg.text);
        let sender_name_folded = strip_vn_diacritics(&msg.sender_name);
        let client_msg_id = msg.client_message_id().unwrap_or_default();
        let rows = self.insert.execute(params![
            msg.msg_id,
            msg.thread_id,
            msg.sender_id,
            msg.sender_name,
            msg.text,
            msg.msg_type,
            msg.ts,
            i64::from(msg.is_outgoing),
            msg.raw_json,
            text_folded,
            sender_name_folded,
            i64::from(is_recalled),
            client_msg_id,
        ])?;
        if rows == 0 {
            if is_recalled {
                match policy {
                    RecallPolicy::Preserve => {
                        self.recall_preserve.execute(params![msg.msg_id])?;
                    }
                    RecallPolicy::Overwrite => {
                        let placeholder_folded = strip_vn_diacritics(RECALLED_PLACEHOLDER);
                        self.recall_overwrite.execute(params![
                            msg.msg_id,
                            RECALLED_PLACEHOLDER,
                            placeholder_folded,
                        ])?;
                    }
                }
            } else if !msg.raw_json.is_empty() {
                self.update.execute(params![
                    msg.raw_json,
                    msg.msg_type,
                    msg.msg_id,
                    msg.text,
                    text_folded,
                    msg.sender_name,
                    sender_name_folded,
                    client_msg_id,
                ])?;
            }
        }
        Ok(rows > 0)
    }
}

fn upsert_messages_on_conn(
    conn: &Connection,
    msgs: &[StoredMessage],
    policy: RecallPolicy,
) -> Result<usize> {
    if msgs.is_empty() {
        return Ok(0);
    }
    let mut stmts = MessageUpsertStmts::prepare(conn)?;
    let mut inserted = 0usize;
    for msg in msgs {
        if stmts.upsert_with_policy(msg, policy)? {
            inserted += 1;
        }
    }
    Ok(inserted)
}

impl MessageStore {
    /// Inserts a message strictly with `INSERT OR IGNORE` (`replace = false`), preserving any
    /// existing local row verbatim (`INV-4`). Returns `true` only when a new row was inserted.
    pub fn insert_message_if_absent(&mut self, msg: &StoredMessage) -> Result<bool> {
        let is_recalled = msg.is_recalled
            || matches!(msg.msg_type.as_str(), "chat.undo" | "undo" | "31")
            || msg.text.trim() == RECALLED_PLACEHOLDER;
        let text_folded = strip_vn_diacritics(&msg.text);
        let sender_name_folded = strip_vn_diacritics(&msg.sender_name);
        let client_msg_id = msg.client_message_id().unwrap_or_default();
        let rows = self
            .conn
            .prepare_cached(INSERT_MESSAGE_SQL)?
            .execute(params![
                msg.msg_id,
                msg.thread_id,
                msg.sender_id,
                msg.sender_name,
                msg.text,
                msg.msg_type,
                msg.ts,
                i64::from(msg.is_outgoing),
                msg.raw_json,
                text_folded,
                sender_name_folded,
                i64::from(is_recalled),
                client_msg_id,
            ])?;
        Ok(rows > 0)
    }

    /// Resolves a single message in `thread_id` by indexed `msg_id` or `client_msg_id`
    /// without scanning recent thread history or calling `json_extract`.
    pub fn find_message_by_id_or_client_id(
        &self,
        thread_id: &str,
        msg_id: &str,
        client_msg_id: &str,
    ) -> Result<Option<StoredMessage>> {
        if !msg_id.is_empty() {
            let mut stmt = self.conn.prepare_cached(&FIND_MESSAGE_BY_ID_SQL)?;
            if let Some(found) = stmt
                .query_row(params![thread_id, msg_id], StoredMessage::from_row)
                .optional()?
            {
                return Ok(Some(found));
            }
        }
        if !client_msg_id.is_empty() {
            let mut stmt = self.conn.prepare_cached(&FIND_MESSAGE_BY_CLIENT_ID_SQL)?;
            if let Some(found) = stmt
                .query_row(params![thread_id, client_msg_id], StoredMessage::from_row)
                .optional()?
            {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    pub fn upsert_message(&mut self, msg: &StoredMessage) -> Result<bool> {
        self.upsert_message_with_policy(msg, RecallPolicy::Overwrite)
    }

    pub fn upsert_message_with_policy(
        &mut self,
        msg: &StoredMessage,
        policy: RecallPolicy,
    ) -> Result<bool> {
        let mut stmts = MessageUpsertStmts::prepare(&self.conn)?;
        stmts.upsert_with_policy(msg, policy)
    }

    /// Upserts a batch of messages in one `BEGIN IMMEDIATE` transaction (`INV-4`).
    /// Returns the number of newly inserted rows.
    pub fn upsert_messages_batch(&mut self, msgs: &[StoredMessage]) -> Result<usize> {
        if msgs.is_empty() {
            return Ok(0);
        }
        #[cfg(feature = "tracy")]
        let _tracy_span =
            tracing::info_span!("db.upsert_messages_batch", count = msgs.len()).entered();
        self.with_immediate_tx(|store| {
            upsert_messages_on_conn(&store.conn, msgs, RecallPolicy::Overwrite)
        })
    }

    /// Upserts threads and messages in a single `BEGIN IMMEDIATE` transaction (`INV-4`).
    /// Returns the number of newly inserted message rows.
    pub fn batch_upsert_threads_and_messages(
        &mut self,
        threads: &[StoredThread],
        messages: &[StoredMessage],
    ) -> Result<usize> {
        if threads.is_empty() && messages.is_empty() {
            return Ok(0);
        }
        #[cfg(feature = "tracy")]
        let _tracy_span = tracing::info_span!(
            "db.batch_upsert_threads_and_messages",
            threads = threads.len(),
            messages = messages.len()
        )
        .entered();
        self.with_immediate_tx(|store| {
            for t in threads {
                upsert_thread_on_conn(&store.conn, t)?;
            }
            upsert_messages_on_conn(&store.conn, messages, RecallPolicy::Overwrite)
        })
    }

    pub fn mark_message_recalled(
        &mut self,
        aliases: &[String],
        msg_id: &str,
        ts: i64,
        policy: RecallPolicy,
    ) -> Result<usize> {
        let placeholder_folded = strip_vn_diacritics(RECALLED_PLACEHOLDER);
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut updated = 0usize;
        if !msg_id.is_empty() {
            updated = match policy {
                RecallPolicy::Preserve => {
                    tx.execute(UPDATE_MESSAGE_RECALL_PRESERVE_SQL, params![msg_id])?
                }
                RecallPolicy::Overwrite => tx.execute(
                    UPDATE_MESSAGE_RECALL_OVERWRITE_SQL,
                    params![msg_id, RECALLED_PLACEHOLDER, placeholder_folded],
                )?,
            };
        }
        if updated == 0 && ts > 0 {
            for alias in aliases.iter().filter(|a| !a.is_empty()) {
                updated += match (policy, msg_id.is_empty()) {
                    (RecallPolicy::Preserve, true) => tx.execute(
                        "UPDATE messages SET is_recalled = 1 WHERE thread_id = ?1 AND ts = ?2 AND is_recalled = 0",
                        params![alias, ts],
                    )?,
                    (RecallPolicy::Preserve, false) => tx.execute(
                        "UPDATE messages SET is_recalled = 1 WHERE thread_id = ?1 AND ts = ?2 AND msg_id = '' AND is_recalled = 0",
                        params![alias, ts],
                    )?,
                    (RecallPolicy::Overwrite, true) => tx.execute(
                        "UPDATE messages SET is_recalled = 1, msg_type = 'chat.undo', text = ?3, text_folded = ?4, raw_json = '' WHERE thread_id = ?1 AND ts = ?2",
                        params![alias, ts, RECALLED_PLACEHOLDER, placeholder_folded],
                    )?,
                    (RecallPolicy::Overwrite, false) => tx.execute(
                        "UPDATE messages SET is_recalled = 1, msg_type = 'chat.undo', text = ?3, text_folded = ?4, raw_json = '' WHERE thread_id = ?1 AND ts = ?2 AND msg_id = ''",
                        params![alias, ts, RECALLED_PLACEHOLDER, placeholder_folded],
                    )?,
                };
            }
        }
        tx.commit()?;
        Ok(updated)
    }

    pub fn message_count(&self) -> Result<usize> {
        let mut stmt = self.conn.prepare_cached(MESSAGE_COUNT_SQL)?;
        let count: i64 = stmt.query_row([], |r| r.get(0))?;
        Ok(usize::try_from(count).unwrap_or(0))
    }

    pub fn delete_message(&mut self, thread_id: &str, msg_id: &str, ts: i64) -> Result<()> {
        let aliases = if thread_id.is_empty() {
            Vec::new()
        } else {
            vec![thread_id.to_string()]
        };
        self.delete_message_aliases(&aliases, msg_id, ts)
    }

    pub fn delete_message_aliases(
        &mut self,
        aliases: &[String],
        msg_id: &str,
        ts: i64,
    ) -> Result<()> {
        let mut affected_threads: Vec<String> =
            aliases.iter().filter(|a| !a.is_empty()).cloned().collect();

        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;

        let mut deleted_by_id = 0usize;
        if !msg_id.is_empty() {
            {
                let mut stmt =
                    tx.prepare("SELECT DISTINCT thread_id FROM messages WHERE msg_id = ?1")?;
                let owners = stmt.query_map(params![msg_id], |row| row.get::<_, String>(0))?;
                for owner in owners {
                    let tid = owner?;
                    if !tid.is_empty() && !affected_threads.contains(&tid) {
                        affected_threads.push(tid);
                    }
                }
            }
            deleted_by_id =
                tx.execute("DELETE FROM messages WHERE msg_id = ?1", params![msg_id])?;
        }

        if deleted_by_id == 0 && ts > 0 {
            for alias in aliases.iter().filter(|a| !a.is_empty()) {
                if msg_id.is_empty() {
                    tx.execute(
                        "DELETE FROM messages WHERE thread_id = ?1 AND ts = ?2",
                        params![alias, ts],
                    )?;
                } else {
                    tx.execute(
                        "DELETE FROM messages WHERE thread_id = ?1 AND ts = ?2 AND msg_id = ''",
                        params![alias, ts],
                    )?;
                }
            }
        }

        for tid in &affected_threads {
            if !msg_id.is_empty() {
                if let Ok((unread_json, mention_json)) = tx.query_row(
                    "SELECT unread_ids_json, mention_ids_json FROM threads WHERE thread_id = ?1",
                    params![tid],
                    |row| {
                        Ok((
                            row.get::<_, String>(0).unwrap_or_default(),
                            row.get::<_, String>(1).unwrap_or_default(),
                        ))
                    },
                ) {
                    let filter_json = |raw: &str| -> String {
                        let mut ids: Vec<String> = serde_json::from_str(raw).unwrap_or_default();
                        ids.retain(|id| id != msg_id);
                        serde_json::to_string(&ids).unwrap_or_else(|_| "[]".into())
                    };
                    let new_unread = filter_json(&unread_json);
                    let new_mention = filter_json(&mention_json);
                    tx.execute(
                        "UPDATE threads
                         SET last_ts = COALESCE((SELECT MAX(ts) FROM messages WHERE thread_id = ?1), 0),
                             unread_ids_json = ?2,
                             mention_ids_json = ?3
                         WHERE thread_id = ?1",
                        params![tid, new_unread, new_mention],
                    )?;
                    continue;
                }
            }
            tx.execute(
                "UPDATE threads
                 SET last_ts = COALESCE((SELECT MAX(ts) FROM messages WHERE thread_id = ?1), 0)
                 WHERE thread_id = ?1",
                params![tid],
            )?;
        }

        tx.commit()?;
        Ok(())
    }

    pub fn search_messages(&self, query: &str, limit: usize) -> Result<Vec<StoredMessage>> {
        self.search_messages_filtered(query, limit, true)
    }

    pub fn search_messages_filtered(
        &self,
        query: &str,
        limit: usize,
        include_recalled: bool,
    ) -> Result<Vec<StoredMessage>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let Some(match_expr) = build_fts5_match_query(query) else {
            return Ok(Vec::new());
        };
        let sql_limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut stmt = self.conn.prepare_cached(SEARCH_MESSAGES_SQL.as_str())?;
        let rows = stmt.query_map(
            params![match_expr, sql_limit, i64::from(include_recalled)],
            StoredMessage::from_row,
        )?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Skips local IDs (`out_*`, `{thread}_{ts}`) because the server rejects them as cursors.
    pub fn oldest_msg_id(&self, thread_id: &str) -> Option<String> {
        self.conn
            .prepare_cached(OLDEST_MSG_ID_SQL)
            .ok()?
            .query_row(params![thread_id], |row| row.get(0))
            .ok()
    }

    /// Returns up to `limit` messages strictly older than `cursor` (or newest if `None`),
    /// ordered chronologically (`ts ASC, msg_id ASC`) with `has_more` and `next_cursor`.
    pub fn messages_page(
        &self,
        thread_id: &str,
        cursor: Option<&MessageCursor>,
        limit: usize,
    ) -> Result<MessagePage> {
        if limit == 0 {
            return Ok(MessagePage {
                messages: Vec::new(),
                has_more: false,
                next_cursor: None,
            });
        }
        let fetch_limit = limit.saturating_add(1).min(i64::MAX as usize) as i64;
        let mut list = Vec::with_capacity(limit.min(512).saturating_add(1));
        let query = MessagesPageQuery::build(thread_id, cursor, fetch_limit);
        query.query_rows(&self.conn, StoredMessage::from_row, &mut list)?;

        let has_more = list.len() > limit;
        if has_more {
            list.truncate(limit);
        }
        list.reverse();
        let next_cursor = if has_more {
            list.first().map(|m| MessageCursor {
                before_ts: m.ts,
                before_msg_id: Some(m.msg_id.clone()),
            })
        } else {
            None
        };

        Ok(MessagePage {
            messages: list,
            has_more,
            next_cursor,
        })
    }

    pub fn messages_before(
        &self,
        thread_id: &str,
        before_ts: i64,
        before_msg_id: Option<&str>,
        limit: usize,
    ) -> Result<MessagePage> {
        let cursor = MessageCursor {
            before_ts,
            before_msg_id: before_msg_id.map(str::to_string),
        };
        self.messages_page(thread_id, Some(&cursor), limit)
    }

    pub fn messages_for(&self, thread_id: &str, limit: usize) -> Result<Vec<StoredMessage>> {
        Ok(self.messages_page(thread_id, None, limit)?.messages)
    }

    pub fn get_message_by_id(&self, msg_id: &str) -> Result<Option<StoredMessage>> {
        if msg_id.is_empty() {
            return Ok(None);
        }
        let sql = format!(
            "SELECT {} FROM messages WHERE msg_id = ?1 LIMIT 1",
            StoredMessage::SELECT_COLS
        );
        let mut stmt = self.conn.prepare_cached(&sql)?;
        stmt.query_row(params![msg_id], StoredMessage::from_row)
            .optional()
            .map_err(Into::into)
    }

    #[doc(hidden)]
    pub fn explain_messages_page_plan(
        &self,
        thread_id: &str,
        cursor: Option<&MessageCursor>,
        limit: usize,
    ) -> Result<Vec<String>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let fetch_limit = limit.saturating_add(1).min(i64::MAX as usize) as i64;
        let query = MessagesPageQuery::build(thread_id, cursor, fetch_limit);
        query.explain_plan(&self.conn)
    }
}

enum MessagesPageQuery<'a> {
    Latest {
        thread_id: &'a str,
        fetch_limit: i64,
    },
    BeforeTuple {
        thread_id: &'a str,
        before_ts: i64,
        before_msg_id: &'a str,
        fetch_limit: i64,
    },
    BeforeTs {
        thread_id: &'a str,
        before_ts: i64,
        fetch_limit: i64,
    },
}

impl<'a> MessagesPageQuery<'a> {
    fn build(thread_id: &'a str, cursor: Option<&'a MessageCursor>, fetch_limit: i64) -> Self {
        match cursor {
            None => Self::Latest {
                thread_id,
                fetch_limit,
            },
            Some(c) => match c.before_msg_id.as_deref().filter(|id| !id.is_empty()) {
                Some(before_msg_id) => Self::BeforeTuple {
                    thread_id,
                    before_ts: c.before_ts,
                    before_msg_id,
                    fetch_limit,
                },
                None => Self::BeforeTs {
                    thread_id,
                    before_ts: c.before_ts,
                    fetch_limit,
                },
            },
        }
    }

    fn sql(&self) -> &'static str {
        match self {
            Self::Latest { .. } => MESSAGES_PAGE_LATEST_SQL.as_str(),
            Self::BeforeTuple { .. } => MESSAGES_PAGE_BEFORE_TUPLE_SQL.as_str(),
            Self::BeforeTs { .. } => MESSAGES_PAGE_BEFORE_TS_SQL.as_str(),
        }
    }

    fn exec_stmt<T, F>(
        &self,
        stmt: &mut rusqlite::Statement<'_>,
        f: F,
        out: &mut Vec<T>,
    ) -> Result<()>
    where
        F: FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
    {
        let rows = match *self {
            Self::Latest {
                thread_id,
                fetch_limit,
            } => stmt.query_map(params![thread_id, fetch_limit], f)?,
            Self::BeforeTuple {
                thread_id,
                before_ts,
                before_msg_id,
                fetch_limit,
            } => stmt.query_map(params![thread_id, before_ts, before_msg_id, fetch_limit], f)?,
            Self::BeforeTs {
                thread_id,
                before_ts,
                fetch_limit,
            } => stmt.query_map(params![thread_id, before_ts, fetch_limit], f)?,
        };
        for r in rows {
            out.push(r?);
        }
        Ok(())
    }

    fn query_rows<T, F>(&self, conn: &rusqlite::Connection, f: F, out: &mut Vec<T>) -> Result<()>
    where
        F: FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
    {
        let mut stmt = conn.prepare_cached(self.sql())?;
        self.exec_stmt(&mut stmt, f, out)
    }

    fn explain_plan(&self, conn: &rusqlite::Connection) -> Result<Vec<String>> {
        let sql = format!("EXPLAIN QUERY PLAN {}", self.sql());
        let mut stmt = conn.prepare(&sql)?;
        let mut plan = Vec::new();
        self.exec_stmt(&mut stmt, |r| r.get::<_, String>(3), &mut plan)?;
        Ok(plan)
    }
}

fn build_fts5_match_query(query: &str) -> Option<String> {
    let folded = strip_vn_diacritics(query);
    let mut terms = Vec::new();
    for raw_tok in folded.split_whitespace() {
        let cleaned: String = raw_tok
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '_' {
                    c
                } else {
                    ' '
                }
            })
            .collect();
        for part in cleaned.split_whitespace() {
            if !part.is_empty() {
                terms.push(format!("\"{part}\"*"));
            }
        }
    }
    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::StoredThread;
    use alolite_protocol::messaging::Thread;

    #[test]
    fn delete_message_updates_last_ts_cleans_unread_and_protects_same_ts_siblings() {
        let mut store = MessageStore::open(":memory:").unwrap();
        store
            .upsert_thread(&StoredThread {
                thread_id: "t1".into(),
                name: "Alice".into(),
                is_group: false,
                last_ts: 2000,
            })
            .unwrap();
        store
            .conn
            .execute(
                "UPDATE threads SET unread_ids_json = ?1, mention_ids_json = ?2 WHERE thread_id = 't1'",
                params![r#"["m1","m2"]"#, r#"["m2"]"#],
            )
            .unwrap();

        for (id, text, ts) in [
            ("m1", "older", 1000),
            ("m2", "newest", 2000),
            ("m3", "same-ts-sibling", 2000),
        ] {
            store
                .upsert_message(&StoredMessage {
                    msg_id: id.into(),
                    thread_id: "t1".into(),
                    sender_id: "u1".into(),
                    sender_name: "Alice".into(),
                    text: text.into(),
                    msg_type: "chat.text".into(),
                    ts,
                    is_outgoing: false,
                    raw_json: String::new(),
                    is_recalled: false,
                })
                .unwrap();
        }

        // Unknown non-empty msg_id must NOT delete siblings that share the same ts
        store.delete_message("t1", "nonexistent", 2000).unwrap();
        assert_eq!(store.messages_for("t1", 10).unwrap().len(), 3);

        // Deleting older message preserves last_ts = 2000
        store.delete_message("t1", "m1", 1000).unwrap();
        assert_eq!(store.all_threads().unwrap()[0].last_ts, 2000);

        // Deleting m2 removes m2 from messages and from SQLite unread/mention JSON, keeping m3
        store.delete_message("t1", "m2", 2000).unwrap();
        let remaining = store.messages_for("t1", 10).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].msg_id, "m3");

        let mut hydrated = vec![Thread {
            id: "t1".into(),
            ..Default::default()
        }];
        store.hydrate_threads(&mut hydrated, 10).unwrap();
        assert!(!hydrated[0].unread.unread_ids.contains("m2"));
        assert!(!hydrated[0].unread.mention_ids.contains("m2"));
        assert!(!hydrated[0].unread.unread_ids.contains("m1"));

        // Deleting last remaining message resets last_ts to 0
        store.delete_message("t1", "m3", 2000).unwrap();
        assert_eq!(store.all_threads().unwrap()[0].last_ts, 0);
        assert!(store.messages_for("t1", 10).unwrap().is_empty());
    }

    #[test]
    fn delete_message_empty_msg_id_falls_back_to_thread_and_ts() {
        let mut store = MessageStore::open(":memory:").unwrap();
        store
            .upsert_thread(&StoredThread {
                thread_id: "t2".into(),
                name: "Bob".into(),
                is_group: false,
                last_ts: 3000,
            })
            .unwrap();
        store
            .upsert_message(&StoredMessage {
                msg_id: String::new(),
                thread_id: "t2".into(),
                sender_id: "0".into(),
                sender_name: "Me".into(),
                text: "local only".into(),
                msg_type: "chat.text".into(),
                ts: 3000,
                is_outgoing: true,
                raw_json: String::new(),
                is_recalled: false,
            })
            .unwrap();

        store.delete_message("t2", "", 3000).unwrap();
        assert!(store.messages_for("t2", 10).unwrap().is_empty());
        assert_eq!(store.all_threads().unwrap()[0].last_ts, 0);
    }

    #[test]
    fn fts5_search_folds_vietnamese_diacritics_and_handles_special_syntax() {
        let mut store = MessageStore::open(":memory:").unwrap();
        store
            .upsert_message(&StoredMessage {
                msg_id: "vn1".into(),
                thread_id: "t1".into(),
                sender_id: "u1".into(),
                sender_name: "Đặng Minh Ngọc".into(),
                text: "Họp dự án đặc biệt lúc 9h".into(),
                msg_type: "chat.text".into(),
                ts: 1000,
                is_outgoing: false,
                raw_json: String::new(),
                is_recalled: false,
            })
            .unwrap();
        store
            .upsert_message(&StoredMessage {
                msg_id: "vn2".into(),
                thread_id: "t1".into(),
                sender_id: "u2".into(),
                sender_name: "Trần An".into(),
                text: "Kiểm tra OR (AND) foo-bar".into(),
                msg_type: "chat.text".into(),
                ts: 2000,
                is_outgoing: true,
                raw_json: String::new(),
                is_recalled: false,
            })
            .unwrap();

        // Unaccented + d-stroke search
        assert_eq!(
            store.search_messages("du an dac biet", 10).unwrap().len(),
            1
        );
        assert_eq!(store.search_messages("ĐẶC BIỆT", 10).unwrap().len(), 1);
        // Sender name folded search
        assert_eq!(
            store.search_messages("dang minh ngoc", 10).unwrap().len(),
            1
        );
        // FTS5 operator / punctuation safety
        assert_eq!(
            store
                .search_messages("OR (AND) \"foo-bar\"", 10)
                .unwrap()
                .len(),
            1
        );
        assert!(store.search_messages("!!! ??? ***", 10).unwrap().is_empty());
        // NFD decomposed query matches NFC stored message
        assert_eq!(
            store
                .search_messages("ho\u{0323}p du\u{031b}\u{0323} a\u{0301}n", 10)
                .unwrap()
                .len(),
            1
        );
        // Prefix & FTS5 special operators (NOT, NEAR, col:term)
        assert_eq!(store.search_messages("dac bi", 10).unwrap().len(), 1);
        assert!(store
            .search_messages("NOT NEAR text:hop", 10)
            .unwrap()
            .is_empty());
        // LIMIT 0 short-circuit and unbounded limit safety
        assert!(store.search_messages("hop", 0).unwrap().is_empty());
        assert_eq!(store.search_messages("hop", usize::MAX).unwrap().len(), 1);

        // Verify EXPLAIN QUERY PLAN uses messages_fts virtual table index
        let plan: String = store
            .conn
            .query_row(
                "EXPLAIN QUERY PLAN
                 SELECT m.msg_id FROM messages_fts
                 JOIN messages m ON m.rowid = messages_fts.rowid
                 WHERE messages_fts MATCH ?1
                 ORDER BY m.ts DESC LIMIT 10",
                params!["\"hop\"*"],
                |r| r.get(3),
            )
            .unwrap();
        assert!(
            plan.contains("messages_fts"),
            "expected FTS5 index scan in query plan, got: {plan}"
        );
    }

    #[test]
    fn fts5_search_orders_by_ts_desc_and_respects_limit() {
        let mut store = MessageStore::open(":memory:").unwrap();
        for (id, ts) in [("m1", 1000), ("m2", 3000), ("m3", 2000)] {
            store
                .upsert_message(&StoredMessage {
                    msg_id: id.into(),
                    thread_id: "t1".into(),
                    sender_id: "u1".into(),
                    sender_name: "An".into(),
                    text: "Tin nhắn mẫu".into(),
                    msg_type: "chat.text".into(),
                    ts,
                    is_outgoing: false,
                    raw_json: String::new(),
                    is_recalled: false,
                })
                .unwrap();
        }
        let hits = store.search_messages("tin nhan mau", 2).unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].msg_id, "m2");
        assert_eq!(hits[1].msg_id, "m3");
    }

    #[test]
    fn fts5_syncs_with_insert_update_delete_and_delete_thread() {
        let mut store = MessageStore::open(":memory:").unwrap();
        store
            .upsert_thread(&StoredThread {
                thread_id: "t1".into(),
                name: "Nhóm".into(),
                is_group: true,
                last_ts: 2000,
            })
            .unwrap();
        store
            .upsert_message(&StoredMessage {
                msg_id: "m1".into(),
                thread_id: "t1".into(),
                sender_id: "u1".into(),
                sender_name: "Lê Dũng".into(),
                text: "Nội dung cũ".into(),
                msg_type: "chat.text".into(),
                ts: 1000,
                is_outgoing: false,
                raw_json: r#"{"v":1}"#.into(),
                is_recalled: false,
            })
            .unwrap();
        store
            .upsert_message(&StoredMessage {
                msg_id: "m2".into(),
                thread_id: "t1".into(),
                sender_id: "u1".into(),
                sender_name: "Lê Dũng".into(),
                text: "Tin nhắn thứ hai".into(),
                msg_type: "chat.text".into(),
                ts: 2000,
                is_outgoing: false,
                raw_json: String::new(),
                is_recalled: false,
            })
            .unwrap();

        // Update via duplicate msg_id with non-empty raw_json updates FTS index
        store
            .upsert_message(&StoredMessage {
                msg_id: "m1".into(),
                thread_id: "t1".into(),
                sender_id: "u1".into(),
                sender_name: "Lê Dũng".into(),
                text: "Nội dung mới cập nhật".into(),
                msg_type: "chat.text".into(),
                ts: 1000,
                is_outgoing: false,
                raw_json: r#"{"v":2}"#.into(),
                is_recalled: false,
            })
            .unwrap();
        assert!(store.search_messages("noi dung cu", 10).unwrap().is_empty());
        assert_eq!(store.search_messages("moi cap nhat", 10).unwrap().len(), 1);

        // Delete single message removes from FTS
        store.delete_message("t1", "m1", 1000).unwrap();
        assert!(store
            .search_messages("moi cap nhat", 10)
            .unwrap()
            .is_empty());

        // Delete thread removes remaining messages from FTS
        store.delete_thread("t1").unwrap();
        assert!(store.search_messages("thu hai", 10).unwrap().is_empty());
    }

    #[test]
    fn fts5_migration_v2_to_v3_backfills_existing_messages() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("v2_legacy.db");
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE messages (
                    msg_id TEXT PRIMARY KEY,
                    thread_id TEXT NOT NULL,
                    sender_id TEXT,
                    sender_name TEXT,
                    text TEXT,
                    msg_type TEXT,
                    ts INTEGER,
                    is_outgoing INTEGER,
                    raw_json TEXT
                );
                CREATE TABLE threads (
                    thread_id TEXT PRIMARY KEY,
                    name TEXT,
                    is_group INTEGER,
                    last_ts INTEGER
                );
                INSERT INTO messages (msg_id, thread_id, sender_id, sender_name, text, msg_type, ts, is_outgoing, raw_json)
                VALUES ('old1', 't1', 'u1', 'Phạm Đức', 'Dữ liệu lịch sử tiếng Việt', 'chat.text', 1234, 0, '');
                INSERT INTO messages (msg_id, thread_id, sender_id, sender_name, text, msg_type, ts, is_outgoing, raw_json)
                VALUES ('old_null', 't1', 'u1', NULL, NULL, 'chat.text', 1235, 0, '');
                PRAGMA user_version = 2;",
            )
            .unwrap();
        }

        let store = MessageStore::open_unencrypted_rw_for_test(&db_path).unwrap();
        let ver: i64 = store
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, crate::CURRENT_SCHEMA_VERSION);
        let hits = store
            .search_messages("du lieu lich su tieng viet", 10)
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].msg_id, "old1");
    }

    #[test]
    fn fts5_search_p95_under_10ms_on_100k_messages() {
        let mut store = MessageStore::open(":memory:").unwrap();
        let tx = store.conn.transaction().unwrap();
        {
            let mut stmt = tx
                .prepare(
                    "INSERT INTO messages (msg_id, thread_id, sender_id, sender_name, text, msg_type, ts, is_outgoing, raw_json, text_folded, sender_name_folded)
                     VALUES (?1, 't_bench', 'u1', ?2, ?3, 'chat.text', ?4, 0, '', ?5, ?6)",
                )
                .unwrap();
            for i in 0..100_000i64 {
                let (sender, text) = if i % 5000 == 0 {
                    (
                        "Đỗ Minh Quân",
                        "Báo cáo tổng kết quý bốn đặc biệt quan trọng",
                    )
                } else {
                    (
                        "Nguyễn Văn A",
                        "Tin nhắn trao đổi công việc hàng ngày bình thường",
                    )
                };
                let sf = strip_vn_diacritics(sender);
                let tf = strip_vn_diacritics(text);
                stmt.execute(params![
                    format!("b_{i}"),
                    sender,
                    text,
                    1_700_000_000_000 + i,
                    tf,
                    sf
                ])
                .unwrap();
            }
        }
        tx.commit().unwrap();

        let mut latencies_ms = Vec::with_capacity(20);
        for _ in 0..20 {
            let start = std::time::Instant::now();
            let hits = store
                .search_messages("tong ket quy bon dac biet", 50)
                .unwrap();
            let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
            assert_eq!(hits.len(), 20);
            latencies_ms.push(elapsed_ms);
        }
        latencies_ms.sort_by(|a, b| a.total_cmp(b));
        let p95 = latencies_ms[(latencies_ms.len() * 95) / 100 - 1];
        assert!(
            p95 < 10.0,
            "expected FTS5 p95 < 10 ms on 100k rows, got {p95:.3} ms"
        );
    }

    #[test]
    fn messages_page_paginates_full_history_with_same_ts_tie_breaking() {
        let mut store = MessageStore::open(":memory:").unwrap();
        let rows = [
            ("m01", 1000),
            ("m02", 2000),
            ("m03", 2000),
            ("m04", 2000),
            ("m05", 3000),
            ("m06", 4000),
            ("m07", 5000),
        ];
        for (id, ts) in rows {
            store
                .upsert_message(&StoredMessage {
                    msg_id: id.into(),
                    thread_id: "t-page".into(),
                    sender_id: "u1".into(),
                    sender_name: "Alice".into(),
                    text: format!("msg {id}"),
                    msg_type: "chat.text".into(),
                    ts,
                    is_outgoing: false,
                    raw_json: String::new(),
                    is_recalled: false,
                })
                .unwrap();
        }
        // Unrelated thread must not bleed into pages
        store
            .upsert_message(&StoredMessage {
                msg_id: "other-1".into(),
                thread_id: "t-other".into(),
                sender_id: "u2".into(),
                sender_name: "Bob".into(),
                text: "other".into(),
                msg_type: "chat.text".into(),
                ts: 2500,
                is_outgoing: false,
                raw_json: String::new(),
                is_recalled: false,
            })
            .unwrap();

        let p1 = store.messages_page("t-page", None, 3).unwrap();
        assert_eq!(
            p1.messages
                .iter()
                .map(|m| m.msg_id.as_str())
                .collect::<Vec<_>>(),
            vec!["m05", "m06", "m07"]
        );
        assert!(p1.has_more);
        assert_eq!(
            p1.next_cursor,
            Some(MessageCursor {
                before_ts: 3000,
                before_msg_id: Some("m05".into()),
            })
        );

        let p2 = store
            .messages_page("t-page", p1.next_cursor.as_ref(), 2)
            .unwrap();
        assert_eq!(
            p2.messages
                .iter()
                .map(|m| m.msg_id.as_str())
                .collect::<Vec<_>>(),
            vec!["m03", "m04"]
        );
        assert!(p2.has_more);
        assert_eq!(
            p2.next_cursor,
            Some(MessageCursor {
                before_ts: 2000,
                before_msg_id: Some("m03".into()),
            })
        );

        let p3 = store
            .messages_page("t-page", p2.next_cursor.as_ref(), 3)
            .unwrap();
        assert_eq!(
            p3.messages
                .iter()
                .map(|m| m.msg_id.as_str())
                .collect::<Vec<_>>(),
            vec!["m01", "m02"]
        );
        assert!(!p3.has_more);
        assert_eq!(p3.next_cursor, None);
    }

    #[test]
    fn messages_page_ts_only_cursor_and_edge_cases() {
        let mut store = MessageStore::open(":memory:").unwrap();
        for (id, ts) in [("m1", 1000), ("m2", 2000), ("m3", 3000)] {
            store
                .upsert_message(&StoredMessage {
                    msg_id: id.into(),
                    thread_id: "t-ts".into(),
                    sender_id: "u1".into(),
                    sender_name: "Alice".into(),
                    text: id.into(),
                    msg_type: "chat.text".into(),
                    ts,
                    is_outgoing: false,
                    raw_json: String::new(),
                    is_recalled: false,
                })
                .unwrap();
        }

        let page = store.messages_before("t-ts", 3000, None, 10).unwrap();
        assert_eq!(
            page.messages
                .iter()
                .map(|m| m.msg_id.as_str())
                .collect::<Vec<_>>(),
            vec!["m1", "m2"]
        );
        assert!(!page.has_more);
        assert_eq!(page.next_cursor, None);

        let zero = store.messages_page("t-ts", None, 0).unwrap();
        assert!(zero.messages.is_empty());
        assert!(!zero.has_more);
        assert_eq!(zero.next_cursor, None);

        let missing = store.messages_page("t-missing", None, 50).unwrap();
        assert!(missing.messages.is_empty());
        assert!(!missing.has_more);
        assert_eq!(missing.next_cursor, None);
    }

    #[test]
    fn messages_page_query_plan_uses_composite_index_without_temp_btree() {
        let store = MessageStore::open(":memory:").unwrap();
        let queries = [
            "EXPLAIN QUERY PLAN
             SELECT msg_id, thread_id, sender_id, sender_name, text, msg_type, ts, is_outgoing, raw_json
             FROM messages
             WHERE thread_id = 't1'
             ORDER BY ts DESC, msg_id DESC
             LIMIT 51",
            "EXPLAIN QUERY PLAN
             SELECT msg_id, thread_id, sender_id, sender_name, text, msg_type, ts, is_outgoing, raw_json
             FROM messages
             WHERE thread_id = 't1' AND ts < 5000
             ORDER BY ts DESC, msg_id DESC
             LIMIT 51",
            "EXPLAIN QUERY PLAN
             SELECT msg_id, thread_id, sender_id, sender_name, text, msg_type, ts, is_outgoing, raw_json
             FROM messages
             WHERE thread_id = 't1' AND (ts, msg_id) < (5000, 'm500')
             ORDER BY ts DESC, msg_id DESC
             LIMIT 51",
        ];

        for sql in queries {
            let mut stmt = store.conn.prepare(sql).unwrap();
            let details: Vec<String> = stmt
                .query_map([], |row| row.get::<_, String>(3))
                .unwrap()
                .map(|r| r.unwrap())
                .collect();
            let joined = details.join(" | ");
            assert!(
                joined.contains("idx_messages_thread_ts_id"),
                "expected idx_messages_thread_ts_id in plan, got: {joined}"
            );
            assert!(
                !joined.to_ascii_uppercase().contains("TEMP B-TREE"),
                "unexpected TEMP B-TREE in plan: {joined}"
            );
            assert!(
                !joined.to_ascii_uppercase().contains("SCAN MESSAGES"),
                "unexpected full table scan in plan: {joined}"
            );
        }
    }

    #[test]
    fn test_insert_twice_returns_false() {
        let mut store = MessageStore::open(":memory:").unwrap();
        let msg = StoredMessage {
            msg_id: "m_1001".into(),
            thread_id: "thread_1".into(),
            sender_id: "u_1".into(),
            sender_name: "Alice".into(),
            text: "Hello".into(),
            msg_type: "chat.text".into(),
            ts: 1700000000,
            is_outgoing: false,
            raw_json: String::new(),
            is_recalled: false,
        };

        assert!(store.upsert_message(&msg).unwrap());
        assert!(!store.upsert_message(&msg).unwrap()); // (INV-4)

        let loaded = store.messages_for("thread_1", 10).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].text, "Hello");
    }

    #[test]
    fn test_messages_for_returns_ordered_rows() {
        let mut store = MessageStore::open(":memory:").unwrap();
        for i in 1..=5 {
            store
                .upsert_message(&StoredMessage {
                    msg_id: format!("m_{i}"),
                    thread_id: "t_test".into(),
                    sender_id: "u_1".into(),
                    sender_name: "Alice".into(),
                    text: format!("msg {i}"),
                    msg_type: "chat.text".into(),
                    ts: 1000 + i,
                    is_outgoing: false,
                    raw_json: String::new(),
                    is_recalled: false,
                })
                .unwrap();
        }

        let loaded = store.messages_for("t_test", 3).unwrap();
        assert_eq!(loaded.len(), 3);
        assert_eq!(loaded[0].msg_id, "m_3");
        assert_eq!(loaded[1].msg_id, "m_4");
        assert_eq!(loaded[2].msg_id, "m_5");
    }

    #[test]
    fn oldest_msg_id_skips_local_ids_and_last_ts_never_goes_back() {
        let mut store = MessageStore::open(":memory:").unwrap();

        let thread_id = "t_oldest_order";
        let msgs = [
            ("out_client_001", 1000_i64),
            ("1002", 1002),
            ("1005", 1005),
            ("t_oldest_order_1003", 1003),
            ("1001", 1001),
        ];
        for (id, ts) in msgs {
            store
                .upsert_message(&StoredMessage {
                    msg_id: id.into(),
                    thread_id: thread_id.into(),
                    sender_id: "u_1".into(),
                    sender_name: "User".into(),
                    text: "t".into(),
                    msg_type: "chat.text".into(),
                    ts,
                    is_outgoing: false,
                    raw_json: String::new(),
                    is_recalled: false,
                })
                .unwrap();
        }

        assert_eq!(store.oldest_msg_id(thread_id).as_deref(), Some("1001"));

        store
            .upsert_thread(&StoredThread {
                thread_id: thread_id.into(),
                name: "Topic".into(),
                is_group: false,
                last_ts: 5000,
            })
            .unwrap();

        store
            .upsert_thread(&StoredThread {
                thread_id: thread_id.into(),
                name: "Topic Renamed".into(),
                is_group: false,
                last_ts: 2000,
            })
            .unwrap();

        let all = store.all_threads().unwrap();
        let loaded = all.iter().find(|t| t.thread_id == thread_id).unwrap();
        assert_eq!(loaded.name, "Topic Renamed");
        assert_eq!(loaded.last_ts, 5000);
    }

    #[test]
    fn delete_thread_and_search_messages_work() {
        let mut store = MessageStore::open(":memory:").unwrap();
        let t = StoredThread {
            thread_id: "t_del".into(),
            name: "Hội thoại xóa".into(),
            is_group: false,
            last_ts: 1000,
        };
        store.upsert_thread(&t).unwrap();
        store
            .upsert_message(&StoredMessage {
                msg_id: "m_del_1".into(),
                thread_id: "t_del".into(),
                sender_id: "u_1".into(),
                sender_name: "Ngọc".into(),
                text: "Cần tìm kiếm keyword đặc biệt".into(),
                msg_type: "chat.text".into(),
                ts: 1000,
                is_outgoing: false,
                raw_json: String::new(),
                is_recalled: false,
            })
            .unwrap();

        let hits = store.search_messages("keyword đặc biệt", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].msg_id, "m_del_1");

        let name_hits = store.search_messages("ngọc", 10).unwrap();
        assert_eq!(name_hits.len(), 1);

        store.delete_thread("t_del").unwrap();
        assert!(store.messages_for("t_del", 10).unwrap().is_empty());
        assert!(!store
            .all_threads()
            .unwrap()
            .iter()
            .any(|th| th.thread_id == "t_del"));
        assert!(store
            .search_messages("keyword đặc biệt", 10)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn batch_upsert_is_idempotent_and_refreshes_raw_json_inv4() {
        let mut store = MessageStore::open_in_memory().unwrap();
        let threads = vec![StoredThread {
            thread_id: "t_batch".into(),
            name: "Batch".into(),
            is_group: false,
            last_ts: 2000,
        }];
        let initial = vec![
            StoredMessage {
                msg_id: "bm_1".into(),
                thread_id: "t_batch".into(),
                sender_id: "u1".into(),
                sender_name: "Alice".into(),
                text: "first".into(),
                msg_type: "chat.text".into(),
                ts: 1000,
                is_outgoing: false,
                raw_json: String::new(),
                is_recalled: false,
            },
            StoredMessage {
                msg_id: "bm_2".into(),
                thread_id: "t_batch".into(),
                sender_id: "u1".into(),
                sender_name: "Alice".into(),
                text: "second".into(),
                msg_type: "chat.text".into(),
                ts: 2000,
                is_outgoing: false,
                raw_json: String::new(),
                is_recalled: false,
            },
        ];

        assert_eq!(
            store
                .batch_upsert_threads_and_messages(&threads, &initial)
                .unwrap(),
            2
        );
        assert_eq!(store.message_count().unwrap(), 2);

        // Re-delivery with non-empty raw_json updates metadata without inserting duplicates (INV-4).
        let updated = vec![StoredMessage {
            raw_json: r#"{"client_message_id":"cli_bm1"}"#.into(),
            ..initial[0].clone()
        }];
        assert_eq!(
            store
                .batch_upsert_threads_and_messages(&[], &updated)
                .unwrap(),
            0
        );
        assert_eq!(store.message_count().unwrap(), 2);
        let loaded = store.messages_for("t_batch", 10).unwrap();
        assert_eq!(loaded[0].client_message_id().as_deref(), Some("cli_bm1"));
    }

    #[test]
    fn upsert_messages_batch_is_idempotent_and_skips_identical_updates_inv4() {
        let mut store = MessageStore::open_in_memory().unwrap();
        assert_eq!(store.upsert_messages_batch(&[]).unwrap(), 0);

        let batch = vec![
            StoredMessage {
                msg_id: "ub_1".into(),
                thread_id: "t_ub".into(),
                sender_id: "u1".into(),
                sender_name: "Alice".into(),
                text: "Xin chào".into(),
                msg_type: "chat.text".into(),
                ts: 1000,
                is_outgoing: false,
                raw_json: r#"{"v":1}"#.into(),
                is_recalled: false,
            },
            StoredMessage {
                msg_id: "ub_2".into(),
                thread_id: "t_ub".into(),
                sender_id: "u2".into(),
                sender_name: "Bob".into(),
                text: "Thứ hai".into(),
                msg_type: "chat.text".into(),
                ts: 2000,
                is_outgoing: true,
                raw_json: r#"{"v":1}"#.into(),
                is_recalled: false,
            },
        ];

        assert_eq!(store.upsert_messages_batch(&batch).unwrap(), 2);
        assert_eq!(store.message_count().unwrap(), 2);

        // Re-delivering identical rows with non-empty raw_json must not duplicate or trigger UPDATE writes (INV-4).
        let changes_before = store.conn.total_changes();
        assert_eq!(store.upsert_messages_batch(&batch).unwrap(), 0);
        assert_eq!(store.conn.total_changes(), changes_before);
        assert_eq!(store.message_count().unwrap(), 2);

        // Changing text or raw_json updates the existing row and FTS5 index without duplicating.
        let mut modified = batch[0].clone();
        modified.text = "Nội dung cập nhật".into();
        modified.raw_json = r#"{"v":2}"#.into();
        assert_eq!(store.upsert_messages_batch(&[modified]).unwrap(), 0);
        assert!(store.conn.total_changes() > changes_before);
        assert_eq!(store.message_count().unwrap(), 2);
        assert_eq!(store.search_messages("cap nhat", 10).unwrap().len(), 1);
        assert!(store.search_messages("xin chao", 10).unwrap().is_empty());
    }

    #[test]
    fn upsert_messages_batch_rolls_back_atomically_on_error() {
        let mut store = MessageStore::open_in_memory().unwrap();
        store
            .conn
            .execute_batch(
                "CREATE TRIGGER fail_on_poison_msg
                 BEFORE INSERT ON messages
                 WHEN NEW.msg_id = 'poison_3'
                 BEGIN
                     SELECT RAISE(ABORT, 'simulated mid-batch failure');
                 END;",
            )
            .unwrap();

        let batch: Vec<StoredMessage> = (1..=5)
            .map(|i| StoredMessage {
                msg_id: if i == 3 {
                    "poison_3".into()
                } else {
                    format!("atomic_{i}")
                },
                thread_id: "t_atomic".into(),
                sender_id: "u1".into(),
                sender_name: "Alice".into(),
                text: format!("msg {i}"),
                msg_type: "chat.text".into(),
                ts: i * 1000,
                is_outgoing: false,
                raw_json: String::new(),
                is_recalled: false,
            })
            .collect();

        let err = store.upsert_messages_batch(&batch).unwrap_err();
        assert!(err.to_string().contains("simulated mid-batch failure"));
        assert!(store.is_autocommit());
        assert_eq!(store.message_count().unwrap(), 0);
    }

    #[test]
    fn recall_overwrite_and_preserve_modes_handle_plain_text_and_resync() {
        let mut store = MessageStore::open(":memory:").unwrap();
        let orig_a = StoredMessage {
            msg_id: "m_overwrite".into(),
            thread_id: "t1".into(),
            sender_id: "u1".into(),
            sender_name: "Alice".into(),
            text: "Bi mat can thu hoi".into(),
            msg_type: "chat.text".into(),
            ts: 1_000,
            is_outgoing: false,
            raw_json: String::new(),
            is_recalled: false,
        };
        let orig_b = StoredMessage {
            msg_id: "m_preserve".into(),
            thread_id: "t1".into(),
            sender_id: "u1".into(),
            sender_name: "Alice".into(),
            text: "Tin nhan giu lai cuc bo".into(),
            msg_type: "chat.text".into(),
            ts: 2_000,
            is_outgoing: false,
            raw_json: r#"{"link_url":"https://example.com/a.jpg"}"#.into(),
            is_recalled: false,
        };
        assert!(store.upsert_message(&orig_a).unwrap());
        assert!(store.upsert_message(&orig_b).unwrap());

        // QC-1: Default Overwrite mode updates even plain-text rows with empty raw_json.
        let recall_a = StoredMessage {
            msg_id: "m_overwrite".into(),
            thread_id: "t1".into(),
            sender_id: "u1".into(),
            sender_name: "Alice".into(),
            text: RECALLED_PLACEHOLDER.into(),
            msg_type: "chat.undo".into(),
            ts: 1_500,
            is_outgoing: false,
            raw_json: String::new(),
            is_recalled: true,
        };
        assert!(!store
            .upsert_message_with_policy(&recall_a, RecallPolicy::Overwrite)
            .unwrap());

        // QC-2 & QC-3: Preserve mode retains original text, raw_json, and ts across resync (INV-4, INV-R1, INV-R2).
        let recall_b = StoredMessage {
            msg_id: "m_preserve".into(),
            thread_id: "t1".into(),
            sender_id: "u1".into(),
            sender_name: "Alice".into(),
            text: RECALLED_PLACEHOLDER.into(),
            msg_type: "chat.undo".into(),
            ts: 2_500,
            is_outgoing: false,
            raw_json: String::new(),
            is_recalled: true,
        };
        assert!(!store
            .upsert_message_with_policy(&recall_b, RecallPolicy::Preserve)
            .unwrap());
        // Re-delivering the recall stub is idempotent and preserves content.
        assert!(!store
            .upsert_message_with_policy(&recall_b, RecallPolicy::Preserve)
            .unwrap());

        let msgs = store.messages_for("t1", 10).unwrap();
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].msg_id, "m_overwrite");
        assert!(msgs[0].is_recalled);
        assert_eq!(msgs[0].text, RECALLED_PLACEHOLDER);
        assert_eq!(msgs[0].msg_type, "chat.undo");
        assert_eq!(msgs[0].ts, 1_000);

        assert_eq!(msgs[1].msg_id, "m_preserve");
        assert!(msgs[1].is_recalled);
        assert_eq!(msgs[1].text, "Tin nhan giu lai cuc bo");
        assert_eq!(
            msgs[1].raw_json,
            r#"{"link_url":"https://example.com/a.jpg"}"#
        );
        assert_eq!(msgs[1].ts, 2_000);

        // QC-4: FTS5 search gates recalled rows on include_recalled (INV-R3).
        assert!(store
            .search_messages_filtered("giu lai cuc bo", 10, false)
            .unwrap()
            .is_empty());
        let hits = store
            .search_messages_filtered("giu lai cuc bo", 10, true)
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits[0].is_recalled);
    }

    #[test]
    fn mark_message_recalled_respects_policy_for_self_recall() {
        let mut store = MessageStore::open(":memory:").unwrap();
        let msg = StoredMessage {
            msg_id: "m_self".into(),
            thread_id: "t1".into(),
            sender_id: "0".into(),
            sender_name: "Me".into(),
            text: "Tu thu hoi".into(),
            msg_type: "chat.text".into(),
            ts: 3_000,
            is_outgoing: true,
            raw_json: String::new(),
            is_recalled: false,
        };
        store.upsert_message(&msg).unwrap();

        let updated = store
            .mark_message_recalled(&["t1".into()], "m_self", 3_000, RecallPolicy::Preserve)
            .unwrap();
        assert_eq!(updated, 1);
        let stored = &store.messages_for("t1", 10).unwrap()[0];
        assert!(stored.is_recalled);
        assert_eq!(stored.text, "Tu thu hoi");

        // Overwrite policy replaces content with placeholder.
        let updated_ow = store
            .mark_message_recalled(&["t1".into()], "m_self", 3_000, RecallPolicy::Overwrite)
            .unwrap();
        assert_eq!(updated_ow, 1);
        let stored_ow = &store.messages_for("t1", 10).unwrap()[0];
        assert!(stored_ow.is_recalled);
        assert_eq!(stored_ow.text, RECALLED_PLACEHOLDER);
    }

    #[test]
    fn recall_matched_by_client_message_id_updates_original_row_without_duplicate() {
        let mut store = MessageStore::open(":memory:").unwrap();
        let orig = StoredMessage {
            msg_id: "7777777777".into(),
            thread_id: "t1".into(),
            sender_id: "u1".into(),
            sender_name: "ND".into(),
            text: "test".into(),
            msg_type: "chat.text".into(),
            ts: 1_000,
            is_outgoing: false,
            raw_json: r#"{"client_message_id":"1764996390000"}"#.into(),
            is_recalled: false,
        };
        assert!(store.upsert_message(&orig).unwrap());

        let recall_via_cli = StoredMessage {
            msg_id: "1764996390000".into(),
            thread_id: "t1".into(),
            sender_id: "u1".into(),
            sender_name: "ND".into(),
            text: RECALLED_PLACEHOLDER.into(),
            msg_type: "chat.undo".into(),
            ts: 2_000,
            is_outgoing: false,
            raw_json: r#"{"client_message_id":"1764996390000"}"#.into(),
            is_recalled: true,
        };
        assert!(!store
            .upsert_message_with_policy(&recall_via_cli, RecallPolicy::Preserve)
            .unwrap());

        let msgs = store.messages_for("t1", 10).unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].msg_id, "7777777777");
        assert_eq!(msgs[0].text, "test");
        assert!(msgs[0].is_recalled);
    }

    #[test]
    fn search_messages_excludes_oa_broadcasts_from_local_user_search() {
        let mut store = MessageStore::open(":memory:").expect("open in-memory store");
        let batch = vec![
            StoredMessage {
                msg_id: "m-user-1".into(),
                thread_id: "t-1".into(),
                sender_id: "u-1".into(),
                sender_name: "Alice".into(),
                text: "Khuyen mai dac biet cuoi tuan".into(),
                msg_type: "chat.text".into(),
                ts: 1000,
                is_outgoing: false,
                raw_json: String::new(),
                is_recalled: false,
            },
            StoredMessage {
                msg_id: "m-oa-1".into(),
                thread_id: "oa-1".into(),
                sender_id: "oa-1".into(),
                sender_name: "Brand OA".into(),
                text: "Khuyen mai dac biet tu OA".into(),
                msg_type: "chat.list.action".into(),
                ts: 2000,
                is_outgoing: false,
                raw_json: String::new(),
                is_recalled: false,
            },
        ];
        store.upsert_messages_batch(&batch).expect("insert");
        let hits = store.search_messages("Khuyen mai", 10).expect("search");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].msg_id, "m-user-1");
    }
}
