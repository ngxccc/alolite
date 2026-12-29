# Testing fixture standards

Tests run with `cargo test --locked` across Linux, Windows, and macOS in CI, and live in the crate they cover.

## 1. Test hierarchy

| Level                  | Location                                                | Naming                               |
| :--------------------- | :------------------------------------------------------ | :----------------------------------- |
| **Unit**               | `#[cfg(test)] mod tests` at the bottom of the module    | `mod tests` + descriptive `fn` names |
| **Module integration** | `tests/` directory when multiple modules must cooperate | `tests/<area>_integration.rs`        |
| **Protocol fixture**   | `tests/` + `re-notes/` fixtures                         | `tests/protocol_<topic>.rs`          |

Use the naming pattern `fn <behaviour>_when_<condition>()`.

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upsert_is_idempotent_for_same_msg_id() { /* INV-4 */ }
}
```

Rules:

- Test one behaviour per test so a failure names the broken behaviour.
- Tests must not touch the network. Use fixtures for Zalo responses, never live calls.
- Tests must not read or write the user's real `session.json` or database.
- Tag assertions that verify a domain invariant with `// (INV-N)`.

## 2. Test fixtures

There is no DB-backed factory system. Use small builders and static fixtures.

| Pattern                 | Location                                              | Rule                                                                                    |
| :---------------------- | :---------------------------------------------------- | :-------------------------------------------------------------------------------------- |
| **Static JSON fixture** | `tests/fixtures/<name>.json`                          | Sanitized capture; never contains cookies, `zpw_sek`, `zpw_enk`, IMEI or phone numbers. |
| **Builder**             | `tests/common/mod.rs` or inline `fn sample_message()` | Defaults are valid; override only the field under test.                                 |
| **Object mother**       | `fn standard_thread()`, `fn group_thread()`           | Named domain presets for readability.                                                   |
| **In-memory store**     | `MessageStore::open(":memory:")`                      | Mandatory for store tests.                                                              |

Rules:

- Commit fixture files only after redaction, and state the source date and `error_code` in a companion comment or filename such as `get_last_msgs_2026-10-21.json`.
- No fixture may contain real user data.
- Builders return plain structs without hidden global state.

## 3. SUT isolation

- Test the module under test directly. Do not route through the GUI or worker unless the boundary is the SUT.
- GUI and worker tests assert on emitted `WorkerEvent`s, not rendered pixels.
- Crypto tests are known-answer tests where fixed key and fixed plaintext produce fixed ciphertext.
- Network-dependent behaviour is tested by parsing recorded frames, not by calling Zalo.

## 4. What must be tested

| Area                                      | Minimum coverage                                                                                                             |
| :---------------------------------------- | :--------------------------------------------------------------------------------------------------------------------------- |
| `protocol/crypto.rs`                      | AES roundtrip, known-answer test cases, `md5_hex_bytes` test case, `sign_key` parameter set.                                 |
| `protocol/param_cipher.rs`                | Encode/decode roundtrip + known-answer test case.                                                                            |
| `protocol/registry/`                      | Strict ID sorting/uniqueness (`COMMAND_REGISTRY`), domain fallback coverage, `Session` candidate resolution, `ws::cmd_name`. |
| `storage/`                                | Upsert idempotency, delete-for-me, thread ordering, `ZDB4.0`/`BinNet` archive ingest (`INV-4`).                              |
| `protocol/socket.rs`                      | Frame encode/decode, unknown-frame survival, inflate path.                                                                   |
| `protocol/session/`                       | `session.json` / `device.json` roundtrip, cookie attachment, `Domains` healing/failover, Privacy Guard, expiry handling.     |
| `protocol/messaging/{threads,polling}.rs` | `ChatMessage` wire parsing, `PollState`, `merge_previews`/`merge_group_history`, `MessageIdentityIndex` (`INV-4`).           |
| `protocol/endpoints.rs`                   | Service lookup for every key in `SERVICE_MAP_V3` and `EXTENDED_FALLBACK_MAP`.                                                |

Protocol parsing changes require a fixture-backed test. If a case cannot be tested automatically, document manual verification steps in the PR, including the device, flow, and observed `error_code`.

## 5. Test data secrets

- Never use a live session in tests.
- Never commit captured traffic that still contains credentials.
- Use fake identifiers such as `user-1`, `thread-1`, and `msg-0001`.
- If real data is needed for reproduction, keep it out of Git and describe how to obtain it in `re-notes/`.

## 6. Running tests

```bash
cargo test --locked            # full suite
cargo test crypto              # filter by module/name
cargo test -- --nocapture      # show logs for a failing test
```

- A PR must not reduce coverage of the module it touches.
- Flaky tests are bugs. Fix them or quarantine them with a tracked `// TODO(#id)` and an issue.

## 7. Performance benchmarks

- Any change to the polling loop, media cache, or history pagination must include before and after measurements in the PR.
- Output benchmarks as a deterministic table or JSON with `task`, `iterations`, `min_ms`, `avg_ms`, `p50_ms`, `p95_ms`, and `p99_ms`.
- Do not include emojis or decorative banners in benchmark output.
- Report the hardware, OS, and dataset size alongside the numbers.

## 8. Review checklist

- [ ] New behaviour has a test that fails before the change.
- [ ] Fixtures are sanitized and dated.
- [ ] Store tests use `:memory:`.
- [ ] Invariant assertions are tagged `(INV-N)`.
- [ ] Tests use no network, no real `session.json`, and no real user database.
