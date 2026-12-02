# Mobile-to-PC Message Sync (V1 & V2) and Signal E2EE Protocol

Domain: `sync-e2ee`
Last verified: 2026-12-02
Status: Ground-Truth Verified
Evidence tags: **[O]** Observed in official protocol traffic and universal bundles, **[V]** Cross-verified against live Sync V1 captures and `crates/alolite-core/src/protocol/sync/`.

> **Clean-Room Compliance Notice (`docs/standards/compliance-and-ip.md`):** This document specifies only wire commands, cryptographic state machines, `ZDB4.0`/`BinNet` container layouts, `proto.Sync2.*` Protobuf schemas, and Signal E2EE framing. Zero proprietary code, binary hashes, or private user data are included.

---

## 1. Architectural Overview [O, V]

1. **Sync V1 & Sync V2 Coexist**:
   - **Sync V1**: Ephemeral **RSA-2048** keypair (`PKCS#1 v1.5`), HTTP trigger (`12000`), CDN snapshot download (`.db.crypt`), **`ZDB4.0`** chunked `AES-256-CBC` (64 KiB, zero IV) + XZ/LZMA container containing SQLite 3 files with **`BinNet` binary TLV** rich columns, plus `/api/znoise` (`12390`) plain-to-noised ID resolution.
   - **Sync V2**: Uses Trusted Device companion identity (`IK`) from `QR2` linking (`re-notes/specs/auth-and-session.md`), key exchange & chunk decryption via `zprotoSync2*`, **Zstd** decompression, and **`proto.Sync2.*`** Protobuf chunks (zero SQLite). Dormant in production while `qr_format_trust_device == 0`.
2. **Multi-Device Live Signal E2EE (`deviceId = 2`)**:
   - Subdevice roles: `MOBILE = 0`, `WEB = 1`, `PC = 2`, `SYSTEM = 3`, `UNKNOWN = 6`.
   - Desktop registers its own PreKey bundle (`cmd 540`) and communicates E2EE control/receive over WebSocket (`cmd 514..582`) and outbound messages over HTTP (`16000..16204`).
   - Desktop **never** imports Mobile's `deviceId = 0` Signal ratchet; historical E2EE messages were already decrypted on Mobile and re-encrypted inside Sync V1/V2 backups upon `user_confirm`.

```mermaid
sequenceDiagram
    participant PC as Desktop Client (PC)
    participant Srv as Upstream Server (HTTP + WS)
    participant Mob as Primary Device (Mobile)

    alt Sync V1 (RSA-2048 + SQLite ZDB4.0)
        PC->>PC: Generate ephemeral RSA-2048 keypair
        PC->>Srv: GET /api/message/pull_mobile_msg (12000)
        Srv->>Mob: Push backup export prompt
        Mob-->>Srv: WS cmd 601 transfer_status / user_confirm (pc_name, public_key, user_action=1)
        Mob->>Srv: Upload ZDB4.0 snapshot + RSA_PKCS1(AES_key, public_key)
        Srv-->>PC: WS cmd 601 act_type="syncmsgmb"|"transfer_msg" (url, encrypted_key, format)
        PC->>PC: Decrypt AES key -> AES-256-CBC (64 KiB, IV=0) + XZ/LZMA -> BinNet TLV
        PC->>Srv: GET /api/message/delete_snapshot_mobile_msg (12003)
    else Sync V2 (Trusted Device IK + Zstd Protobuf)
        PC->>Srv: WS cmd 592 WAKE_UP + cmd 590 SYNC_REQUEST (or HTTP 12888)
        Srv-->>PC: WS cmd 601 act_type="transfer_sync2" (sessionId, encMeta, msgUrl)
        PC->>PC: Decrypt metadata & chunks -> Zstd -> proto.Sync2.*
        PC->>Srv: WS cmd 591 ACK_DELETE_SYNC_SESSION
    end
```

---

## 2. Sync V1 Specification (`ZDB4.0` + `BinNet`) [O, V]

Implemented in `crates/alolite-core/src/protocol/sync/`.

### 2.1 Ephemeral RSA-2048 Key Exchange [O, V]

- Keypair: 2048-bit RSA (`e = 65537`), `public_key` exported as `SPKI` DER Base64 (`294` bytes -> `392` B64 chars). Key TTL: `cross_setting.timeoutKey * 3_600_000` ms.
- Decryption: `RSA_PKCS1_PADDING` over Base64 `encrypted_key`:
  - `format == 1` (`ZDB4.0`): decrypted bytes interpret as hex string; uppercased and truncated to first `32` ASCII bytes (`privateKey.toUpperCase()[0..32]`) as the AES-256 key.
  - `format == 0` (legacy `V0`): decrypted bytes decode as Base64 for legacy archive decryption.

### 2.2 Sync V1 HTTP & WS Control Contracts [O, V]

| `commandId` | Method & Path                                 | Domain             | Plaintext JSON `params`                                                                                  | Role                                                        |
| ----------: | :-------------------------------------------- | :----------------- | :------------------------------------------------------------------------------------------------------- | :---------------------------------------------------------- |
|     `12000` | `GET /api/message/pull_mobile_msg`            | `file`             | `{"pc_name", "public_key", "from_seq_id": u64, "is_retry": 0\|1, "min_seq_id": u64, "temp_key", "imei"}` | Request snapshot export (`from_seq_id = maxSeq + 1` or `0`) |
|     `12412` | `GET /api/message/get_crossdb`                | `file`             | `{"pc_name", "sync_session"}` (+ header `nretry`)                                                        | Poll cross-DB descriptor                                    |
|     `12700` | `GET /api/message/cancel_pull_mobile_msg`     | `file`             | `{"pc_name", "public_key", "imei"}`                                                                      | Cancel in-flight request                                    |
|     `12003` | `GET /api/message/delete_snapshot_mobile_msg` | `file`             | `{"public_key", "imei"}`                                                                                 | Clean up server snapshot after import                       |
|     `12096` | `GET /api/message/get_backupmsginfo`          | `file`             | _(common params + `nretry` header)_                                                                      | Query backup metadata                                       |
|     `12390` | `POST /api/znoise`                            | `zwid` / `profile` | `{"fids": i64[], "gids": i64[]}` _(max 10,000 combined)_                                                 | Map plain SQLite UIDs to session noised IDs                 |
|     `12111` | `GET /api/syncmsg/confirm`                    | `login`            | _(legacy registry entry; unused — `12003` cleans up)_                                                    | Legacy confirmation                                         |

- **WS `cmd 601` (`act_type = "syncmsgmb"`, `act = "syncmsg_info"`)**: Returns `{ uid, url, file_name, encrypted_key, checksum_code, from_seq_id, is_full_transfer, public_key, db_info }`, where `uid` (`rawUid`) identifies self `SenderId` inside `ChatContent`.
- **WS `cmd 601` (`act_type = "syncmsgmb"`, `act = "transfer_error"`) [O, 2026-11-26]**:
  - `error_code == -1` (`"Temp key is wrong!"`) occurs when sending a stale `temp_key` captured from a queued event for a different `imei`; clients must filter `transfer_after_login` strictly by `data.imei == session.imei`, and pass `temp_key: ""` to initiate manual sync prompting.
  - `error_code == 0` (`"Transfer message success"`) confirms completion after `syncmsg_info` and is not an error.

### 2.3 `ZDB4.0` Container Format [O, V]

1. Ciphertext downloaded from `trans-bin.zaloapp.com` is `16`-byte block aligned and split into **`65,536`-byte (64 KiB)** contiguous chunks.
2. Each chunk decrypts with `AES-256-CBC`, `IV = [0u8; 16]` reset per chunk (`NoPadding` across inner chunks, trailing PKCS#7 unpadding on final block).
3. Two container layouts observed:
   - **Layout A (Multi-DB TOC + XZ)**:
     - `P[0..7] == "ZDB4.0\0"`, `P[7..14]` metadata header, `P[14..18]` = `u32_be n_files`.
     - `n_files` big-endian TOC entries: `[name_len: u32_be][name: utf8 (<fid>.db or group_<gid>.db)][uncompressed_size: u32_be]` (sanitize filenames against path traversal).
     - Immediately followed by an XZ stream (`\xFD7zXZ\0 ... YZ`) sliced sequentially by `uncompressed_size` into SQLite 3 database files.
   - **Layout B (Direct Stream)**: `P[0..6] == "ZDB4.0"` followed directly by an LZMA/XZ stream containing a single SQLite file.

### 2.4 `ChatContent` Table & `MsgType` Mapping [O, V]

- Query: `SELECT SenderId, CliMsgId, GlbMsgId, MsgStatus, MsgType, TimeStamp, MsgContent, BinNet FROM ChatContent WHERE MsgStatus > 0 ORDER BY TimeStamp ASC`
- Excluded system `MsgType` IDs: `[20, 21, 25, 26, 29, 32, 34, 35, 45, 51, 52]`.
- Wire mapping: `0 -> "webchat"`, `2 -> "chat.doodle"`, `3|4|31 -> "chat.photo"`, `6 -> "chat.voice"`, `10 -> "chat.sticker"`, `12 -> "chat.recommended"`, `15 -> "chat.list.action"`, `18 -> "chat.location.new"`, `19 -> "chat.video.msg"`, `22 -> "share.file"`, `23 -> "chat.gif"`, `24 -> "chat.webcontent"`, `25 -> "chat.video.live.msg"`, `33 -> "chat.delete"`, `36 -> "chat.undo"`, `53 -> "chat.webcontent.v2"`.
- Outgoing check: `SenderId == 0`, `SenderId == syncmsg_info.uid`, or `/api/znoise(SenderId) == session.login.uin`.

### 2.5 `BinNet` Binary TLV Specification (`crates/alolite-core/src/protocol/sync/bin_net.rs`) [O, V]

Contiguous `[tag: u32][length: u32][value: u8 * length]` entries from offset `0` (little-endian default, auto-detected big-endian via tag-range scoring).

| Scope               | Tag (Hex)                | Field Name                                                      | Encoding / Semantics                                                          |
| :------------------ | :----------------------- | :-------------------------------------------------------------- | :---------------------------------------------------------------------------- |
| Top-level           | `0x05`                   | `property`                                                      | Nested TLV (`0x1E..0x22` formatting)                                          |
| Top-level           | `0x06`                   | `attachs[]`                                                     | Repeated nested TLV (`0x28..0x44` media/sticker/file/link)                    |
| Top-level           | `0x07`                   | `quote`                                                         | Nested TLV (`0x50..0x5A` reply metadata)                                      |
| Top-level           | `0x08`                   | `mentions[]`                                                    | Repeated nested TLV (`0x65..0x68` `@mention` spans)                           |
| Top-level           | `0x09` / `0x0A` / `0x0B` | `quoteStatus` / `dataSource` / `data`                           | `i32` / UTF-8 / UTF-8                                                         |
| `property` (`0x05`) | `0x1E..0x22`             | `size`, `subType`, `type`, `ext`, `color`                       | `int`, `int`, `int`, `string`, `int`                                          |
| `attachs` (`0x06`)  | `0x28..0x2C`             | `type`, `catId`, `id`, `extInfo`, `childNumber`                 | `string`, `int`, `int`, `string`, `int`                                       |
| `attachs` (`0x06`)  | `0x2D..0x31`             | `action`, `params`, `title`, `href`, `thumb`                    | `string` (`recommened.*`), JSON, strings/URLs (`.jxl` normalizable to `.jpg`) |
| `attachs` (`0x06`)  | `0x32..0x37`             | `description`, `size`, `ext`, `subType`, `color`, `property`    | `string`                                                                      |
| `attachs` (`0x06`)  | `0x40..0x44`             | `dataSource`, `data`, `remains`, `zinstantData`, `zinstantMsg`  | `string`                                                                      |
| `quote` (`0x07`)    | `0x50..0x55`             | `ownerId`, `cliMsgId`, `globalMsgId`, `cliMsgType`, `ts`, `ttl` | `i32`, `i64`, `i64`, `i32`, `i64`, `i64`                                      |
| `quote` (`0x07`)    | `0x56..0x58`, `0x5A`     | `msg`, `attach`, `quoteStatus`, `fromD`                         | UTF-8 strings                                                                 |
| `mentions` (`0x08`) | `0x65..0x68`             | `uid`, `pos`, `len`, `type`                                     | integers                                                                      |

---

## 3. Sync V2 & PC-to-Mobile Backup (`proto.Sync2.*`) [O]

- **WebSocket / HTTP Transport**: WS `592` (`REQUEST_MOBILE_WAKE_UP`), WS `590` (`SYNC_MESSAGE.REQUEST`, HTTP fallback `12888`), WS `601` push (`act_type = "transfer_sync2"`), WS `591` (`ACK_DELETE_SYNC_SESSION`).
- **Cryptographic Interface**: `zprotoSync2CreateMetadataCipher` / `DecryptMetadata` / `EncryptMessage` / `DecryptMessage` / `GetSessionId`, paired with Zstd framing.
- **PC-to-Mobile Backup**: WS `630..634` (`BACKUP_*`), HTTP `13538` (`/api/backuppc2mb/upload`), `15308` (`/api/transfer/delete`).

### Clean-Room `proto.Sync2.*` Schema (`proto3`)

```protobuf
syntax = "proto3";
package Sync2;

message MessageSyncChunk {
  int32              platform   = 1;
  repeated Partition partitions = 2;
}

message Partition {
  string           id       = 1;
  repeated Message messages = 2;
}

message Message {
  string   sender_id  = 1;
  uint64   client_id  = 2;
  int32    msg_status = 3;
  int32    msg_type   = 4;
  uint64   timestamp  = 5;
  string   global_id  = 6;
  string   content    = 7;
  MetaData meta       = 8;
}

message MetaData {
  repeated Attach  attachs   = 1;
  repeated Mention mentions  = 2;
  Reference        reference = 3;
  Quote            quote     = 4;
  Properties       property  = 5;
  int64            ttl       = 6;
}

message Attach {
  string type          = 1;
  string ext_info      = 2;
  string action        = 3;
  string params        = 4;
  string title         = 5;
  string href          = 6;
  string thumb         = 7;
  string description   = 8;
  int32  cat_id        = 9;
  string id            = 10;
  int32  child_number  = 11;
  int32  remains       = 12;
  bytes  zinstant_data = 13;
  string zinstant_msg  = 14;
}

message Mention {
  string uid  = 1;
  int32  pos  = 2;
  int32  len  = 3;
  int32  type = 4;
}

message Quote {
  string attach        = 1;
  string owner_id      = 2;
  uint64 ts            = 3;
  string from_d        = 4;
  uint64 cli_msg_id    = 5;
  string global_msg_id = 6;
  string msg           = 7;
  int32  cli_msg_type  = 8;
  int64  ttl           = 9;
  string partial_quote = 10;
}

message Properties {
  int32  size     = 1;
  int32  color    = 2;
  int32  type     = 3;
  int32  sub_type = 4;
  string ext      = 5;
}

message Reference {
  int32  type = 1;
  string data = 2;
}

message ConversationSyncChunk {
  int32                 platform      = 1;
  repeated Conversation conversations = 2;
}

message Conversation {
  string conv_id         = 1;
  int32  conv_type       = 2;
  bool   responded_by_me = 3;
  uint64 last_ts         = 4;
  string last_global_id  = 5;
  uint64 last_client_id  = 6;
}
```

---

## 4. Live Multi-Device Signal E2EE Protocol (`deviceId = 2`) [O]

### 4.1 Subdevice Model & Extensions

- Active fan-out targets: `[0 (MOBILE), 1 (WEB), 2 (PC)]` across recipient subdevices and sender's other companion devices.
- **Session Timestamp Guard (`sessionTs` / `messageTs`)**: Rejects stale PreKey session promotions under concurrent re-initialization.
- **Virtual Group Scopes**: `COMMON_INFO = "g1000"`, `COMMON_PAIRWISES_INFO = "g1001"`.

### 4.2 Wire Framing & Ordered `ciphers[]` Encryption Vector

Each element in `ciphers[]` encodes `Base64([type_u8] || MessageProtoBytes)`:

- `type_u8 = 0x03` (`PreKeySignalMessage`): `1: preKeyId`, `2: baseKey`, `3: identityKey`, `4: message (SignalMessage)`, `5: registrationId`, `6: signedPreKeyId`.
- `type_u8 = 0x01` (`SignalMessage`): `1: ratchetKey`, `2: counter`, `3: previousCounter`, `4: ciphertext` (+ 8-byte Signal MAC).
- Group `SenderKeyMessage`: `1: id`, `2: iteration`, `3: ciphertext` (after `SenderKeyDistributionMessage` `{ 1: id, 2: iteration, 3: chainKey, 4: signingKey }` via WS `cmd 561`).

Rather than encrypting an entire JSON message object once, each non-empty sensitive field is encrypted **in deterministic order**, advancing the ratchet once per element:

| Message Kind  | Ordered Elements in `ciphers[0..N]`                                                                                                |
| :------------ | :--------------------------------------------------------------------------------------------------------------------------------- |
| `MSG_TEXT`    | text/title, RTF `params`, `quote.{msg, fromD, gOwnerId, attach}`, `mentions[i].gUid`, `reference.data`                             |
| `MSG_PHOTO`   | embedded Base64 key (or `href`), `params`, thumb key/`thumb`, decoded `title`, `description`, `mentions[i].gUid`, `reference.data` |
| `MSG_FILE`    | embedded Base64 key, `params`, decoded `title`, embedded thumb key, `description`, `type`, `reference.data`                        |
| `MSG_CONTACT` | decoded `href`, `params`, `title`, thumb key/decoded `thumb`, `description`, `type`, `mentions[i].gUid`, `reference.data`          |

### 4.3 WebSocket `SignalCommands` (`514..582`, `subCmd: 0`) & HTTP (`16000..16204`)

- **WebSocket**: `514` (`RECEIVE_GROUP_OFFLINE`), `516`/`517` (`SESSION_OFFLINE`/`WEB`), `518`/`519` (`OFFLINE_ACK_*`), `535` (`PUSH_MISS`), `540` (`SUBMIT_BUNDLE`), `541` (`GET_BUNDLE` — error `-9` `errData` flags missing self subdevices `-9.1`/`-9.2`/`-9.3`), `542` (`SUBMIT_PREKEYS`), `543`/`544`/`545` (`INIT_SESSION`/`ACK`/`DONE`), `546` (`ACK_GROUP_SESSIONS_STALE`), `547`/`548` (`DELETE_KEY`/`NOTIFY`), `549` (`REQUEST_PREKEYS`), `550` (`SUBDEVICE_UNSUPPORT`), `551`/`552` (`RECEIVE_ONEONE`/`GROUP`), `553`/`554` (`DELIVER_SEEN_*`), `557`/`558` (`DELETE_QUEUE_ACK_*`), `559` (`ACK_PROCESS_INIT_GROUP_FAILED`), `560..562` (`CHECK_COMPATIBLE*`, `INIT_SESSION_GROUP`), `563` (`GET_LIST_USER_E2EE`), `564` (`GET_KEY_ID`), `580..582` (`DISABLE_E2EE`, `ENABLE_E2EE`, `DOWNGRADE_E2EE_GROUP`).
- **HTTP 1-1 (`CHAT_E2EE`)**: `{ listParams: JSON_stringified_array, destType: 3, threadId, clientId }` -> `16000..16012` (`/api/e2ee/pc/message/{sms,sticker,link,quote,photo,file,contact,undo,multi_undo,delete,deleteconver,gif,forward}`), `16200`/`16201` (`delivered`/`seen`).
- **HTTP Group (`CHAT_E2EE_GROUP`)**: `{ ...groupCipherItem, clientId }` -> `16100..16113` (`/api/e2ee/pc/group/{sms,sticker,link,quote,photo,file,contact,undoMsg,multiUndoMsg,deleteMsg,deleteConv,mention,forward,gif}`), `16203`/`16204` (`delivered`/`seen`).

---

## 5. Open Questions [U]

- Internal AEAD/KDF details inside `zprotoSync2CreateMetadataCipher` / `DecryptMessage` remain black-box and would require differential fuzzing to re-implement without WASM.
- Byte framing (IV/MAC offsets) of E2EE attachment blobs uploaded to CDN before passing their Base64 key in `ciphers[]` requires live E2EE media capture.
