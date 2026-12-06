# Database and migration standards (SQLite / SQLCipher)

Persistence is local SQLite encrypted at rest with bundled SQLCipher (`rusqlite` with `bundled-sqlcipher`), owned by `crates/alolite-core/src/storage/` (`db`, `migrations`, `models`, `messages`, `threads`, `hydration`, `pool`, `importer`, `sync_ingest`, `thread_cache`). There is no server database and `crates/alolite-core/src/protocol/` never imports `rusqlite`.

---

## 1. Schema conventions

| Rule         | Detail                                                                                                                    |
| :----------- | :------------------------------------------------------------------------------------------------------------------------ |
| Naming       | `snake_case` for tables, columns, indexes.                                                                                |
| Table names  | Plural (`messages`, `threads`).                                                                                           |
| Primary keys | Natural stable IDs: `msg_id TEXT PRIMARY KEY`, `thread_id TEXT PRIMARY KEY`. No autoincrement surrogate unless justified. |
| Timestamps   | `INTEGER` Unix epoch milliseconds in a `ts` / `last_ts` column; name them consistently.                                   |
| Booleans     | `INTEGER` 0/1, column prefixed with `is_` (`is_outgoing`, `is_group`).                                                    |
| Nullability  | Explicit. Prefer `NOT NULL` for identity/lookup columns.                                                                  |
| Raw payloads | Keep `raw_json TEXT` for forward-compatible replay; never parse it on the hot path.                                       |
| Foreign keys | `PRAGMA foreign_keys = ON` per connection when relations are added.                                                       |

The current tables are `messages (msg_id, thread_id, sender_id, sender_name, text, msg_type, ts, is_outgoing, raw_json, text_folded, sender_name_folded, is_recalled)` with FTS5 virtual table `messages_fts`, `threads (thread_id, name, is_group, last_ts, last_seen_id, unread_ids_json, mention_ids_json, is_marked_unread, is_muted, muted_until)`, `sync_state (key, value)`, and `pending_mutations (entity_id, op_kind, thread_id, is_group, payload_json, client_updated_at_ms, attempt_count, last_error)`. Extend the schema with new tables instead of overloading existing columns.

---

## 2. Connection setup and encryption at rest

Every file-backed `MessageStore` connection MUST apply SQLCipher keying first, using the HKDF-SHA256 domain-separated `SqlCipherKey` derived from `MasterKeyStore` (`PRAGMA key = "x'<64-hex>'"`), verify decryption (`SELECT count(*) FROM sqlite_master`), enforce `0600` file permissions on Unix, and then apply:

```sql
PRAGMA journal_mode = WAL;      -- concurrent reads while the worker writes
PRAGMA synchronous = NORMAL;    -- durability/throughput balance for chat history
PRAGMA busy_timeout = 5000;     -- bounded wait instead of instant SQLITE_BUSY
PRAGMA foreign_keys = ON;
```

Rules:

- `MessageStore` is **not** shared across threads. The worker owns the connection; UI never touches SQLite directly (INV-3).
- Open `:memory:` for unit tests and fixtures, or inject `MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()))` for file-backed integration tests so headless CI never requires a live OS Keyring.
- External backup imports MUST open source files strictly read-only (`SQLITE_OPEN_READ_ONLY`, skipping `init_connection` / WAL / migrations) so user backup files are never mutated in place.
- Do not hold a `Connection` across `.await`; run DB work inside `spawn_blocking` or a dedicated task.

---

## 3. Indexing strategy

| Index                                                         | Purpose                                                                        |
| :------------------------------------------------------------ | :----------------------------------------------------------------------------- |
| `PRIMARY KEY (msg_id)`                                        | Idempotent upsert.                                                             |
| `idx_thread_ts (thread_id, ts)`                               | Legacy thread timestamp lookup (high-selectivity `thread_id` first).           |
| `idx_messages_thread_ts_id (thread_id, ts DESC, msg_id DESC)` | Cursor-based thread history pagination without temp B-trees.                   |
| `messages_fts` (FTS5 `unicode61`)                             | Diacritic-folded full-text search over `text_folded` and `sender_name_folded`. |
| Partial index                                                 | For sparse states, e.g. `WHERE is_outgoing = 1`, when a query proves it.       |

- Add an index only with a query that needs it (YAGNI); record the query in the migration comment.
- `EXPLAIN QUERY PLAN` before merging any index or query that touches history pagination.

---

## 4. Query rules

- **No `SELECT *` on hot paths.** Project only required columns.
- **Always parameterize** (`params![...]`); never interpolate values into SQL.
- **Batch writes** inside one `BEGIN IMMEDIATE` transaction (`MessageStore::with_immediate_tx`), especially history sync.
- **Upserts are idempotent.** Run `INSERT OR IGNORE`, then a targeted `UPDATE` keyed by `msg_id`.
- **Bounded reads.** Always set `LIMIT`; never load an unbounded thread into memory.
- Escape and quote identifiers defensively when building dynamic SQL; SQLCipher key pragmas must only accept validated `SqlCipherKey` values.

---

## 5. Transactions

- Wrap interdependent mutations in one transaction; history insert and thread `last_ts` update are one unit.
- Keep transactions short. Do not run network, crypto, or `await` inside.
- On failure, return the error; do not partially commit and log "best effort".

---

## 6. Migration policy

Schema evolves through versioned, forward-only migrations tracked by `PRAGMA user_version`.

```
schema version N = PRAGMA user_version
migrate path: N -> N+1 -> ... -> target
```

Rules:

| Rule                 | Detail                                                                                                           |
| :------------------- | :--------------------------------------------------------------------------------------------------------------- |
| Single source        | Migration list lives in `crates/alolite-core/src/storage/migrations.rs`; no ad-hoc `CREATE TABLE` at call sites. |
| Idempotent bootstrap | Fresh DB runs every migration from 0; existing DB runs only missing steps.                                       |
| Forward-only         | No down-migrations; ship a compensating migration instead.                                                       |
| Atomic step          | Each step runs in a transaction and bumps `user_version` in the same transaction.                                |
| Startup safety       | Migration failure aborts startup with a clear error; never run on a corrupted/unknown newer version.             |
| Backup               | Before a destructive migration, copy the DB file to `<name>.bak-<user_version>` when feasible.                   |

### Plaintext-to-SQLCipher migration

Existing unencrypted `SQLite format 3` history databases are migrated under both an in-process mutex and a cross-process file lock (`<db>.sqlcipher.lock`):

1. Check `PRAGMA user_version <= CURRENT_SCHEMA_VERSION` before mutating or exporting anything.
2. Run `PRAGMA wal_checkpoint(TRUNCATE)` and abort if `busy != 0`.
3. Export via `sqlcipher_export('encrypted')` into a `0600` `.tmp` file guarded by RAII cleanup, copy `user_version`, verify decryption + `user_version`, atomically rename over the original file, and remove stale `-wal`/`-shm` sidecars.

### Expand and contract (SQLite adaptation)

SQLite has limited `ALTER TABLE`; use the rebuild pattern:

1. **Expand.** Create the new table or column (nullable or defaulted); code writes both old and new shapes.
2. **Backfill.** Copy or transform rows in a migration transaction.
3. **Contract.** Switch reads to the new shape; drop the old table or column in a later release.

Never rename or drop a column in the same release that stops writing to it.

### Unsupported-version guard

If `user_version > CURRENT_SCHEMA_VERSION`, refuse to open or migrate the store and tell the user to upgrade the app. Do not write into a newer schema.

---

## 7. Data retention and privacy

- Local history is user data, so deletion (`Delete for me`) must execute a real `DELETE` rather than a soft delete unless the UI exposes a restore flow.
- Opt-in local recall preservation (`is_recalled = 1`, schema `v8`) retains prior local content only when `AppSettings::preserve_recalled_messages` is enabled; when disabled, FTS5/MCP queries MUST exclude `is_recalled = 1` rows and new recalls overwrite original content.
- `session.json` is never stored in SQLite.
- No raw credentials, cookies, or tokens in any column.
- File-backed history DBs are encrypted at rest with SQLCipher and restricted to `0600` permissions on Unix.
- Tests use `:memory:` or temp files with an in-memory keyring backend; never the user's real database or OS Keyring.

---

## 8. Review checklist

- [ ] New column is `snake_case`, typed, and nullable only when justified.
- [ ] Migration bumps `user_version` atomically and handles fresh + existing DBs.
- [ ] Hot-path query has explicit projections + `LIMIT` + an index if needed.
- [ ] Writes are parameterized and idempotent.
- [ ] File-backed DBs use `SqlCipherKey` + `0600` permissions; backup imports remain read-only.
- [ ] No blocking DB call on the UI thread.
