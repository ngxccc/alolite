# Real-Time WebSocket & Long-Polling Protocol

Domain: `realtime-polling`
Last verified: 2026-12-02
Status: Ground-Truth Verified
Evidence tags: **[O]** Observed directly from live WebSocket/HTTP captures and runtime traces, **[V]** Cross-verified against `alolite-core` socket and polling engines.

> **Clean-Room Compliance Notice (`docs/standards/compliance-and-ip.md`):** This document describes only transport framing, command constants, queue cursors, close codes, and state-machine invariants. No proprietary runtime code or live user credentials are included.

---

## 1. WebSocket Transport (`zpw_ws`) [O, V]

- **Endpoints**: Server-assigned list `config.zpw_ws` from `getServerInfo` (`wss://ws{1..8}-msg.chat.zalo.me/?zpw_ver=695&zpw_type=23&t=<ms>`), defined in `crates/alolite-core/src/protocol/endpoints.rs`.
- **Auth Cookie**: `Cookie: zpw_sek=<token>` supplied on the WebSocket upgrade request (`crates/alolite-core/src/protocol/socket/transport.rs`).
- **Outer Binary Frame Layout**:

```text
+------------+--------------+------------+-------------------------+
| Byte 0     | Bytes 1..2   | Byte 3     | Bytes 4..N              |
+------------+--------------+------------+-------------------------+
| u8 version | u16 LE cmd   | u8 subCmd  | UTF-8 JSON frame string |
+------------+--------------+------------+-------------------------+
```

- **Auth & Cipher Key Exchange (`cmd = 1, subCmd = 1, AUTHEN`)**:
  - Server sends initial `cmd = 1` envelope containing encrypted/compressed payload (`enc = 2` denotes gzip-compressed payload encrypted under the negotiated 16-byte WebSocket cipher key).
  - Decrypted `AUTHEN` body supplies shard queue descriptors:
    - `qCmds`: message/session pull queues (observed: `513_0`, `516_0`, `518_0`, `510_1`, `511_1`).
    - `ctrl_qCmds`: control/reaction pull queues (observed: `610_1`, `611_1`, `603_1`).
    - `bk_cmds`: acknowledgment queue map (e.g. `610_1 -> 610_0`, `611_1 -> 611_0`, `603_1 -> 603_0`, `510_1 -> 510_0`, `511_1 -> 511_0`).

---

## 2. Offline Pull Queue Cursor Persistence (`2026-12-02`) [O, V]

Upon receiving `AUTHEN`, the client issues initial pulls across all `ctrl_qCmds` and `qCmds`:

```text
-> pull <queueName> <reqId> lastId=<persisted cursor or 1>
```

- **Invariant**: Each queue's monotonic `lastId` and bounded `preIds` window (up to 10 recent seen IDs) **must** be persisted across restarts (stored in SQLite `sync_state` under `ws_queue_state` by `alolite-core`).
- **Observed Impact (`2026-12-02`)**: Resuming with persisted `lastId` values returns small empty frames (`~184–285 B` inflated gzip) on reconnect, whereas missing/unpersisted cursors trigger multi-page offline backlog replays (`6.4 KB–17.7 KB` per queue on every boot).

---

## 3. WebSocket Command & Close-Code Catalog [O]

Source of truth: `crates/alolite-core/src/protocol/registry/ws.rs`.

### 3.1 Core Session & Heartbeat

| `cmd` | Symbolic Name | Purpose                                                                            |
| ----: | :------------ | :--------------------------------------------------------------------------------- |
|   `1` | `AUTHEN`      | Session authentication handshake returning `key`, `qCmds`, `ctrl_qCmds`, `bk_cmds` |
|   `2` | `PING`        | Keep-connection heartbeat (`KEEP_CONNECTION`, `subCmd = 1                          | 2`) |
|   `4` | `PING_ACTIVE` | Active user presence heartbeat (`KEEP_ACTIVE`)                                     |

### 3.2 Message Push & Pull

|         `cmd` | Symbolic Name                                            | Purpose                                                                               |
| ------------: | :------------------------------------------------------- | :------------------------------------------------------------------------------------ |
|         `501` | `PUSH_MSG_1_1`                                           | Real-time incoming 1-1 message                                                        |
|         `502` | `PUSH_STATUS_1_1`                                        | 1-1 typing, delivered, and seen status push                                           |
|         `504` | `CLEAR_UNREADS_1_1`                                      | Cross-device unread clear for 1-1 conversations                                       |
|         `510` | `PULL_MSG_1_1`                                           | Offline 1-1 message queue pull                                                        |
|         `511` | `PULL_MSG_GROUP`                                         | Offline group message queue pull                                                      |
|         `513` | `PULL_MSG_LEGACY_513`                                    | Legacy queue pull                                                                     |
|         `521` | `PUSH_MSG_GROUP`                                         | Real-time incoming group message                                                      |
|         `522` | `PUSH_STATUS_GROUP`                                      | Group delivered and seen status push                                                  |
|         `524` | `CLEAR_UNREADS_GROUP`                                    | Cross-device unread clear for groups                                                  |
|         `530` | `PUSH_LIST_INTERACTIVE_FILE`                             | Interactive file state push                                                           |
|         `532` | `VERIFY_MSG`                                             | Queue integrity verification                                                          |
|         `533` | `HAS_MSG`                                                | Pending queue notification triggering `GET_MSG` (`570`)                               |
|         `534` | `PUSH_MISS_MSG`                                          | Missed message replay push on reconnect                                               |
| `536` / `537` | `SUBMIT_INTERACTIVE_FILE` / `PULL_LIST_INTERACTIVE_FILE` | Interactive file state submission / pull                                              |
|         `570` | `GET_MSG`                                                | Batch pull of queued messages (`max_msg_get = 20`, `{ queueId, ids, lastId, reqId }`) |
|         `571` | `PRELOAD`                                                | Initial preload over WebSocket                                                        |
| `575` / `576` | `GET_STATUS_MSG` / `GET_STATUS_MSG_GROUP`                | Fetch delivery/read state                                                             |
| `577` / `578` | `GET_LAST_DELIVER_SEEN` / `GET_LAST_SEEN_CHAT_CONTAINER` | Fetch read-point cursors                                                              |

### 3.3 Controls, Reactions, VoIP, Sync & Cloud

|                 `cmd` | Symbolic Name                                                            | Purpose                                                                                                                                                                                                                                      |
| --------------------: | :----------------------------------------------------------------------- | :------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
|            `514..582` | `E2EE_*` (`SignalCommands`)                                              | Signal E2EE prekey/session/message frames (see `re-notes/specs/sync-and-e2ee.md`)                                                                                                                                                            |
| `590` / `591` / `592` | `SYNC_MESSAGE_*`                                                         | Sync V2 request, session deletion ack, mobile wake-up                                                                                                                                                                                        |
|                 `600` | `CTRL_TESTING`                                                           | Control-plane diagnostic probe                                                                                                                                                                                                               |
|                 `601` | `CTRL_PUSH_CTRL`                                                         | Real-time control push (`syncmsgmb`, `transfer_msg`, `transfer_sync2`, `file_done`, `mute`, `pin`, `group`, `emoji_status`, `mark_unread`, `quick_message`, `ban_media`, `my_settings`, `hidden_chat` (`add_remove`, `change_pin`, `reset`)) |
|                 `602` | `CTRL_ACTION`                                                            | Client-originated control action                                                                                                                                                                                                             |
|                 `603` | `CTRL_PULL_CTRL`                                                         | Offline control queue pull                                                                                                                                                                                                                   |
|                 `604` | `CTRL_PULL_VOIP`                                                         | VoIP signaling event queue pull                                                                                                                                                                                                              |
|         `610` / `611` | `CTRL_PULL_REACT` / `CTRL_PULL_REACT_BIG_GR`                             | Offline reaction queue pulls (standard / large group)                                                                                                                                                                                        |
| `612` / `613` / `614` | `CTRL_PUSH_REACT` / `CTRL_PUSH_CLEAR_REACT` / `CTRL_GET_LAST_SEEN_REACT` | Real-time reaction push, clear, and seen cursor sync                                                                                                                                                                                         |
| `620` / `621` / `623` | `CLOUD_*`                                                                | My Cloud push, verification prompt, migration completion                                                                                                                                                                                     |
|            `630..634` | `BACKUP_*`                                                               | PC-to-Mobile encrypted backup session commands                                                                                                                                                                                               |
|                 `701` | `GET_IN_APP_PAYMENT_LINK`                                                | In-app payment link lookup                                                                                                                                                                                                                   |
|                 `800` | `GET_MEDIA_UPLOAD_URL`                                                   | Multi-site CDN upload host allocation                                                                                                                                                                                                        |
|                `3000` | `MAX_CONNECTION`                                                         | Concurrent WebSocket cap notification                                                                                                                                                                                                        |

### 3.4 Custom Close & Internal Error Codes

|         Code | Name                        | Meaning                                   |
| -----------: | :-------------------------- | :---------------------------------------- |
|       `3000` | `CLOSE_NOT_AUTHENTICATED`   | Authentication missing/rejected           |
|       `3001` | `CLOSE_READ_MAX_CONNECTION` | Concurrent socket limit exceeded          |
|       `3002` | `CLOSE_NOT_FOUND_WORKER`    | Target shard worker not found             |
|       `3003` | `CLOSE_KICK_CONNECTION`     | Session superseded or logged out remotely |
|       `2021` | `RECONNECT_BY_PING_TIMEOUT` | Heartbeat pong timeout                    |
|       `2022` | `DECOMPRESS_FAIL`           | Gzip/zlib payload decompression error     |
| `5017..5020` | Internal timeouts           | Offline control/close/reconnect timeouts  |

---

## 4. Long-Polling (`lp_chat` / `getChatFromPolling`) & Multi-Queue Cursors [O, V]

- **Hosts**: Message polling uses `zpw_chts_new` (e.g., `https://p4-msg-chat.zaloapp.com`); control polling uses `zpw_ctrs_new` (e.g., `https://p4-ctl-chat.zaloapp.com`).
- **Observed Live Response Shape (`2026-12-02`)**:
  - `data.queueStatus` exposes numeric string keys **`"1"`, `"2"`, `"3"`, `"7"`, `"8"`, `"15"`, and `"16"`**, alongside `msgs[]`, `groupMsgs[]`, `more`, `lastActionId`, and optional `resetLastActionId`.
  - Each `queueStatus[k]` entry holds `{ evict, ids, lastId }`.

### Cursor-Space & Drain Invariants (`2026-12-02`)

1. **Track every numeric `queueStatus` key**:
   - Queue **`"16"`** carries historical/recent `groupMsgs[]`.
   - Omitting `"16"` (or limiting tracked keys to `1..=3`) from the outbound Base64 `queues` query parameter leaves `lp_chat` returning `more = true` (`1`) and replaying duplicate `groupMsgs[]` on every poll cycle.
   - Sending updated cursors for all returned numeric keys drains queue `"16"` cleanly to `more = false` with `groupMsgs.length == 0`.
2. **Respect incompatible `actionId` vs `msgId` cursor spaces**:
   - Queues `"1"`, `"7"`, `"8"` advance on **14-digit `actionId`** cursors (matching `resetLastActionId`).
   - Queues `"15"` and **`"16"`** advance on **13-digit `msgId`** cursors.
   - When `resetLastActionId` is present on a poll response, it **must only** overwrite `actionId`-space queues (`1`, `2`, `3`, `7`, `8`, uninitialized `"1"`, or equal-length keys) — never overwrite 13-digit `msgId` queues such as `"15"` and `"16"` (`crates/alolite-core/src/protocol/messaging/polling/state.rs`).

---

## 5. Open Questions [U]

- Complete field semantics distinguishing minor control queue IDs `"7"` vs `"8"` vs `"15"` when empty vs populated under high-volume group notifications.
