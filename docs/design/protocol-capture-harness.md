# Protocol Capture Harness

Local tooling under `scripts/protocol-harness/` for capturing, decrypting, redacting, and summarizing HTTP and WebSocket protocol traffic across all AloLite API domains.

## Overview

The harness pairs two workflows with a single zero-dependency Bun decoder (`bun run harness:decode`):

1. **Browser DevTools HAR export** (recommended): zero extra tooling; captures HTTP requests and WebSocket frames (`_webSocketMessages`) directly from Chromium or Firefox DevTools.
2. **`mitmproxy` live JSONL capture** (`scripts/protocol-harness/mitm_capture.py`): captures traffic from desktop clients or long sessions into a local JSONL file while dropping all HTTP headers in memory.

Every decoded HTTP request is matched against `crates/alolite-protocol/src/registry/http_table.rs` so output entries are automatically annotated with their registered `cmdId`, `domain`, and `registered` status.

## Compliance Rules

Follow `docs/standards/compliance-and-ip.md` for all protocol analysis work:

- Keep raw captures (`.har`, `.jsonl`, `session.json`) in gitignored locations (`temp/` or `re-notes/`).
- Never commit raw captures, cookies, session keys, media keys, or personal identifiers.
- Commit only clean-room specifications, JSON schema summaries (`--schema`), or synthetic test fixtures.

## Workflow A: Browser DevTools HAR

1. Open the target web client in Chromium DevTools -> **Network** tab -> enable **Preserve log**.
2. Perform the exact user action you want to inspect (for example, sending a message, creating a poll, or starting a group screen share).
3. Right-click inside the Network list -> **Save all as HAR with content** -> save to `temp/capture.har`.
4. Decode and redact locally:

```bash
bun run harness:decode -- \
  --input temp/capture.har \
  --session path/to/session.json \
  --anonymize-ids \
  --out temp/decoded.json
```

## Workflow B: Live Capture With mitmproxy

1. Start `mitmdump` with the repo addon (default output is `temp/protocol-capture.jsonl`, default path filter is `/api/`):

```bash
CAPTURE_OUT=temp/protocol-capture.jsonl \
  mitmdump -q -s scripts/protocol-harness/mitm_capture.py
```

2. Point the client at the local proxy, reproduce the flow, then stop `mitmdump`.
3. Decode and redact the JSONL file:

```bash
bun run harness:decode -- \
  --input temp/protocol-capture.jsonl \
  --session path/to/session.json \
  --anonymize-ids \
  --out temp/decoded.json
```

## Filtering Options

Inspect available presets and the loaded `http_table.rs` command count:

```bash
bun run harness:decode -- --list-domains
```

Common filtering modes:

| Flag                    | Purpose                                                           |
| ----------------------- | ----------------------------------------------------------------- |
| `--domain all`          | Decode all captured HTTP API calls and WebSocket frames (default) |
| `--domain call`         | Filter to `VoiceCall` endpoints                                   |
| `--domain group-call`   | Filter to `/api/voicecall/group/` and screen-share traffic        |
| `--domain chat`         | Filter to `Chat`, `Conversation`, `Reaction`, and E2EE domains    |
| `--domain group`        | Filter to `Group`, `GroupBoard`, `GroupCloud`, and `GroupPoll`    |
| `--domain unregistered` | Surface only HTTP paths missing from `http_table.rs`              |
| `--domain <ApiDomain>`  | Match any exact `ApiDomain` variant name (case-insensitive)       |
| `--filter <regex>`      | Apply an additional regex filter to URL, path, or WS payload      |

## Schema Extraction

Use `--schema` to collapse a decoded capture into clean JSON key/type skeletons grouped by endpoint and WebSocket `(cmd, subCmd)`:

```bash
bun run harness:decode -- \
  --input temp/capture.har \
  --session path/to/session.json \
  --domain group-call \
  --schema \
  --out temp/group-call-schema.json
```

## Single-Payload Decode

Decrypt and redact a single Base64 `params` or response `data` string directly:

```bash
ZPW_ENK="<your-zpw-enk>" bun run harness:decode -- --raw "<base64-payload>"
```
