---
status: Proposed
date: 2026-12-04
deciders: Ming2k8-Coder, ngxccc
---

# 12. SQLCipher encryption for local SQLite history databases

## Context

`alolite-core` stores chat threads, messages, and sync cursors in per-account SQLite databases (`accounts/<uin>_history.db`). After moving session secrets behind the OS Keyring (`ADR 0011`), unencrypted `*_history.db` files remained readable as plaintext `SQLite format 3` files on disk.

- **Target Module**: `crates/alolite-core/Cargo.toml`, `crates/alolite-core/src/common/keyring_store.rs`, `crates/alolite-core/src/storage/mod.rs`, `crates/alolite-core/src/storage/importer/mod.rs`, `crates/alolite-core/src/core/engine/{mod,auth,store_handle}.rs`, `crates/alolite-core/src/bin/alolite-mcp.rs`, `deny.toml`, `.github/actions/setup-rust/action.yml`, `packaging/windows/package-windows.ps1`
- **Issue Reference**: `#185` (split from `#142`)

## Decision

1. **Bundled SQLCipher & C-layer crypto linkage**: Enable `rusqlite`'s `bundled-sqlcipher` feature (`sqlcipher-src`), avoiding the banned `openssl-sys` Rust crate while scoping `deny.toml` license exceptions (`blessing`, `WTFPL`) strictly to `sqlcipher-src`. Note that `libsqlite3-sys` still links native `libcrypto` at the C build-script layer on Linux and Windows (and `Security.framework` on Apple platforms); therefore Windows CI installs a pinned OpenSSL 3.x release and `packaging/windows/package-windows.ps1` bundles `libcrypto-3-x64.dll` into the NSIS installer alongside `alolite-desktop.exe`.
2. **HKDF-SHA256 domain separation & cached `SqlCipherKey`**: Derive a dedicated 256-bit SQLCipher key from the OS Keyring `local-master-key` via RFC 5869 HKDF-SHA256 (`info = b"alolite/sqlcipher-history-db/v1"`), never reusing the raw AES-256-GCM session key directly. Wrap the 64-character lowercase hex representation in a zeroized, `Debug`-redacted `SqlCipherKey` newtype, and cache the loaded master key in zeroized memory inside `MasterKeyStore` (invalidated on `delete_master_key`) so hot-path DB opens do not spawn an OS thread or perform Keyring IPC per operation.
3. **Encrypted open, `0600` permissions, and safe plaintext migration**:
   - All file-backed `MessageStore` databases open through a shared helper executing `PRAGMA key = "x'<64-hex>'"` immediately after `Connection::open`, enforce `0600` permissions on Unix, and verify readability before running `init_connection`.
   - Existing plaintext `SQLite format 3` `*_history.db` files migrate automatically under both an in-process mutex and an OS-level exclusive file lock (`<db>.sqlcipher.lock`): verify `PRAGMA user_version <= CURRENT_SCHEMA_VERSION` **before** exporting, check `PRAGMA wal_checkpoint(TRUNCATE)` returns `busy == 0`, pre-create the `.tmp` target with `0600` permissions guarded by an RAII cleanup guard, run `ATTACH DATABASE ... AS encrypted KEY ...` -> `SELECT sqlcipher_export('encrypted')` -> copy `PRAGMA user_version`, verify the encrypted `.tmp` opens and matches `user_version`, atomically `fs::rename`, and clean up `-wal`/`-shm` sidecars.
   - Both `CoreEngine::load_startup_session` (including pre-loaded sessions) and `alolite-mcp` run fault-tolerant startup bulk migration across legacy and `accounts/*_history.db` files, logging individual failures without aborting remaining accounts.
4. **Read-only backup imports & `:memory:` tests**: In-memory `:memory:` databases remain unencrypted. External backup imports (`storage/importer/mod.rs`) open plaintext backups via `MessageStore::open_unencrypted` with `SQLITE_OPEN_READ_ONLY` (skipping `init_connection`, WAL, and schema migrations) and encrypted AloLite backups via `MessageStore::open_with_keyring_readonly`, guaranteeing user backup files are never mutated in place. Integration tests inject `InMemoryKeyringBackend` via `CoreEngineBuilder::key_store` and `MessageStore::open_with_keyring` so headless CI runs without D-Bus.

## Positive Consequences

- `accounts/<uin>_history.db` is encrypted at rest with a domain-separated key and `0600` Unix permissions, unreadable without the OS Keyring master key.
- Existing users upgrade seamlessly across Desktop and MCP without losing local message history or bumping schema `user_version`, and newer schema versions are rejected before any destructive migration.
- Hot-path database opens avoid per-operation OS Keyring IPC overhead.
- `deny.toml` remains strict globally with `blessing`/`WTFPL` scoped solely to `sqlcipher-src`, and Windows installers bundle `libcrypto-3-x64.dll`.

## Negative Consequences / Risks

- First build compiles `sqlcipher-src` C sources via `cc-rs`.
- Native `libcrypto` is dynamically linked at the C layer on Linux and Windows (requiring `libcrypto-3-x64.dll` in Windows installer bundles).

## Explicit Tradeoffs

- **Bundled `sqlcipher-src` vs. `bundled-sqlcipher-vendored-openssl`.** Use `bundled-sqlcipher` to avoid the banned `openssl-sys` Rust crate in `deny.toml`, accepting C-layer `libcrypto` linkage and explicit Windows DLL packaging.
- **HKDF-SHA256 derived key vs. raw master key reuse.** Separate the SQLCipher key domain from AES-256-GCM session envelope encryption using existing `hmac` + `sha2` crates with RFC 5869 KAT coverage.
- **Transparent first-open + startup bulk migration vs. manual CLI migration.** Accept brief one-time export latency under cross-process file locking so Desktop and MCP users migrate automatically without losing history.
