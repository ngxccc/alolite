---
status: Proposed
date: 2026-12-04
deciders: Ming2k8-Coder, ngxccc
---

# 11. OS Keyring master key and session envelope encryption

## Context

`alolite-core` previously persisted session credentials (`zpw_sek`, `zpw_enk`, `secret_key_b64`, `session_key`, and companion identity keys) in plaintext JSON inside `session.json` and per-account snapshots (`accounts/<uin>.json`). Even with `0600` file permissions, any local process or backup reading the user data directory could extract active session tokens and AES keys.

- **Target Module**: `crates/alolite-core/src/common/keyring_store.rs`, `crates/alolite-core/src/protocol/session/persistence.rs`
- **Issue Reference**: `#184` (split from `#142`)

## Decision

Store a single 32-byte CSPRNG `local-master-key` (`getrandom::fill`) in the OS Keyring via `keyring` (`3.6`, using pure-Rust `async-secret-service` + `tokio` + `crypto-rust` on Linux, `windows-native` on Windows, and `apple-native` on macOS with zero `openssl` or `libdbus-1-dev` dependency), and encrypt all session secret fields (`SessionSecretsPayload`) with `AES-256-GCM` using a fresh 12-byte CSPRNG nonce per save into `SavedSession::encrypted_secrets` (`v: 1`).

To preserve `INV-3` (no blocking I/O on Tokio worker threads or while holding `self.session.lock().await`) and avoid nested Tokio runtime panics from `async-secret-service`, `OsKeyringBackend` executes OS Keyring IPC on a dedicated OS thread (`run_os_keyring_op`), and all async callers (`CoreEngine`, `qr::flow`, `alolite-mcp`) dispatch `Session::save_to_file` / `load_from_file` through `tokio::task::spawn_blocking` outside `self.session.lock()`.

Non-secret account metadata (`uin`, `display_name`, `avatar`) remains in `SavedSession::login` so `account_manager` continues to list and switch accounts without storing plaintext secrets on disk. Legacy plaintext `session.json` files are read on load and automatically upgraded in-place to encrypted-at-rest (`encrypted_secrets`) so subsequent account snapshots never copy plaintext credentials. If the OS Keyring is unavailable, `MasterKeyStore` returns `KeyringError::Unavailable` rather than falling back to a hardcoded default key, and `CoreEngine` surfaces the failure via `CoreEvent::StatusUpdate` and structured logs.

## Positive Consequences

- Zero plaintext session secrets (`zpw_sek`, `zpw_enk`, `secret_key_b64`, `session_key`, companion keys) are written to `session.json` or `accounts/<uin>.json`.
- Account switching (`account_manager::switch_to_account`) and multi-account snapshots continue to work atomically via a single master key entry, avoiding platform entry-size limits (such as Windows Credential Manager's 2,560-byte cap).
- Provides a reusable `MasterKeyStore` (`MasterKeyBackend` trait + `InMemoryKeyringBackend`) that #185 (SQLCipher DB encryption) can reuse directly and that runs deterministically in CI without D-Bus.

## Negative Consequences / Risks

- Headless environments without an active SecretService / Keychain / Credential Manager cannot persist new encrypted sessions until an OS keyring daemon is available.
- Deleting or resetting the OS Keyring entry invalidates existing `encrypted_secrets` blobs on disk, requiring a fresh QR login.

## Explicit Tradeoffs

- **Single master key + `AES-256-GCM` envelope encryption vs. storing every secret field as separate keyring entries.** Accept envelope encryption in `session.json` so account snapshots remain self-contained files and stay well under OS credential size limits.
- **Fail closed (`KeyringError::Unavailable`) vs. fallback to a static/derived local key.** Fail closed per `docs/standards/security-and-cryptography.md` §3 so disk persistence never silently degrades to obfuscation.
