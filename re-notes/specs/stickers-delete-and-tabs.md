# Animated Sticker Sprites, Deletion Anchors, and Conversation Tabs

Domain: stickers-delete-tabs
Last verified: 2026-12-04
Status: Reference
Evidence tags: **[O]** Observed from Zalo PC `26.11.20` client protocol contracts, **[V]** Cross-verified against `crates/alolite-core`, **[I]** Inferred from surrounding wire structure.

> **Clean-Room Compliance Notice (`docs/standards/compliance-and-ip.md`):** This specification documents wire schemas, command IDs, payload field contracts, and state transitions for interoperability (`#254`, `#255`, `#256`). No proprietary binaries, verbatim source extracts, bundle hashes, or user PII are included.

## 1. Animated Sticker Sprite Sheets (`#254`)

### 1.1 Sticker Retrieval, Search & Suggestion Endpoints **[O]**

All endpoints target the `sticker` domain with common query params plus AES-encrypted JSON `params`:

| Command ID | Method | Path                                           | Request `params` (AES-encrypted JSON)                                     |
| :--------- | :----- | :--------------------------------------------- | :------------------------------------------------------------------------ |
| `11155`    | `GET`  | `/api/message/sticker/category/list`           | `""` (empty encrypted string; list sticker categories v1)                 |
| `12020`    | `GET`  | `/api/message/sticker/category/list/v2`        | `""` (empty encrypted string; list sticker categories v2)                 |
| `11156`    | `GET`  | `/api/message/sticker/category/detail`         | `{"cid": <cateId>}` (category metadata)                                   |
| `11279`    | `GET`  | `/api/message/sticker/sticker_detail`          | `{"sid": <stickerId>}` (single sticker descriptor)                        |
| `11284`    | `GET`  | `/api/message/sticker/category/sticker_detail` | `{"cid": "<cateId>"}` (`cid` string; all sticker descriptors in pack)     |
| `11740`    | `GET`  | `/api/message/sticker/suggest/keywords`        | `{"imei": "<imei>"}`                                                      |
| `11741`    | `GET`  | `/api/message/sticker/suggest/stickers`        | `{"keyword", "gif": 1, "guggy": 0\|1, "imei", "zmd_type"?, "zmd_class"?}` |
| `12015`    | `GET`  | `/api/message/sticker/tenor/mapping`           | `{"imei": "<imei>"}` (Tenor-to-sticker mapping table)                     |
| `11747`    | `GET`  | `/api/message/sticker/search`                  | `{"keyword", "limit": 10, "srcType": 0, "imei"}`                          |
| `11748`    | `GET`  | `/api/message/sticker/recommended`             | _(common params only)_                                                    |
| `11745`    | `GET`  | `/api/message/sticker/personalized/list`       | `{"imei": "<imei>"}`                                                      |

### 1.2 Sticker Descriptor Schema **[O]**

| Field              | Type            | Required | Semantics                                                                                                        |
| :----------------- | :-------------- | :------- | :--------------------------------------------------------------------------------------------------------------- |
| `id`               | integer         | Yes      | Unique sticker identifier.                                                                                       |
| `cateId`           | integer         | Yes      | Parent sticker pack/category identifier.                                                                         |
| `type`             | integer         | Yes      | Sticker asset type code.                                                                                         |
| `fkey`             | integer         | Yes      | Resting / key-frame index; clamp to `[0, max(0, totalFrames - 1)]`.                                              |
| `status`           | integer         | Yes      | Availability status flag.                                                                                        |
| `stickerUrl`       | string          | Yes      | Static fallback thumbnail image URL.                                                                             |
| `stickerSpriteUrl` | string          | Yes      | Horizontal sprite-sheet strip URL (or animated WebP URL when `ext == 2`).                                        |
| `stickerWebpUrl`   | string \| null  | No       | Preferred static thumbnail URL in WebP format; falls back to `stickerUrl`.                                       |
| `totalFrames`      | integer         | Yes      | Number of equal-width square frames in the horizontal sprite strip.                                              |
| `duration`         | integer         | Yes      | **Per-frame interval in milliseconds** (`FPS = 1000 / duration`); default `250` ms (`4 FPS`) when `0` or absent. |
| `effectId`         | integer         | No       | Optional full-screen/chat effect identifier.                                                                     |
| `checksum`         | string \| null  | No       | Asset integrity / cache-busting checksum (`?checksum=<val>` on web clients).                                     |
| `ext`              | integer \| null | No       | File format enum (`0 = PNG`, `1 = JPG`, `2 = WEBP`).                                                             |
| `source`           | integer \| null | No       | Provider source enum (`0 = ZALO`, `1 = TENOR`).                                                                  |
| `version`          | integer \| null | No       | Asset revision integer (`?version=<val>` cache-busting query param).                                             |
| `fss`, `fssInfo`   | string \| null  | No       | Optional full-screen sticker metadata strings.                                                                   |
| `extInfo`          | JSON \| null    | No       | Optional extended sticker metadata object.                                                                       |

### 1.3 Sprite-Sheet Geometry & Playback State Machine **[O]**

1. **Animation eligibility**: A sticker is animated when `stickerSpriteUrl` is non-empty AND (`totalFrames >= 2` OR `ext == 2 (WEBP)`). Otherwise render the static thumbnail (`stickerWebpUrl ?? stickerUrl`).
2. **Horizontal strip layout (`source != 1 (TENOR)` and `ext != 2 (WEBP)`)**:
   - Each frame is rendered into a square viewport of `N × N` logical pixels (`N = thumbSize`).
   - Full sprite-sheet scaling: `width = N * totalFrames`, `height = N`, horizontal repeat (`repeat-x`).
   - Active frame `f` (`0 <= f < totalFrames`) translates horizontally by `offsetX = -(f * N) px`, `offsetY = 0 px`.
3. **WebP & Tenor overrides**:
   - When `ext == 2 (WEBP)`: render centered (`background-position: center`) and let the decoder play native animated WebP frames rather than stepping `frame = (frame + 1) % totalFrames`.
   - When `source == 1 (TENOR)`: fit with `contain` scaling instead of `N * totalFrames`.
4. **Frame stepping & multi-instance sync**:
   - Timer ticks every `intervalMs = duration > 0 ? duration : 250`.
   - Instances sharing `(id, cateId)` synchronize their active frame index through a shared frame clock so duplicate stickers in the same chat animate in lockstep.
   - When `autoStop` is enabled, wrapping to `frame == 0` increments the loop counter and stops at the configured iteration cap, resetting to resting frame `fkey`.

---

## 2. Message Deletion & `DeleteConversationAnchor` (`#255`)

### 2.1 Message Deletion Endpoints ("Delete for Me" & Admin Delete) **[O, V]**

| Command ID | Method | Scope           | Path                           | Wire `params` (AES-encrypted JSON)                              |
| :--------- | :----- | :-------------- | :----------------------------- | :-------------------------------------------------------------- |
| `11779`    | `POST` | 1:1 plaintext   | `/api/message/delete`          | `{"toid", "cliMsgId", "msgs", "onlyMe", "imei"}`                |
| `16009`    | `POST` | 1:1 E2EE v2     | `/api/e2ee/pc/message/delete`  | `{"toid", "cliMsgId", "msgs", "onlyMe", "imei", "destType": 3}` |
| `11834`    | `POST` | Group plaintext | `/api/group/deletemsg`         | `{"grid", "cliMsgId", "msgs", "onlyMe"}`                        |
| `16109`    | `POST` | Group E2EE v2   | `/api/e2ee/pc/group/deleteMsg` | `{"grid", "cliMsgId", "msgs", "onlyMe"}`                        |

- **Envelope fields**:
  - `toid` / `grid`: target peer user ID or bare numeric group ID (strip any local `g` prefix).
  - `cliMsgId`: fresh monotonic client request identifier (`next_client_message_id()`).
  - `onlyMe`: integer `1` for **"Delete for me"** (self-only multi-device sync, gated by `enable_sync_del_msg` and persisted to a local retry queue on failure) or `0` for **"Delete for everyone" / Group admin delete** (gated by `enable_DFE`, `enable_DFE_admin`, `enable_DFE_sender`).
  - `msgs`: non-empty array of message target descriptors:
    ```json
    {
      "cliMsgId": "<target_client_msg_id>",
      "globalMsgId": "<target_server_msg_id>",
      "ownerId": "<sender_numeric_uid>",
      "destId": "<peer_or_bare_group_id>"
    }
    ```
- **Group admin delete authorization & expiry rules (`onlyMe = 0`) [O]**:
  - Allowed when the acting user is the group `creatorId` (may delete any member's message), or is a group admin (`topMember[].isAdmin`) deleting a non-admin, non-creator member's message.
  - Disallowed on already-recalled (`MSG_UNDO`), already-deleted-for-everyone (`MSG_DEL_EVERYONE`), or composite grouped media container messages.
  - Subject to feature-configured expiry windows: `expire_time_DFE_admin` for group admins and `expire_time_DFE_sender` for senders.
  - Mixed plaintext + E2EE selections are partitioned into separate `syncDeleteMessage` calls (`11834`/`11779` vs `16109`/`16009`).
- **Inbound realtime delete-for-everyone payload [O]**:
  - Carries `{ globalDelMsgId, clientDelMsgId, conversationId, uidFrom, uidSenderDel, destId, isGroup }`.
  - When `destId` is present and `!= -1`, the canonical thread ID resolves to `g<destId>` (group) or `destId == 0 ? uidFrom : destId` (1:1).
- **Local-only guard [V]**: Messages with unsent/synthetic IDs (empty, `out_*`, or `local_*`) bypass server dispatch and delete locally immediately (`crates/alolite-core/src/core/engine/messaging.rs`).

### 2.2 Conversation Deletion & `DeleteConversationAnchor` **[O, V]**

| Command ID | Method | Scope           | Path                                | Wire `params` (AES-encrypted JSON)                                   |
| :--------- | :----- | :-------------- | :---------------------------------- | :------------------------------------------------------------------- |
| `11778`    | `POST` | 1:1 plaintext   | `/api/message/deleteconver`         | `{"toid", "cliMsgId", "conver", "onlyMe": 1, "imei"}`                |
| `16010`    | `POST` | 1:1 E2EE v2     | `/api/e2ee/pc/message/deleteconver` | `{"toid", "cliMsgId", "conver", "onlyMe": 1, "imei", "destType": 3}` |
| `11835`    | `POST` | Group plaintext | `/api/group/deleteconver`           | `{"grid", "cliMsgId", "conver", "onlyMe": 1, "imei"}`                |
| `16110`    | `POST` | Group E2EE v2   | `/api/e2ee/pc/group/deleteConv`     | `{"grid", "cliMsgId", "conver", "onlyMe": 1, "imei"}`                |

- **`conver` (`DeleteConversationAnchor`) schema [O, V]**:
  ```json
  {
    "ownerId": "<author_numeric_uid>",
    "cliMsgId": "<anchor_client_msg_id>",
    "globalMsgId": "<anchor_server_msg_id>"
  }
  ```
- **Anchor resolution & validation invariants [O, V]**:
  1. All three fields (`ownerId`, `cliMsgId`, `globalMsgId`) must be non-empty strings (`DeleteConversationAnchor::is_valid()` in `crates/alolite-core/src/protocol/messaging/threads/mutations/mod.rs`).
  2. If the thread preview's `fromUid` is `"0"` (self-sent shorthand), substitute the authenticated user's numeric `uidMe` for `ownerId`.
  3. If the thread preview lacks valid IDs, fall back to querying the latest persisted message in the conversation with non-empty `fromUid`, `cliMsgId`, and `msgId` (`getInfoLastMessageValid`).
  4. Local conversation deletion runs immediately; server sync is only emitted when a valid anchor was resolved (otherwise logged and skipped rather than sending an invalid empty anchor).

---

## 3. Priority / Other / Archived Tabs & Unread-Reaction Jump (`#256`)

### 3.1 Conversation Tab Classification Model **[O]**

In Zalo PC `26.11.20`, the conversation sidebar separates **Priority** (`FOCUSED`) from **Other / Archived** (`ARCHIVED`) using the `archivedchat` classification store:

- **Sub-chat tab enum**: `NONE = -999`, `FOCUSED = -1` (Priority), `ARCHIVED = 0` (Other / Archived).
- **Sidebar filter modes**: `ALL = "all"`, `MEDIA = "media_box"`, `STRANGER = "stranger_box"`, `UNREAD = "unread"`, `ARCHIVED = "archived_chat"`.
- **Feature & setting gate**: Enabled when both server feature flag `enable_archived_chat` and user privacy setting `archived_chat_status` (`0` or `1`, updated via `updateSettings({ archivedChatStatus })`) are truthy.
- **Hidden & pinned interaction invariants**:
  - Hidden conversations (`isThreadHidden(convId)`) are never classified as archived (`isArchivedChat` returns `false`), and unhiding an archived thread restores it to the Archived/Other tab.
  - Pinned conversation quotas are tracked independently per tab (`tab = 0` for Priority/Focused, `tab = 1` for Archived/Other).
  - Leaving a group removes it from the archived list if present.

### 3.2 Archived / Other List Wire Endpoints & Realtime Sync **[O]**

| Command ID | Method | Domain  | Path                       | Request `params` (AES-encrypted JSON)                                               | Response `data`                                 |
| :--------- | :----- | :------ | :------------------------- | :---------------------------------------------------------------------------------- | :---------------------------------------------- |
| `12076`    | `GET`  | `label` | `/api/archivedchat/list`   | `{"version": <int>, "imei": "<imei>"}`                                              | `{"version": <int>, "items": [{"id", "type"}]}` |
| `12077`    | `POST` | `label` | `/api/archivedchat/update` | `{"ids": [{"id", "type"}], "version": <int>, "actionType": 0\|1, "imei": "<imei>"}` | `{"version": <int>, "needSync"?: <bool>}`       |

- **Item descriptor**: `id` is a peer UID or bare group ID (no `g` prefix); `type` is `0` (1:1 conversation) or `1` (group conversation).
- **`actionType` enum**: `0` = move into Archived/Other (`moveToArchivedChat`); `1` = remove from Archived/Other back to Priority/Focused (`removeFromArchivedChat`).
- **Version conflict reconciliation**: If `12077` returns `needSync: true`, immediately issue a full `12076` list fetch; otherwise advance local `version` to `response.version`.
- **Realtime control push**: Dispatched under control key `"archived_chat"` with `act: "update"` and `data: { version, items: [{ id, type }] }`. When `data.version > localVersion`, force-refresh `12076` and emit tab/unread state updates for each affected conversation.

### 3.3 Unread-Reaction Jump Metadata & Seen Sync **[O]**

- **Unread-reaction candidate record**:
  | Field            | Type   | Semantics                                                               |
  | :--------------- | :----- | :---------------------------------------------------------------------- |
  | `conversationId` | string | Target thread ID (`uid` or `g<groupId>`).                               |
  | `msgId`          | string | Target message `globalMsgId` (resolved via `rClientMsgId -> rMsgId`).   |
  | `reactionId`     | string | Monotonic reaction event ID compared against thread `lastSeenReactId`.  |
  | `reactIcon`      | string | Reaction token/glyph rendered inside the floating jump button.          |
  | `senderName`     | string | Optional reactor display name used in conversation list preview badges. |
- **Eligibility & visibility state transitions**:
  1. **Ingestion**: Only non-self reactions (`uidFrom != "0"`) are eligible. A candidate is unread iff `isBiggerReactionId(candidate.reactionId, threadUnread.lastSeenReactId)`.
  2. **Viewport suppression**: Do not show the jump button if the unread-message jump button is already visible, or if the target message is already at/below the top visible message (`firstVisible.msgId <= candidate.msgId` or `firstVisible.sendDttm <= target.sendDttm`).
  3. **Dismissal**: Clicking the button invokes `jumpToMessage({ msgId, toUid })` and clears the indicator. The indicator also clears automatically after `floatingButtonLifetime` seconds (legacy fallback `10s`) or if the target `msgId` is deleted.
- **Server seen acknowledgment & multi-device clear**:
  | Command ID | Method | Domain     | Path                      | Request `params` (AES-encrypted JSON)                                                      |
  | :--------- | :----- | :--------- | :------------------------ | :----------------------------------------------------------------------------------------- |
  | `12448`    | `POST` | `reaction` | `/api/message/react_seen` | `{"seenInfos": [{"uid": "<uid>", "msgIds": ["<reactionId>"]}], "imei": "<imei>"}`          |
  | `12449`    | `POST` | `reaction` | `/api/group/react_seen`   | `{"seenInfos": [{"groupId": "<bareGrid>", "msgIds": ["<reactionId>"]}], "imei": "<imei>"}` |
  - Calls are batched on `seen_batch_time`. Error code `-69` terminates the retry loop; error code `112` retries after `3000` ms.
  - **Multi-device clear control event**: Control payload with `type: 1` (`CLEAR_UNREAD_TYPE.REACTION`), `idTo`, `isGroup`, and `lastMsgId` advances the local `lastSeenReactId` watermark and clears any pending unread-reaction indicator for that thread.
