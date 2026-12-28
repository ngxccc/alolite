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
#[path = "messages_tests.rs"]
mod tests;
