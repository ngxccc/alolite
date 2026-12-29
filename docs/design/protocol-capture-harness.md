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

Best for web-available domains (`chat`, `group`, `social`, `media`, `auth`, `sync`). Note that the web client (`chat.zalo.me`) does not expose voice, video, or group call features — use Workflow B below for `call` and `group-call` captures.

1. Open the target web client in Chromium DevTools -> **Network** tab -> enable **Preserve log**.
2. Perform the exact user action you want to inspect (for example, sending a message or creating a poll).
3. Right-click inside the Network list -> **Save all as HAR with content** -> save to `temp/capture.har`.
4. Decode and redact locally:

```bash
bun run harness:decode -- \
  --input temp/capture.har \
  --session path/to/session.json \
  --anonymize-ids \
  --out temp/decoded.json
```

## Workflow B: Desktop Client Capture With mitmproxy

Use this workflow for features only available on the desktop client (Zalo PC), including 1:1 calls, group calls, and group screen-share signaling (`call` / `group-call`), without modifying or unpacking the desktop application.

### Windows (PowerShell)

1. Install `mitmproxy` (if not installed):

```powershell
winget install mitmproxy.mitmproxy
```

2. Start `mitmdump` from the repository root (PowerShell syntax for environment variables):

```powershell
$env:CAPTURE_OUT = "temp\protocol-capture.jsonl"
mitmdump -q -s scripts\protocol-harness\mitm_capture.py
```

3. Trust the local `mitmproxy` root CA certificate (generated on first run under `%USERPROFILE%\.mitmproxy\`):

```powershell
certutil -addstore -user Root "$env:USERPROFILE\.mitmproxy\mitmproxy-ca-cert.cer"
```

(You can also double-click `mitmproxy-ca-cert.cer` -> **Install Certificate** -> **Current User** -> **Trusted Root Certification Authorities**.)

4. Fully quit Zalo PC (including the system tray icon), then launch it routed through the local proxy:

```powershell
& "$env:LOCALAPPDATA\Programs\Zalo\Zalo.exe" --proxy-server=http://127.0.0.1:8080
```

(If your install path differs, check the shortcut target or enable **Settings -> Network & internet -> Proxy -> Manual proxy setup** with `127.0.0.1` port `8080`.)

5. Reproduce the target flow (for example, starting and stopping a group screen share), then stop `mitmdump` with `Ctrl+C`.
6. Decode, redact, and extract schemas locally (or copy `temp\protocol-capture.jsonl` to your dev machine):

```powershell
bun run harness:decode -- `
  --input temp\protocol-capture.jsonl `
  --session path\to\session.json `
  --domain group-call `
  --anonymize-ids `
  --schema `
  --out temp\group-call-schema.json
```

### Linux

1. Start `mitmdump` with the repo addon (default output is `temp/protocol-capture.jsonl`, default path filter is `/api/`):

```bash
CAPTURE_OUT=temp/protocol-capture.jsonl \
  mitmdump -q -s scripts/protocol-harness/mitm_capture.py
```

2. Trust the local `mitmproxy` root CA certificate in your OS trust store:

```bash
sudo trust anchor ~/.mitmproxy/mitmproxy-ca-cert.pem
```

3. Launch the desktop client routed through the local proxy (`127.0.0.1:8080`):

```bash
<zalo-desktop-executable> --proxy-server=http://127.0.0.1:8080
```

4. Reproduce the target flow, stop `mitmdump`, then decode and extract schemas:

```bash
bun run harness:decode -- \
  --input temp/protocol-capture.jsonl \
  --session path/to/session.json \
  --domain group-call \
  --anonymize-ids \
  --schema \
  --out temp/group-call-schema.json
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
