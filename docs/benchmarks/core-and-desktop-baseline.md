# Baseline Performance Report: AloLite Core, Storage, and Desktop UI

**Status**: Baseline Completed  
**Target**: `alolite-core` (`storage/`, `protocol/`) and `alolite-desktop` (`apps/desktop/`, WebKitGTK release host)  
**Date**: 2026-12-05  
**Author**: ngxccc

---

## 1. Executive Summary

- **Gate Decision**: BASELINE RECORDED (optimization targets identified for next PR wave).
- **Core Findings**: Cold opening a SQLCipher history DB (`0.386 ms` p50), keyset pagination (`0.107 ms` p50), FTS5 search (`0.448 ms` p50), and `ParamCipher` encryption (`0.213 ms` p50 per 100 calls) are sub-millisecond. Three measured hotspots dominate CPU and latency: unbatched single-row SQLite upserts (`168.948 ms` p50 for 1,000 messages, 28x slower per row than batched `persist_threads`), repeated SQL statement preparation inside batched `persist_threads` (`31.15%` of total CPU in `sqlite3Prepare`), and re-compiling the 50-member group mention `RegExp` on every rendered bubble (`14.798 ms` p50 / `16.052 ms` p95 per 500 messages).
- **Architectural Imperative**: Switch hot-path `storage/` queries to `prepare_cached`, stream `threads_cache.json` writes with dirty checks, batch multi-message ingestion inside single `IMMEDIATE` transactions, memoize `buildFallbackRegex` and `ThreadsUpdated` indexing in `apps/desktop`, and re-measure on `chore/baseline-benchmarks`.

---

## 2. System Under Test & Workload Scenarios

- **Host & OS**: Linux `x86_64` (12 CPUs), `rust-version = 1.100`, Bun `1.4.5`, Vite `8.4.1`, Tauri v2 + WebKitGTK (`webkit2gtk-4.1`).
- **Storage & Encryption**: `rusqlite` `0.43` (`bundled-sqlcipher`) using WAL mode and HKDF-SHA256 `InMemoryKeyringBackend` against isolated `tempfile::tempdir()` databases under `/tmp` (`tmpfs`).
- **Desktop Host**: `target/release/alolite-desktop` (`opt-level = 3`, `lto = "thin"`) launched with an isolated `--data-dir` and `--api-port` HTTP readiness probe, measured via `/proc/<pid>/smaps_rollup` after a `1.5 s` WebKitGTK settle window.
- **Scenarios Executed**:
  1. `core_perf` (`cargo bench --locked -p alolite-core --bench core_perf -- --json` on `origin/main` `ac45154`): SQLCipher cold open, keyset pagination (`LIMIT 50`), FTS5 diacritic-folded search (`20,000` messages), `persist_threads` (`200` threads x `20` messages), unbatched `upsert_message` (`1,000` messages), `threads_cache` save/load, and `ParamCipher::build_body` (`100` calls).
  2. CPU flamegraphs (`cargo flamegraph` with `strip = "none"`, `debug = "line-tables-only"`, `kernel.perf_event_paranoid = 1`): `sqlite_upsert_messages_unbatched` (`40` iters, `7,048` samples), `sqlite_persist_threads` (`150` iters, `3,775` samples), `threads_cache` save/load (`250` iters, `2,291` samples).
  3. `bench-ui.ts` (`cd apps/desktop && bun run bench -- --json` on `ac45154`): store bootstrap (`200t x 20m`), `sortThreads` (`500t`), `ThreadsUpdated` merge (`50` updates into `200t`), `MessageSent` reconciliation (`500m` active thread), Vietnamese search (`500t`), mention parsing (`500m`, `50` members), and `dist/` bundle footprint.
  4. `bench-desktop-pss.ts` (`bun scripts/bench-desktop-pss.ts --iters 3`): cold API readiness, WebKitWebProcess spawn, and process-tree `PSS` breakdown.

---

## 3. Key Performance Indicators

### Rust Core Micro-benchmarks (`core_perf` on `origin/main` `ac45154`)

| task                               | dataset          | iterations |  min_ms |  avg_ms |  p50_ms |  p95_ms |  p99_ms | pss_mib |
| :--------------------------------- | :--------------- | ---------: | ------: | ------: | ------: | ------: | ------: | ------: |
| `sqlite_sqlcipher_cold_open`       | `200t_20000m`    |         10 |   0.382 |   0.391 |   0.386 |   0.398 |   0.398 |    21.4 |
| `sqlite_history_pagination_50`     | `20000m_page50`  |         50 |   0.105 |   0.109 |   0.107 |   0.118 |   0.129 |    21.5 |
| `sqlite_fts5_search`               | `20000m_limit50` |         30 |   0.432 |   0.449 |   0.448 |   0.463 |   0.464 |    21.5 |
| `sqlite_persist_threads`           | `200t_x_20m`     |          5 |  23.766 |  23.941 |  23.935 |  24.018 |  24.018 |    21.5 |
| `sqlite_upsert_messages_unbatched` | `1000m`          |          5 | 166.872 | 169.252 | 168.948 | 169.578 | 169.578 |    21.5 |
| `threads_cache_save`               | `200t_x_20m`     |         15 |   3.910 |   4.309 |   4.257 |   4.664 |   4.664 |    23.2 |
| `threads_cache_load`               | `200t_x_20m`     |         20 |   4.319 |   4.527 |   4.433 |   4.768 |   4.768 |    23.3 |
| `param_cipher_build_body_x100`     | `100_calls`      |         30 |   0.211 |   0.214 |   0.213 |   0.218 |   0.219 |    23.3 |

### Frontend Store & Domain Micro-benchmarks (`apps/desktop`, Bun `1.4.5`)

- **Dist bundle footprint (`vite build`)**: `1299.2 KiB` total (`js = 976.6 KiB`, `css = 108.5 KiB`, `assets = 214.1 KiB`).

| task                          | dataset          | iterations | min_ms | avg_ms | p50_ms | p95_ms | p99_ms | heap_used_mib | rss_mib |
| :---------------------------- | :--------------- | ---------: | -----: | -----: | -----: | -----: | -----: | ------------: | ------: |
| `ui_bootstrap_stores`         | `200t_x_20m`     |         15 |  2.242 |  3.007 |  2.651 |  4.606 |  4.606 |           4.4 |    83.2 |
| `ui_sort_threads`             | `500t`           |         50 |  0.056 |  0.062 |  0.060 |  0.083 |  0.086 |           4.5 |    86.0 |
| `ui_dispatch_threads_updated` | `200t_merge_50`  |         30 |  3.879 |  5.292 |  5.089 |  6.630 |  6.822 |           6.9 |    93.4 |
| `ui_dispatch_message_sent`    | `500m_active`    |         50 |  0.888 |  1.085 |  0.981 |  1.661 |  1.890 |           6.8 |    94.4 |
| `ui_search_vn_threads`        | `500t`           |         60 |  0.595 |  0.720 |  0.646 |  1.072 |  1.253 |           6.9 |    93.9 |
| `ui_parse_mentions_group50`   | `500m_50members` |         20 | 14.097 | 15.027 | 14.798 | 16.052 | 16.052 |           7.7 |    92.6 |

### Desktop Release Binary (`target/release/alolite-desktop`, 3 runs)

- **Cold `desktop_api_ready`**: `min = 213.8 ms`, `p50 = 214.1 ms`, `avg = 311.6 ms`.
- **Cold `desktop_webkit_ready`**: `min = 224.6 ms`, `p50 = 225.5 ms`, `avg = 323.0 ms`.
- **Idle Physical RAM (`PSS` after `1.5 s` settle)**: `p50 = 296.9 MiB`, `avg = 297.4 MiB`.
  - `WebKitWebProcess`: `157.8 MiB PSS` (`241.9 MiB RSS`, `87.7 MiB Anon`).
  - `alolite-desktop`: `107.8 MiB PSS` (`196.5 MiB RSS`, `56.7 MiB Anon`).
  - `WebKitNetworkProcess`: `32.8 MiB PSS` (`63.2 MiB RSS`, `22.6 MiB Anon`).

---

## 4. Bottleneck & Saturation Analysis

CPU flamegraphs and store timings pinpointed four root causes:

1. **Repeated SQL parsing and FTS5 trigger compilation in `storage/` (`31.15%` CPU in `sqlite_persist_threads`)**:
   `MessageStore::upsert_message` and `upsert_thread_on_conn` call `conn.execute(...)` instead of `conn.prepare_cached(...)`. Inside a 4,000-message `persist_threads` transaction, `rusqlite::Connection::prepare_with_flags` (`sqlite3Prepare`, `sqlite3RunParser`, `sqlite3CodeRowTrigger`) consumes `31.15%` of CPU while `sqlite3_step` consumes `14.30%` and `strip_vn_diacritics` consumes `3.40%`.
2. **Per-autocommit SQLCipher WAL encryption in unbatched writes (`168.948 ms` p50 per 1,000 rows)**:
   Running `upsert_message` outside a transaction forces SQLCipher (`libcrypto.so.4`, `37.15%` CPU; `EVP_EncryptUpdate`, `19.14%`) and WAL frame writes (`sqlite3WalFrames` / `pwrite64`, `12.55%`) on every single row instead of once per batch, making unbatched upserts 28x slower per message than `persist_threads`.
3. **JSON allocation and temp-file churn in `threads_cache.rs` (`43.01%` `libc`, `28.05%` `write` + `rename` syscalls)**:
   Frequent full-snapshot `save_threads_cache` / `merge_threads_into_cache` rewrites allocate and write fresh temp files even when thread presentation or unread state did not change.
4. **Per-message `RegExp` compilation and full-store `ThreadsUpdated` clones in `apps/desktop`**:
   `parseMessageMentions` calls `buildFallbackRegex(mentionNames)` on every bubble (`14.798 ms` p50 / `16.052 ms` p95 for 500 messages in a 50-member group, hitting the `16.6 ms` 60fps budget), and `ThreadsUpdated` (`5.089 ms` p50, `6.630 ms` p95) re-sorts and rebuilds `threadsById` across the full thread vector inside Immer drafts.

---

## 5. Recommendations & Comparison Matrix

| Target Module                                                   | Baseline Bottleneck                                                                                                    | Planned Optimization                                                                                                          | Verification Metric                                                                                     | Status   |
| :-------------------------------------------------------------- | :--------------------------------------------------------------------------------------------------------------------- | :---------------------------------------------------------------------------------------------------------------------------- | :------------------------------------------------------------------------------------------------------ | :------- |
| `storage/` (`messages`, `threads`, `hydration`, `thread_cache`) | `31.15%` CPU in `sqlite3Prepare`; unbatched WAL cipher overhead; `28%` write/rename syscalls                           | Switch hot SQL calls to `prepare_cached`; add `upsert_messages_batch`; skip no-op `threads_cache` rewrites & stream JSON      | `sqlite_persist_threads` p50, `sqlite_upsert_messages_unbatched` vs batch p50, `threads_cache_save` p50 | Targeted |
| `core/` & `services/` (`store_handle`, `media`, `threads/sync`) | Duplicate `persist_threads` + `threads_cache` writes per poll/ws tick; full `Vec<Thread>` clones; media prefetch churn | Coalesce dirty `threads_cache` writes, batch history/sync message ingestion, dedupe in-flight media downloads                 | Reduced `threads_cache` rewrites and `CoreEngine` sync CPU/allocations                                  | Targeted |
| `apps/desktop/src/` (`mentions`, `stores`, `bundle`)            | `14.80 ms` mention parse per 500 msgs; `5.09 ms` `ThreadsUpdated`; `2.65 ms` bootstrap; `452 KiB` main JS chunk        | Memoize `buildFallbackRegex` & `collectThreadMentionNames`; incremental `ThreadsUpdated` merge/index; lazy-split heavy modals | `bun run bench` p50/p95 deltas and `dist/` chunk KiB                                                    | Targeted |
| `protocol/` (`messaging/polling`, `wire`, `sync/bin_net`)       | Repeated `Value` clones and per-item JSON serialization on polling merge and BinNet/ZDB4 ingest                        | Zero-copy/borrowed parsing, preallocated buffers, and hash-indexed merge lookups                                              | Rust unit microbench & lower allocation rate during poll/archive sync                                   | Targeted |
