# Performance Report: AloLite Core, Storage, and Desktop UI (v0.5.0 Wave)

**Status**: Optimization Verified  
**Target**: `alolite-core` (`storage/`, `protocol/`, `core/`) and `alolite-desktop` (`apps/desktop/`, WebKitGTK release host)  
**Date**: 2026-12-05  
**Author**: ngxccc

---

## 1. Executive Summary

- **Gate Decision**: PASS (v0.5.0 optimization wave verified across PRs `#299`, `#301`, `#302`, `#303`).
- **Core Findings**: Comparing baseline `ac45154` against `main` (`2eba1b2`, including `#298`–`#303` and `#305`), the primary measured bottlenecks dropped sharply: batched `persist_threads` fell `-69.4%` (`23.935 ms` to `7.335 ms` p50, 3.26x faster), `sqlite_upsert_messages_batch` (1,000 messages in one `IMMEDIATE` transaction) ran in `21.510 ms` p50 vs `151.106 ms` unbatched (7.02x faster after / 7.85x vs baseline), `threads_cache_save` fell `-39.1%` (`4.257 ms` to `2.592 ms`), `ParamCipher::build_body` (100 calls) fell `-23.9%` (`0.213 ms` to `0.162 ms`), group mention parsing (`500m`, 50 members) dropped `-98.9%` (`14.798 ms` to `0.167 ms`, 88.6x), and `ThreadsUpdated` dispatch dropped `-93.2%` (`5.089 ms` to `0.348 ms`).
- **Architectural Imperative**: Keep `core_perf`, `bench-ui.ts`, and `bench-desktop-pss.ts` as regression gates in the repository, route all bulk storage writes through `upsert_messages_batch` / dirty-checked `threads_cache`, and target WebKitGTK renderer memory as the remaining primary RSS/PSS driver (`318.4 MiB` total idle PSS, dominated by `WebKitWebProcess` + `WebKitNetworkProcess`).

---

## 2. System Under Test & Workload Scenarios

- **Host & OS**: Linux `x86_64` (12 CPUs), `rust-version = 1.100`, Bun `1.4.5`, Vite `8.4.1`, Tauri v2 + WebKitGTK (`webkit2gtk-4.1`).
- **Revisions Compared**:
  - **Before (`ac45154`)**: Pre-optimization `origin/main` baseline with flamegraphs.
  - **After (`2eba1b2`)**: `origin/main` after merging PR `#298` (strict workspace unused/dead-code lints), PR `#299` (`desktop-ui`), PR `#301` (`storage`), PR `#302` (`protocol`), PR `#303` (`core/engine` + `media_pipeline`), and PR `#305`.
- **Storage & Encryption**: `rusqlite` `0.43` (`bundled-sqlcipher`) using WAL mode and HKDF-SHA256 `InMemoryKeyringBackend` against isolated `tempfile::tempdir()` databases under `/tmp` (`tmpfs`).
- **Desktop Host**: `target/release/alolite-desktop` (`opt-level = 3`, `lto = "thin"`) launched with an isolated `--data-dir` and `--api-port` HTTP readiness probe, measured via `/proc/<pid>/smaps_rollup` after a `1.5 s` WebKitGTK settle window.
- **Scenarios Executed**:
  1. `core_perf` (`cargo bench --locked -p alolite-core --bench core_perf -- --json`): SQLCipher cold open, keyset pagination (`LIMIT 50`), FTS5 diacritic-folded search (`20,000` messages), `persist_threads` (`200` threads x `20` messages), unbatched `upsert_message` vs `upsert_messages_batch` (`1,000` messages), `threads_cache` save/load, and `ParamCipher::build_body` (`100` calls).
  2. Baseline CPU flamegraphs (`cargo flamegraph`, `ac45154`): `sqlite_upsert_messages_unbatched` (`40` iters, `7,048` samples), `sqlite_persist_threads` (`150` iters, `3,775` samples), `threads_cache` save/load (`250` iters, `2,291` samples).
  3. `bench-ui.ts` (`cd apps/desktop && bun run build && bun run bench -- --json`): store bootstrap (`200t x 20m`), `sortThreads` (`500t`), `ThreadsUpdated` merge (`50` updates into `200t`), `MessageSent` reconciliation (`500m` active thread), Vietnamese search (`500t`), mention parsing (`500m`, `50` members), and `dist/` chunk footprint.
  4. `bench-desktop-pss.ts` (`bun scripts/bench-desktop-pss.ts --iters 3`): cold API readiness, WebKitWebProcess spawn, and process-tree `PSS` breakdown.

---

## 3. Key Performance Indicators

### Rust Core Micro-benchmarks (`core_perf`: `ac45154` vs `2eba1b2`)

| task                               | dataset          | iterations |           before p50_ms | after p50_ms | before p95_ms | after p95_ms |        delta p50 |
| :--------------------------------- | :--------------- | ---------: | ----------------------: | -----------: | ------------: | -----------: | ---------------: |
| `sqlite_sqlcipher_cold_open`       | `200t_20000m`    |         10 |                   0.386 |        0.387 |         0.398 |        0.405 |            +0.3% |
| `sqlite_history_pagination_50`     | `20000m_page50`  |         50 |                   0.107 |        0.102 |         0.118 |        0.109 |            -4.7% |
| `sqlite_fts5_search`               | `20000m_limit50` |         30 |                   0.448 |        0.441 |         0.463 |        0.454 |            -1.6% |
| `sqlite_persist_threads`           | `200t_x_20m`     |          5 |                  23.935 |        7.335 |        24.018 |        7.344 |           -69.4% |
| `sqlite_upsert_messages_unbatched` | `1000m`          |          5 |                 168.948 |      151.106 |       169.578 |      153.239 |           -10.6% |
| `sqlite_upsert_messages_batch`     | `1000m`          |          5 | — _(168.948 unbatched)_ |       21.510 | — _(169.578)_ |       22.424 | -87.3% _(7.85x)_ |
| `threads_cache_save`               | `200t_x_20m`     |         15 |                   4.257 |        2.592 |         4.664 |        2.629 |           -39.1% |
| `threads_cache_load`               | `200t_x_20m`     |         20 |                   4.433 |        5.105 |         4.768 |        5.239 |           +15.2% |
| `param_cipher_build_body_x100`     | `100_calls`      |         30 |                   0.213 |        0.162 |         0.218 |        0.166 |           -23.9% |

Note: `core_perf` process memory stayed steady at `21.58 MiB` `PSS` (`26.45 MiB` `RSS`). The `threads_cache_load` difference (`4.433 ms` vs `5.105 ms`) reflects host background load across test windows rather than deserialize changes; under matched CPU conditions on the same session, baseline `HEAD` measured `5.464 ms` vs `5.608 ms` with PR `#301` (`+2.6%`).

### Frontend Store & Domain Micro-benchmarks (`apps/desktop`, Bun `1.4.5`)

- **Dist bundle footprint (`vite build`)**: `1299.2 KiB` -> `1315.8 KiB` total (`js = 993.7 KiB`, `css = 107.9 KiB`, `assets = 214.2 KiB`). Entry JS `index-*.js` was split to `287.74 kB` (`84.72 kB` gzip) plus shared `button-*.js` `90.15 kB` (`30.24 kB` gzip), deferring 8 lazy chunks (`settings-modal` `40.58 kB`, `sticker-tab` `16.19 kB`, `gif-tab` `13.31 kB`, `dev-tools-modal` `6.73 kB`, `phone-sync-modal` `4.15 kB`, `emoji-tab` `3.82 kB`, `forward-modal` `3.67 kB`, `picker-catalog` `3.19 kB`).

| task                          | dataset          | iterations | before p50_ms | after p50_ms | before p95_ms | after p95_ms | delta p50 |
| :---------------------------- | :--------------- | ---------: | ------------: | -----------: | ------------: | -----------: | --------: |
| `ui_bootstrap_stores`         | `200t_x_20m`     |         15 |         2.651 |        0.160 |         4.606 |        0.344 |    -94.0% |
| `ui_sort_threads`             | `500t`           |         50 |         0.060 |        0.032 |         0.083 |        0.048 |    -46.7% |
| `ui_dispatch_threads_updated` | `200t_merge_50`  |         30 |         5.089 |        0.348 |         6.630 |        0.452 |    -93.2% |
| `ui_dispatch_message_sent`    | `500m_active`    |         50 |         0.981 |        1.097 |         1.661 |        1.761 |    +11.8% |
| `ui_search_vn_threads`        | `500t`           |         60 |         0.646 |        0.641 |         1.072 |        1.004 |     -0.8% |
| `ui_parse_mentions_group50`   | `500m_50members` |         20 |        14.798 |        0.167 |        16.052 |        0.314 |    -98.9% |

### Module-Level Hot Paths Verified in PR `#302` (`protocol/`) and PR `#303` (`core/`)

The following sub-suite micro-benchmarks were recorded in each PR under `cargo test --locked` (`test` profile [unoptimized], 2 vCPU / 7.8 GiB Linux VM):

- **PR `#302` (`crates/alolite-core/src/protocol/`)**: `deduplicate_threads_300` dropped `29.4419 ms` -> `0.9758 ms` p50 (`-96.6%` avg), `merge_previews_sparse_200_threads` dropped `34.7719 ms` -> `6.0263 ms` p50 (`-84.5%` avg), `poll_state_update_merge_encode_x10` dropped `3.2111 ms` -> `2.1298 ms` p50 (`-33.7%` avg), `merge_group_history_200_plus_100` dropped `2.6860 ms` -> `2.0660 ms` p50 (`-23.5%` avg), and `unread_merge_read_points_and_marks_200` dropped `0.4583 ms` -> `0.3600 ms` p50 (`-21.6%` avg).
- **PR `#303` (`crates/alolite-core/src/core/` & `services/media_pipeline.rs`)**: `persist_poll_steady_state` (`20t x 10m`) dropped `85.637 ms` -> `3.555 ms` p50, `persist_refresh_steady_state` (`200t x 20m`) dropped `112.783 ms` -> `62.489 ms` p50, `media_fetch_warm_hit` dropped `0.026 ms` -> `0.000 ms` p50, and `media_fetch_concurrent_cold_coalesce` (16 callers) dropped `126.293 ms` -> `17.939 ms` p50.

### Desktop Release Binary (`target/release/alolite-desktop`, 3 runs)

| metric                     |        before (`ac45154`) |                      after (`2eba1b2`) |                 delta |
| :------------------------- | ------------------------: | -------------------------------------: | --------------------: |
| `desktop_api_ready` p50    |  `214.1 ms` (`min 213.8`) |               `212.8 ms` (`min 212.6`) |               `-0.6%` |
| `desktop_webkit_ready` p50 |  `225.5 ms` (`min 224.6`) |               `223.9 ms` (`min 223.7`) |               `-0.7%` |
| Idle total `PSS` p50       | `296.9 MiB` (`avg 297.4`) |              `318.4 MiB` (`avg 318.8`) | `+21.5 MiB` (`+7.2%`) |
| `WebKitWebProcess` PSS     |               `157.8 MiB` | `166.1 MiB` (`RSS 241.5`, `Anon 88.6`) |            `+8.3 MiB` |
| `alolite-desktop` PSS      |               `107.8 MiB` | `118.4 MiB` (`RSS 196.8`, `Anon 58.2`) |           `+10.6 MiB` |
| `WebKitNetworkProcess` PSS |                `32.8 MiB` |   `33.9 MiB` (`RSS 63.0`, `Anon 22.6`) |            `+1.1 MiB` |

---

## 4. Bottleneck & Saturation Analysis

Baseline flamegraphs (`ac45154`) vs verified post-wave measurements (`2eba1b2`):

1. **SQL statement preparation & FTS5 trigger churn in `storage/` (Resolved)**:
   Previously `sqlite3Prepare` consumed `31.15%` of CPU in `sqlite_persist_threads`. Moving hot queries in `messages.rs`, `threads.rs`, and `hydration.rs` to `prepare_cached` (`capacity = 64`), skipping no-op `UPDATE` triggers via `IS NOT` guards, and deduplicating unread/cache writes cut `sqlite_persist_threads` by `-69.4%` (`23.935 ms` to `7.335 ms` p50).
2. **Per-autocommit SQLCipher WAL encryption (Resolved for batch paths)**:
   Unbatched `upsert_message` still pays per-row `libcrypto` encryption + WAL frame writes (`151.106 ms` p50 for 1,000 rows). Switching batch ingestion paths to `upsert_messages_batch` inside a single `IMMEDIATE` transaction dropped 1,000-row upsert latency to `21.510 ms` p50 (7.02x faster after / 7.85x vs baseline).
3. **JSON allocation and temp-file churn in `threads_cache` (Resolved)**:
   Zero-clone streaming (`SlimThreads`) reduced full snapshot `threads_cache_save` by `-39.1%` (`4.257 ms` to `2.592 ms` p50), while `CacheWriteTracker` + dirty-checks skip disk writes completely on unchanged poll/refresh ticks (`persist_poll_steady_state` `-95.8%` in PR `#303`).
4. **Per-message `RegExp` compilation and Immer bulk traversal in `apps/desktop` (Resolved)**:
   Caching 64 fallback mention regexes + `@` fast-paths eliminated the `14.798 ms` mention parse spike (`0.167 ms` p50, safely under the `16.6 ms` 60fps frame budget). Bypassing Immer proxy traversal on bulk updates cut `ThreadsUpdated` `-93.2%` (`5.089 ms` to `0.348 ms`) and store bootstrap `-94.0%` (`2.651 ms` to `0.160 ms`).

---

## 5. Recommendations & Comparison Matrix

| Target Module                  | Baseline Bottleneck                                                                                                 | Implemented Optimization (`2eba1b2`)                                                                                            | Verified Delta (p50)                                                                                       | Status   |
| :----------------------------- | :------------------------------------------------------------------------------------------------------------------ | :------------------------------------------------------------------------------------------------------------------------------ | :--------------------------------------------------------------------------------------------------------- | :------- |
| `storage/` (`#301`)            | `31.15%` CPU in `sqlite3Prepare`; unbatched WAL cipher overhead; `28%` write/rename syscalls                        | `prepare_cached` (`cap = 64`); `upsert_messages_batch` + `IS NOT` guard; `SlimThreads` stream & no-op skip                      | `persist_threads` `-69.4%` (`7.34 ms`); batch `1000m` `21.51 ms` (`7.85x`); cache save `-39.1%`            | Verified |
| `core/` & `services/` (`#303`) | Duplicate `threads_cache` writes per poll/ws tick; full `Vec<Thread>` clones; uncoalesced cold media renders        | `CacheWriteTracker` write elision; move-and-return store writes; `RenderedMediaCoordinator` + watch coalescing; borrow WS loops | `persist_poll` `85.64 -> 3.56 ms`; cold media coalesce `126.29 -> 17.94 ms`; warm hit `0.000 ms`           | Verified |
| `apps/desktop/src/` (`#299`)   | `14.80 ms` mention parse per 500 msgs; `5.09 ms` `ThreadsUpdated`; `2.65 ms` bootstrap; `459 kB` main JS chunk      | 64-entry LRU `buildFallbackRegex` + `@` guard; non-Immer bulk merge/hydrate; `React.lazy` for 8 modals/tabs                     | Mentions `-98.9%` (`0.17 ms`); `ThreadsUpdated` `-93.2%` (`0.35 ms`); bootstrap `-94.0%`; `index` `288 kB` | Verified |
| `protocol/` (`#302`)           | O(N^2) `merge_previews` & `deduplicate_threads`; cloned `Value` deserialization; per-chunk ZDB4 key & buffer allocs | `HashMap`/`HashSet` indexing; `&Value` `Self::deserialize`; stack `Zeroizing<[u8; 32]>` + in-place decrypt; fewer allocs        | `deduplicate_threads` `-96.6%` (`0.98 ms`); `merge_previews` `-84.5%` (`6.03 ms`); `ParamCipher` `-23.9%`  | Verified |
| `alolite-desktop` release host | Cold startup `~214–226 ms`; idle RAM `296.9 MiB` PSS (`WebKitWebProcess` `157.8 MiB`)                               | Baseline release host probed against updated `main` + split frontend bundle                                                     | API `212.8 ms` (`-0.6%`), WebKit `223.9 ms` (`-0.7%`), Idle PSS `318.4 MiB` (`+21.5 MiB`)                  | Verified |
