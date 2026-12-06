# Multi-Device Call Sync, Screen-Share Signaling & Rich Card Wire Schemas

Domain: `call-sync-sharescreen-cards`
Last verified: 2026-12-04
Status: Reference
Evidence tags: **[O]** Observed directly in static artifact inspection (Zalo PC `26.11.20` renderer bundle and Windows/macOS `ZaloCall` binaries), **[V]** Cross-verified against clean-room tests in `crates/alolite-core/src/protocol/call/session.rs`, **[I]** Inferred from surrounding signaling/UI structure, **[U]** Unverified at runtime.

> **Clean-Room Compliance Notice (`docs/standards/compliance-and-ip.md`):** This document records only behavioral contracts, wire command IDs, JSON payload schemas, and state-machine invariants. No decompiled source code, verbatim extracted JavaScript, disassembly dumps, memory addresses, or binary hashes are included.

---

## 1. Multi-Device Call Sync (Answered-Elsewhere Teardown) [O, V]

When an account is logged in on multiple devices simultaneously, incoming call invites (`401`) ring all eligible devices. Accepting or declining on one device must tear down ringing on sibling devices without terminating the active call on the winning device.

### 1.1 State Transition Contract

```text
IncomingRinging (Device B, local)
  |--[User clicks Accept]--> Connecting -> Active (Device B sends 402 answer)
  |--[User clicks Decline]--> Ending -> Idle (Device B sends 402 reject / 409 endcall)
  \--[Server broadcasts 402 PeerAnswered for same call_id while still IncomingRinging]
       --> Ending (CallEndReason::HandledElsewhere, emit_signals = false) --> Idle
```

### 1.2 Mandatory Invariants [V]

- **Silent Sibling Teardown (`HandledElsewhere`)**: When a device in `IncomingRinging` receives a `402` (`answer`) signal for its active `call_id`, it must stop local ringtone, dismiss the incoming-call notification, and transition to `Idle` **without** sending `Cancel` (`405`), `Reject` (`402` negative), `EndCall` (`409`), or `LogEndCall` (`406`). Emitting teardown signals from a losing sibling would abort the live call on the device that answered.
- **Strict `call_id` Correlation**: Incoming `402` / `405` / `409` events whose `call_id` does not match the active local session are ignored so stale or concurrent call signals cannot disrupt an active call.
- **Late `401` Replay Suppression**: Once a `call_id` has transitioned through `HandledElsewhere` (or any terminal state), duplicate/replayed `401` invites for the same `call_id` must be suppressed rather than re-triggering ringing.
- **Group Call Parity [I]**: Group call signaling exposes parallel lifecycle endpoints (`12436` `/api/voicecall/group/answer`, `12437` `/api/voicecall/group/cancel`, `12438` `/api/voicecall/group/endcall`); sibling devices follow the same silent-dismissal rule when another device joins or declines a group ring.

---

## 2. Screen-Share Signaling & Group SFU Rules [O, I]

### 2.1 VoiceCall & GroupCall HTTP Signaling Endpoints [O]

All requests are AES-encrypted JSON `params` query parameters sent to the resolved `voicecall` domain (`zpw_service_map_v3`).

| `commandId` | Path                                | Payload Fields                                                                    | Purpose                                    |
| ----------: | :---------------------------------- | :-------------------------------------------------------------------------------- | :----------------------------------------- |
|     `12006` | `/api/voicecall/conf`               | `{ calleeId, callId, isOnCam, isOnMic, data }`                                    | 1-1 camera/microphone state toggle         |
|     `12056` | `/api/voicecall/requestaudio2video` | Audio-to-video upgrade request                                                    | Registered 1-1 video upgrade command       |
|     `12064` | `/api/voicecall/requestsharescreen` | `{ uidTo, callId, status }`                                                       | 1-1 screen-share start/stop toggle         |
|     `12433` | `/api/voicecall/group/requestcall`  | Group call allocation                                                             | Creates group call room                    |
|     `12434` | `/api/voicecall/group/request`      | Group invite dispatch                                                             | Rings invited group members                |
|     `12435` | `/api/voicecall/group/adduser`      | Member UID list                                                                   | Adds participants to an active group call  |
|     `12436` | `/api/voicecall/group/answer`       | Answer payload                                                                    | Accepts/declines group call invite         |
|     `12437` | `/api/voicecall/group/cancel`       | Cancel payload                                                                    | Cancels pending group invite               |
|     `12438` | `/api/voicecall/group/endcall`      | End payload                                                                       | Leaves or terminates group call            |
|     `12439` | `/api/voicecall/group/ringring`     | Ring ack                                                                          | Group call ringing acknowledgement         |
|     `12445` | `/api/voicecall/group/state`        | State update                                                                      | Queries/updates group room state           |
|     `12446` | `/api/voicecall/group/finish`       | Finish payload                                                                    | Finalizes group call teardown              |
|     `12447` | `/api/voicecall/group/notify`       | Notification payload                                                              | Group call control notifications           |
|     `12097` | `/api/voicecall/group/ping`         | Keepalive payload                                                                 | Group SFU room keepalive ping              |
|     `12098` | `/api/voicecall/group/broadcast`    | Broadcast payload                                                                 | Broadcasts room-wide media/control state   |
|     `12043` | `/api/voicecall/group/join`         | `{ userId, callId, hostCall, status, srcJoinCall, audioState, videoState, data }` | Joins an existing group call session       |
|     `12044` | `/api/voicecall/group/sharescreen`  | `{ userId, callId, hostCall, status, audiostate, videostate, data }`              | Requests or stops group SFU screen sharing |

> **Field Casing Note [O]:** `12043` (`group/join`) uses camelCase `audioState`/`videoState` at the IPC boundary, while `12044` (`group/sharescreen`) serializes lowercase `audiostate`/`videostate` in the outgoing HTTP `params` JSON.

### 2.2 Group SFU Screen-Share Architecture & Single-Sharer Invariants [O, I]

Observed in `ZaloCall` (`ShareScreenPeer`, `RequestSharescreenPeer`, `BroadcastSharescreenPeer`, `OnoffSharescreenInfo`, `ZGroupResponseShareScreen`):

- **SFU Simulcast Requirement**: Group screen sharing runs as a dedicated media peer (`zrtc::groupcall::ShareScreenPeer` / `ZaviShareScreenPeer`) and enforces `webrtc::CallType::SFU_SIMULCAST` (explicitly rejecting `ONE_VS_ONE` and `MCU` call types during packet insertion).
- **SFU RTP Header Extensions**: Group SFU streams carry `kRtpExtensionSFU` / `kRtpExtensionSFUShort` header extensions; malformed extension lengths are dropped.
- **Single-Sharer Rule**: At most one active `shareScreenId` is permitted per group room at a time. Conflicting requests surface `PopupShareScreenError`; out-of-order or missing partner signals are flagged (`Invalid partner sharescreen event`, `partner sharescreen appear without signal`).
- **Role Split**: `RequestSharescreenPeer` manages the local presenter's start/stop signaling (`12044`), while `BroadcastSharescreenPeer` and `OnoffSharescreenInfo` propagate remote sharer state transitions to subscribers.

---

### 2.4 Full Group VoiceCall HTTP Signaling Parameter Table **[O]**

All endpoints target `voicecall` domain via `GET` with standard common query params plus `&params=<URL-encoded AES JSON>`:

| Command ID | Path                               | Request `params` (AES-encrypted JSON)                                                      |
| :--------- | :--------------------------------- | :----------------------------------------------------------------------------------------- |
| `12433`    | `/api/voicecall/group/requestcall` | `{"groupId", "callId", "typeRequest", "data", "partners"}`                                 |
| `12434`    | `/api/voicecall/group/request`     | `{"calleeId", "callId", "callType", "data", "session", "partners", "groupId"}`             |
| `12435`    | `/api/voicecall/group/adduser`     | `{"calleeId", "callId", "callType", "hostCall", "data", "session", "partners"}`            |
| `12436`    | `/api/voicecall/group/answer`      | `{"calleeId", "callId", "callType", "hostCall", "data", "partners"}`                       |
| `12437`    | `/api/voicecall/group/cancel`      | `{"calleeId", "callId", "callType", "hostCall", "data", "partners"}`                       |
| `12438`    | `/api/voicecall/group/endcall`     | `{"calleeId", "callId", "callType", "hostCall", "data", "partners"}`                       |
| `12439`    | `/api/voicecall/group/ringring`    | `{"calleeId", "callId", "callType", "hostCall", "data", "partners"}`                       |
| `12445`    | `/api/voicecall/group/state`       | `{"callId", "hostCall", "callType"}`                                                       |
| `12446`    | `/api/voicecall/group/finish`      | `{"callId", "callType", "data", "duration", "hostCall", "partners", "status", "joinTime"}` |
| `12447`    | `/api/voicecall/group/notify`      | `{"callId", "hostCall", "callType", "status", "data"}`                                     |
| `12097`    | `/api/voicecall/group/ping`        | `{"callId", "hostCall", "userId", "callstate", "audiostate", "videostate", "params"}`      |
| `12098`    | `/api/voicecall/group/broadcast`   | `{"callId", "hostCall", "userId", "callstate", "audiostate", "videostate", "params"}`      |

## 3. Rich Card Wire Schemas [O, I]

### 3.1 Wire `msgType` Normalization Table [O]

| Wire `msgType`                           | Additional Discriminator                                                                          | Internal Type                      | Category                          |
| :--------------------------------------- | :------------------------------------------------------------------------------------------------ | :--------------------------------- | :-------------------------------- |
| `webchat`                                | `content` is object with `content.action === "msginfo.actionlist"`                                | `MSG_INFO_CHAT`                    | Notice / Action-List Card         |
| `chat.location.new`                      | —                                                                                                 | `MSG_LOCATION`                     | Location Preview Card             |
| `chat.ecard`                             | —                                                                                                 | `MSG_ECARD`                        | E-Card / Rich Notice Card         |
| `chat.list.action`                       | —                                                                                                 | `MSG_OA`                           | Official Account (OA) Card        |
| `chat.recommended`                       | `content.action` in `recommened.{link,user,stickerset,vip,misscall,calling,receivecall,calltime}` | `MSG_CONTACT`                      | Recommended / Contact / Call Card |
| `chat.webcontent` / `chat.webcontent.v2` | —                                                                                                 | `MSG_ZINSTANT` / `MSG_ZINSTANT_V2` | Instant Web Content Card          |
| `chat.doodle`                            | —                                                                                                 | `MSG_DOODLE`                       | Doodle Image                      |
| `group.poll` / `chat.todo`               | —                                                                                                 | `MSG_POLL` / `MSG_TODO`            | Group Poll / Task Card            |

### 3.2 Bank Card Schema [O, I]

Bank account cards are managed in the user's saved bank list and dispatched via `/api/transfer/card` (`15220`):

- **HTTP Wire Payload (`15220` `/api/transfer/card`)**:
  - `binBank`: NAPAS bank BIN string.
  - `numAccBank`: bank account number string.
  - `nameAccBank`: account holder name string.
  - `cliMsgId`: client message timestamp/ID (`u64` epoch ms).
  - `tsMsg`: client timestamp (`u64` epoch ms).
  - `destUid`: target user ID or group ID (leading group prefix stripped).
  - `destType`: `0` (1-1 direct conversation) or `1` (group conversation).
- **Local / UI Card Record (`bankCardInfo`)**: `{ accountId, id, bankLogo, bankName, bankNumber, bin, holderName, createdAt, updatedAt, default, isDefault, isPublic, public }`.
- **User Contact Card Dispatch (`11199` `/api/message/forward` & `11818` `/api/group/forward`)**: Uses `msgType: 6` (`MSGTYPE_FORWARD_CONTACT`) with `msgInfo: JSON.stringify({ contactUid, qrCodeUrl, phone? })` (omitting `phone` when the user disables sharing phone number; `11774`/`11827` do not carry `phone`).
- **Client-Side Detection (`bank-parser`)**: Parses incoming/outgoing text for `accountNumberEntity` and `bankNameEntities` with per-entity confidence `probability` to surface quick-send bank card prompts.
- **Exact Server Wire `msgType` for Delivered Bank Cards**: Unverified at runtime [U] (likely carried via `chat.ecard` or `chat.recommended` envelope).

### 3.3 Location Preview Card (`chat.location.new` -> `MSG_LOCATION`) [O]

- **Wire Content Envelope**:
  ```json
  {
    "title": "<place name>",
    "description": "<address or subtitle>",
    "href": "<map deep link>",
    "thumb": "<static map thumbnail URL>",
    "childnumber": 0,
    "type": "<location type>",
    "params": "{\"latitude\":10.7769,\"longitude\":106.7009,\"placeId\":\"...\",\"isUserLocation\":0,\"srcId\":0}"
  }
  ```
- **Normalized Client Fields**: `lat` (`params.latitude`), `lo` (`params.longitude`), `placeId`, `title`, `desc` (`description`), `thumb`, `href`, `isUserLocation`, `sourceID` (`params.srcId`).
- **Forwarding (`MSGTYPE_FORWARD_LOCATION`)**: Re-serializes `{ latitude, longitude, placeId, isUserLocation: 0, srcId: 0 }` alongside `desc`, `title`, `thumb`, and `href`.

### 3.4 Notice & E-Card Schemas (`chat.ecard` & `msginfo.actionlist`) [O]

- **`chat.ecard` (`MSG_ECARD`)**:
  - Top-level fields: `{ action, title, description, thumb, href, childnumber, type, version, params }`.
  - `params` (JSON string, parsed to object):
    - `previewTxt`: optional chat-list snippet override (falls back to localized `[Thiệp]` if absent).
    - `layoutType`: numeric card layout selector (e.g., `2` for onboarding cards with `type: "client.onboarding"`).
    - `actions`: array of interactive button descriptors (`{ actionId, ... }`, e.g., `"action.open.reminder"`).
    - `descInfo`: array of structured entity references (`[{ uid, ... }]`) for avatar/mention hydration.
- **`msginfo.actionlist` (`MSG_INFO_CHAT`)**:
  - Delivered with `msgType: "webchat"` where `content` is a JSON object (not a plain string) containing `action: "msginfo.actionlist"`.
  - Drives interactive system/group notice cards with whitelisted action handlers including `"action.open.grouptopic.detail"` and `"action.open.calendar.event"`.
  - Excluded from normal message unread/reply/pin/last-message heuristics alongside `MSG_GROUP_NOTI`, `MSG_ECARD`, `MSG_POLL`, and `MSG_TODO`.

### 3.5 Official Account (OA) Card (`chat.list.action` -> `MSG_OA`) [O]

- **Wire Structure**: `content` is an ordered array of OA card items (indexed by `indexOAChild`, default `0`) representing a multi-item OA broadcast/list message.
- **Observed Item Fields**: Each item carries at minimum `title` and `href` (plus media/action fields rendered by the OA card view); copy actions extract `item.href` (Copy Link) or `item.title || item.href` (Copy Text).
- **Behavioral Rules**: `MSG_OA` messages are excluded from standard multi-select forwarding and local search indexing paths reserved for user-authored chat messages.

---

## 4. Open Questions [U]

- Exact server-side HTTP/WS error codes returned by `12044` (`/api/voicecall/group/sharescreen`) when a second participant attempts to steal an active `shareScreenId`.
- Exact wire `msgType` and `params` JSON envelope of a received bank card message as persisted in server history.
- Complete per-item field list (e.g., `subtitle`, `thumb`, `buttons`, `action`) inside `chat.list.action` (`MSG_OA`) and `msginfo.actionlist` (`MSG_INFO_CHAT`) payloads from live OA/group traffic.
