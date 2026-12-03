# Security and cryptography standards

This threat model covers a local desktop client holding a live Zalo session. The main risks are credential leakage, session theft, and protocol misuse.

## 1. Secret inventory

- `session.json` holds `zpw_sek`, `zpw_enk`, cookies, and IMEI. Keep it gitignored, never log or commit it, never copy it into reports or backups, and never send it outside Zalo hosts. Derive AES keys from `zpw_enk` in memory only.
- Passwords live in memory only. Never persist or log a password.
- Local databases and captures (`*.db`, `re-notes/local/`, `dump/`) stay gitignored. Clean-room protocol specifications live in `re-notes/specs/`.

## 2. Secret handling in code

- Never interpolate secrets into errors, logs, panics, or UI toasts:

  ```rust
  // Bad
  anyhow!("login failed with cookie {cookie}")
  // Good
  anyhow!("login failed: session cookie rejected (error_code 600)")
  ```

- Never `#[derive(Debug)]` on session structs. Implement a manual `Debug` that redacts secret fields.
- Zeroize derived key material after use via `zeroize`, or minimize its lifetime.

## 3. `session.json` lifecycle

1. Write the file atomically using a temporary file and rename, with `0600` permissions on Unix.
2. On read error or corruption, treat the session as logged out. Never fall back to a default key.
3. On session expiry (`600` or `-102`) or explicit logout, delete the file and restart QR login.

## 4. Cryptography rules

- **AES-CBC with PKCS#7 and a zero IV.** Match the Zalo `params` server contract verbatim. Never invent cipher flows (`INV-1`, and the server rejects invalid payloads with `18060`).
- **AES-GCM.** Use a fresh CSPRNG nonce per local at-rest payload, and never reuse a nonce.
- **MD5.** Use MD5 only for `signkey` protocol compatibility, never for passwords or integrity checks.
- **Randomness.** Generate IDs, salts, and nonces from an OS CSPRNG (`getrandom` or `OsRng`), never from time-seeded PRNGs.
- **Secret comparison.** Compare MACs, hashes, and tokens in constant time with `subtle`, never with `==`.
- **Crypto changes.** Any cryptography change requires an ADR in `docs/adr/` and a known-answer test.

## 5. Input and content safety

Treat messages, names, stickers, link previews, filenames, and raw JSON as untrusted:

- Render them as text, and never interpret them as markup, commands, or paths.
- Bound lengths, counts, nesting depth, and archive entry paths to prevent path traversal.
- Parse and allowlist URL schemes before opening.
- Write files only under app-owned directories with sanitized names.

## 6. Logging and telemetry

- Log only identifiers (`thread_id`, `msg_id`) and `error_code`. Never log secrets, phone numbers, or message bodies.
- Truncate raw payloads with `truncate(&text, 200)` and redact known secret fields before logging.
- Keep logs local. Do not add remote telemetry without an ADR and explicit user consent.

## 7. Dependencies and supply chain

- `cargo deny check`, invoked via `make deny` and in CI, must pass with no vulnerable, yanked, banned, or disallowed-license crates.
- Enforce `rustls` over native TLS (`openssl` and `native-tls` are banned in `deny.toml`).
- Commit `Cargo.lock` and review lockfile diffs in PRs.
- Include a one-line justification in the PR for any new crypto, network, or parsing crate, and reject crates that make outbound network requests.

## 8. Release and distribution

- Build release artifacts only in CI from tagged commits. Never publish local unsigned binaries.
- Never embed credentials, dev tokens, or debug endpoints in release builds.
- Exclude `dump/`, `qr.png`, `call_relay.json`, and `session*.json` from packages and artifacts.

## 9. Incident response

If a secret leaks in a commit, issue, screenshot, or log:

1. Revoke the session in the Zalo mobile app under Login History or Active Sessions.
2. Delete the exposed file or comment.
3. Rotate any derived credentials.
4. Document the incident and prevention in an ADR or issue.

## 10. Review checklist

- [ ] No secrets appear in code, logs, errors, or tests.
- [ ] File writes are atomic and permission-restricted (`0600` for secrets).
- [ ] Secret comparisons run in constant time via `subtle`, and CSPRNG nonces are never reused.
- [ ] Untrusted inputs are bounded and never interpreted as code or paths.
- [ ] `cargo deny check` (`make deny`) passes.
