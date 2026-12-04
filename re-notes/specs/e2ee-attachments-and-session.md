# E2EE Messaging, Key-Exchange Signals & `e2esession=` CDN Attachments

Domain: e2ee-attachments-session
Last verified: 2026-12-04
Status: Reference
Evidence tags: **[O]** Observed from Zalo PC `26.11.20` protocol handlers, **[V]** Cross-verified against `crates/alolite-core/src/protocol/registry/ws.rs`, **[I]** Inferred from surrounding wire structure.

> **Clean-Room Compliance Notice (`docs/standards/compliance-and-ip.md`):** This specification extends `sync-and-e2ee.md` with exact HTTP command IDs, WebSocket `cmd` numbers, and `e2esession=` cloud-attachment header contracts needed for `#148`, `#193`, `#194`, and `#195`. No proprietary binaries, verbatim source extracts, bundle hashes, or user PII are included.

## 1. WebSocket E2EE Key-Exchange & Push Command Registry (`#193`) **[O, V]**

Cross-verified with `crates/alolite-core/src/protocol/registry/ws.rs`:

| WS `cmd` | Constant Name                   | Direction / Semantics                                                   |
| :------- | :------------------------------ | :---------------------------------------------------------------------- |
| `514`    | `E2EE_RECEIVE_GROUP_OFFLINE`    | Server -> Client offline group E2EE message batch                       |
| `515`    | `E2EE_VERIFY_MSG_515`           | E2EE message/session verification signal                                |
| `516`    | `E2EE_SESSION_OFFLINE`          | Offline E2EE session establishment queue (desktop)                      |
| `517`    | `E2EE_SESSION_OFFLINE_WEB`      | Offline E2EE session establishment queue (web)                          |
| `518`    | `E2EE_OFFLINE_ACK_ONE_ONE`      | Client -> Server ACK for 1:1 offline E2EE batch                         |
| `519`    | `E2EE_OFFLINE_ACK_GROUP`        | Client -> Server ACK for group offline E2EE batch                       |
| `535`    | `E2EE_PUSH_MISS`                | Notification of missed E2EE push frame requiring resync                 |
| `540`    | `E2EE_SUBMIT_BUNDLE`            | Client -> Server publish identity key, signed prekey & one-time prekeys |
| `541`    | `E2EE_GET_BUNDLE`               | Fetch peer device prekey bundle for X3DH session init                   |
| `542`    | `E2EE_SUBMIT_PREKEYS`           | Replenish one-time prekey pool                                          |
| `543`    | `E2EE_INIT_SESSION`             | Deliver initial Signal PreKeyMessage / session setup                    |
| `544`    | `E2EE_ACK_INIT_SESSION`         | Acknowledge session establishment                                       |
| `545`    | `E2EE_DONE_PROCESS_SESSION`     | Signal completion of session processing                                 |
| `546`    | `E2EE_ACK_GROUP_SESSIONS_STALE` | Acknowledge stale SenderKey / group session reset                       |
| `547`    | `E2EE_DELETE_KEY`               | Request deletion of local/remote E2EE device key material               |
| `548`    | `E2EE_NOTIFY_DELETE_KEY`        | Server -> Client notification that a peer/device reset its E2EE key     |
| `549`    | `E2EE_REQUEST_PREKEYS`          | Server -> Client prompt to upload fresh one-time prekeys                |
| `550`    | `E2EE_SUBDEVICE_UNSUPPORT`      | Peer sub-device does not support E2EE                                   |
| `551`    | `E2EE_RECEIVE_ONEONE`           | Server -> Client live 1:1 E2EE message push                             |
| `552`    | `E2EE_RECEIVE_GROUP`            | Server -> Client live group E2EE message push                           |

---

## 2. E2EE HTTP Message & Receipt Endpoints (`#194`) **[O]**

All endpoints use `POST` with `params=<URL-encoded AES JSON>` on `CHAT_E2EE` (1:1) or `CHAT_E2EE_GROUP` (group) domains:

| Command ID | Scope   | Path                                     | Request `params` (AES-encrypted JSON)                                               |
| :--------- | :------ | :--------------------------------------- | :---------------------------------------------------------------------------------- |
| `16200`    | 1:1     | `/api/e2ee/pc/t/message/delivered`       | `{"msgInfos": "<JSON array string>"}` (retry: `2`)                                  |
| `16201`    | 1:1     | `/api/e2ee/pc/t/message/seen`            | `{"msgInfos": "<JSON array string>", "imei": "<imei>"}` (retry: `0`)                |
| `16203`    | Group   | `/api/e2ee/pc/t/group/delivered`         | `{"msgInfos": "<JSON array string>"}` (retry: `2`)                                  |
| `16204`    | Group   | `/api/e2ee/pc/t/group/seen`              | `{"msgInfos": "<JSON array string>", "imei": "<imei>"}` (retry: `0`)                |
| `16006`    | 1:1     | `/api/e2ee/pc/message/contact`           | Contact card E2EE envelope (`destParams`, `destType`, `threadId`, `clientId`)       |
| `16106`    | Group   | `/api/e2ee/pc/group/contact`             | Group contact card E2EE envelope (`destParams`, `destType`, `threadId`, `clientId`) |
| `16007`    | 1:1     | `/api/e2ee/pc/message/undo`              | `{"msgId", "toid", "clientId", "cliMsgIdUndo", "destType"}`                         |
| `16107`    | Group   | `/api/e2ee/pc/group/undoMsg`             | `{"msgId", "grid", "clientId", "visibility", "cliMsgIdUndo", "imei"}`               |
| `16008`    | 1:1     | `/api/e2ee/pc/message/multi_undo`        | `{"toid", "msgs", "destType": 3}`                                                   |
| `16108`    | Group   | `/api/e2ee/pc/group/multiUndoMsg`        | `{"grid", "msgs"}`                                                                  |
| `16009`    | 1:1     | `/api/e2ee/pc/message/delete`            | `{"toid", "cliMsgId", "msgs", "onlyMe", "imei", "destType": 3}`                     |
| `16109`    | Group   | `/api/e2ee/pc/group/deleteMsg`           | `{"grid", "cliMsgId", "msgs", "onlyMe"}`                                            |
| `16010`    | 1:1     | `/api/e2ee/pc/message/deleteconver`      | `{"toid", "cliMsgId", "conver", "onlyMe": 1, "imei", "destType": 3}`                |
| `16110`    | Group   | `/api/e2ee/pc/group/deleteConv`          | `{"grid", "cliMsgId", "conver", "onlyMe": 1, "imei"}`                               |
| _(send)_   | 1:1/Grp | `/api/e2ee/pc/{message\|group}/<action>` | `{"destParams": "<JSON>", "destType", "threadId", "clientId", "msgType"?}`          |

- **`destType`**: Defaults to `3` for 1:1 PC E2EE requests (`message/delete`, `message/deleteconver`, `message/multi_undo`).
- **Photo-by-URL inner payload**: `{ hd, width, height, contentId?, thumb_width?, thumb_height?, webp? }`.

---

## 3. Encrypted Cloud Attachments & `e2esession=` Metadata (`#194`, `#195`) **[O, I]**

- **Per-message E2EE session binding**: Encrypted media messages embed an `e2esession` descriptor inside the decrypted message payload (`getE2eeInfoFromMsg(msg).e2esession`), paired with cloud item metadata carrying `isE2EE = 1`.
- **Cloud download / viewer secure headers**:
  - `x-zl-ex-inf`: AES-encrypted JSON descriptor (`zpw_enk`) containing `{ msgType, srcId, destId, destType, ts, isE2EE: 0|1, isThumb: 0|1 }`.
  - `x-zl-ex-eci` / `x-zl-eci`: Encrypted client/content integrity token.
  - `x-zl-mdck`: Upload integrity checksum header (`getCloudUploadSecureHeader`).
  - `cloud-viewer-key`: Session `cloudViewerKey` obtained from `/api/getCloudViewerKey`.
- **Session mismatch / key verification invariants (`#195`)**:
  - When syncing cloud media items where `isE2EE === 1`, the client compares the cloud item's raw `e2esession` against the message's decrypted `e2esession` and logs/reconciles mismatches rather than silently overwriting verified key material.
  - Receiving `ws::E2EE_NOTIFY_DELETE_KEY` (`548`) invalidates the cached peer session and marks the thread's verification state as changed until a fresh X3DH bundle (`541` -> `543`) is established.
