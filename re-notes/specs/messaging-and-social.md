# Messaging, Social Graph, Reactions & Feed Boundaries

Domain: `messaging-social`
Last verified: 2026-12-03
Status: Ground-Truth Verified
Evidence tags: **[O]** Observed directly from official protocol behavior and live traffic, **[V]** Cross-verified against `alolite-core` messaging modules and integration tests.

> **Clean-Room Compliance Notice (`docs/standards/compliance-and-ip.md`):** This document specifies only wire schemas, endpoint domain routing, reaction code tables, message reconciliation invariants, and transport boundaries. No proprietary code or private user data is included.

---

## 1. Conversation Bootstrap & 1:1 vs. Group Cloud Boundary [O, V]

Startup conversation population uses two distinct HTTP paths rather than a single history endpoint:

| Command ID | Method & Path                           | Domain Key                  | Role                                                                           |
| ---------: | :-------------------------------------- | :-------------------------- | :----------------------------------------------------------------------------- |
|    `10053` | `GET /api/preloadconvers/get-last-msgs` | `conversation`              | Preload recent preview messages (`{ threadIdLocalMsgId, imei }` AES-encrypted) |
|    `12009` | `GET /api/preloadconvers/get-last-seen` | `chat`                      | Last-seen cursors across threads                                               |
|    `12120` | `GET /api/pinconvers/list`              | `conversation`              | Pinned threads                                                                 |
|    `10048` | `GET /api/hiddenconvers/get-all`        | `conversation`              | Hidden threads + MD5 PIN hash (`{ imei }` -> `{ pin, threads }`)               |
|    `10049` | `POST /api/hiddenconvers/add-remove`    | `conversation`              | Hide/unhide threads (JSON-stringified `add_threads`/`del_threads`, `imei`)     |
|    `10050` | `GET /api/hiddenconvers/update-pin`     | `conversation`              | Set/update hidden-chat PIN (`new_pin` = lowercase MD5 hex, `imei`)             |
|    `10051` | `GET /api/hiddenconvers/reset`          | `conversation`              | Reset/delete hidden-chat PIN (common query params only; no `params` payload)   |
|    `12076` | `GET /api/archivedchat/list`            | `label`                     | Archived threads                                                               |
|    `11137` | `GET /api/social/friend/getfriends`     | `profile` / `friend`        | Friend roster                                                                  |
|    `11440` | `GET /api/friend/profile/multiget`      | `friend`                    | Batch friend profiles                                                          |
|    `12506` | `GET /api/cm/getrecentv2`               | `group_cloud` (`cloud_msg`) | Recent cloud history (`Groups` & `My Cloud` only)                              |
|    `12507` | `GET /api/cm/getoldv2`                  | `group_cloud` (`cloud_msg`) | Paginated older cloud history (`Groups` & `My Cloud` only)                     |

### Critical Boundary Invariant (`error_code: 10002`)

- `/api/cm/getrecentv2` and `/api/cm/getoldv2` **only** serve Groups and My Cloud (`send2me_id`).
- Calling `getrecentv2` with a 1:1 friend user ID returns `{"data":"","error_code":10002,"error_message":"Successful."}` (`10002` = Group not found). It is not an encryption or auth error.
- 1:1 direct message history comes exclusively from `get-last-msgs` previews (`10053`), real-time WebSocket/long-poll delivery, and Phone Message Sync (`re-notes/specs/sync-and-e2ee.md`).

---

## 2. Core HTTP Endpoint Wire Shapes [O, V]

Standard response envelope: `{"error_code": 0, "error_message": "...", "data": ...}`. Double-encoded string payloads inside `data` are normalized via `crates/alolite-core/src/protocol/wire.rs` (`unwrap_data`).

- **Last Online (`GET /api/social/profile/lastOnline`, `commandId: 12090`, `profile`)**:
  - Request: `{ "uid": "<uid>", "conv_type": 1, "imei": "<imei>" }`
  - Response `data`: `{ "lastOnline": 1731215400000, "settings": { "show_online_status": true } }` (ms converted to seconds; `< 5 min` maps to online).
- **Friend Request Status (`GET /api/friend/reqstatus`, `commandId: 11430`, `friend`)**:
  - Request: `{ "fid": "<uid>", "imei": "<imei>" }`
  - Response `data`: `{ "isFriend": 0|1, "isRequesting": 0|1, "isRequested": 0|1 }`.
- **Phone Profile Lookup (`GET /api/friend/profile/get`, `commandId: 11420`, `friend`)**:
  - Request: `{ "phone": "+84901234567", "imei": "<imei>" }`
  - Response `data`: `{ "userId": "...", "displayName": "...", "zaloName": "...", "phoneNumber": "+84901234567", "avatar": "https://...", "status": "...", "isFriend": 0|1 }`.
- **Full-Resolution Profile Avatar (`GET /api/social/profile/avatar`, `commandId: 11860`, `profile`)**:
  - Request: `{ "fid": "<uid>", "imei": "<imei>" }`
  - Response `data`: `{ "full_avatar": "https://...", "bk_full_avatar": "https://..." }`.
- **Profile Extra / Feed Photos & Mutual Groups (`GET /api/social/profile/extra`, `commandId: 11864`, `profile`)**:
  - Request: `{ "profile_id": "<uid>", "imei": "<imei>" }` (skip when `<uid>` is `"0"` or self UIN).
  - Response `data`: `{ "photos": ["https://...", ...], "photoMetas": [...], "groupIds": ["<gid>", ...] }`.
- **Update Self Profile (`POST /api/social/profile/update`, `commandId: 12075`, `profile`) & Bio (`POST /api/social/profile/status`, `commandId: 11291`, `profile`)**:
  - Profile update request: `{ "profile": "{\"name\":\"...\",\"dob\":\"YYYY-MM-DD\",\"gender\":0|1}", "biz": "{\"desc\":...,\"cate\":...,\"addr\":...,\"website\":...,\"email\":...}", "language": "vi" }`. Preserve `biz` when updating a Business Account so its category is not cleared.
  - Bio update request: `{ "status": "<bio>" }`.
- **1:1 Text Message (`POST /api/message/sms`, `commandId: 11151`, `chat`)**:
  - Request: `{ "toid": "<uid>", "message": "...", "clientId": 1731215400123, "imei": "<imei>" }`
  - Response `data`: `{ "msgId": "<server_id>" }` (numeric or string coerced to string).
- **Pinned Message Boards (`12001` Group / `12065` 1:1)**:
  - Group (`GET /api/board/pin/list`, `12001`, `group_board`): `{ "groupId": "<clean_gid>", "boardVersion": 0, "imei": "<imei>" }` (`g` prefix stripped) -> `{ "items": [...], "boardVersion": N, "pinLimit": M }` (also accepts `topics`).
  - 1:1 (`GET /api/friendboard/list`, `12065`, `friend_board`): `{ "conversationId": "<uid>", "version": 0 }` -> `{ "data": [...], "version": N }`.
  - Topic entry shape: `id`, `type`, `createTime` / `ts`, and `params` (JSON object or JSON string) containing `globalMsgId` / `msgId` / `cliMsgId`, `title` / `content` / `msg`, `senderName` / `dName`, `senderId` / `fromUid`, `ts` / `time`, `thumb`, `href`.
- **Delete Conversation (`POST /api/message/deleteconver` `11778` `chat`, `POST /api/group/deleteconver` `11835` `group`)**:
  - 1:1 Request: `{ "toid": "<uid>", "cliMsgId": "<fresh_req_cli_msg_id>", "conver": { "ownerId": "<sender_uid_or_self_uin>", "cliMsgId": "<last_msg_cli_id>", "globalMsgId": "<last_msg_server_id>" }, "onlyMe": 1, "imei": "<imei>" }`.
  - Group Request: same shape with `"grid": "<clean_gid>"` (without `group_` prefix) instead of `"toid"`.
  - E2EE variants: `POST /api/e2ee/pc/message/deleteconver` (`16010`, adds `"destType": 3`) and `POST /api/e2ee/pc/group/deleteConv` (`16110`).
  - Client invariant: `cliMsgId` at the top level is a fresh monotonic client request ID, while `conver` anchors the last valid server message (`ownerId`, `cliMsgId`, `globalMsgId`). If no valid server message anchor exists, clients delete locally without calling `deleteconver`.

---

## 3. Message Reaction Protocol (1:1 & Group) [O, V]

Implemented in `crates/alolite-core/src/protocol/messaging/reactions/mod.rs`.

| Channel         | Identifier                         | Path                                          | Purpose                                                                            |
| :-------------- | :--------------------------------- | :-------------------------------------------- | :--------------------------------------------------------------------------------- |
| REST (1:1)      | `commandId: 12410`                 | `/api/message/reaction` (`reaction`)          | Add/change/clear reaction in 1:1 chat (`toid`, omits `imei`)                       |
| REST (Group)    | `commandId: 12411`                 | `/api/group/reaction` (`reaction`)            | Add/change/clear reaction in group (`grid` stripped of `"g"`, **`imei` required**) |
| Delivery / Seen | `12423`, `12424`, `12448`, `12449` | `/api/{message,group}/react_{delivered,seen}` | Reaction delivery and seen receipts                                                |
| WS Control      | `610..614`                         | `CTRL_*REACT*`                                | Offline pull (`610`, `611`), live push (`612`, `613`), cursor (`614`)              |

### 3.1 Outbound `react_list` Payload [O]

Encrypted with `session_key` (`zpw_enk`) in `POST` body `params=<base64>`:

```json
{
  "react_list": [
    {
      "message": "{\"rMsg\":[{\"gMsgID\":\"1731215399000_9\",\"cMsgID\":1731215399123,\"msgType\":1}],\"rIcon\":\"/-heart\",\"rType\":5,\"source\":6}",
      "clientId": 1731234567890
    }
  ],
  "toid": "1234567890"
}
```

- `rMsg[].gMsgID`: Global server `msgId` (or `""` if local/unconfirmed).
- `rMsg[].cMsgID`: Integer (`u64`/`i64`) parsed from target message `cliMsgId` — **must not** fall back to `msg.ts` or mobile clients fail to match and drop the reaction sync.
- `rMsg[].msgType`: Wire message type (`1` text, `2` photo, `3` voice, `4` sticker, `5` doodle, `6` contact, `7` GIF, `11` photo2, `13` animated sticker, `17` location, `18` video, `19` file, `20` recall, `25` ecard, `26` poll, `1805` link preview, `2502` sticker group, `2503` photo group).
- `source`: `6` (PC/Desktop).
- Both outer HTTP envelope AND decrypted inner application envelope return `error_code` (`0` = ok, `-69` = test flag ignored, `112` = rate-limit retry after `1000 ms`).

### 3.2 Canonical Quick & Extended Reaction Codes [O]

| Reaction                   | `rIcon`                                                                                                                                                                                                                                                                                       |                                                                                                                                                                                `rType` |
| :------------------------- | :-------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------: |
| Heart                      | `"/-heart"`                                                                                                                                                                                                                                                                                   |                                                                                                                                                                                    `5` |
| Like                       | `"/-strong"`                                                                                                                                                                                                                                                                                  |                                                                                                                                                                                    `3` |
| Laugh                      | `":>"`                                                                                                                                                                                                                                                                                        |                                                                                                                                                                                    `0` |
| Surprise                   | `":o"`                                                                                                                                                                                                                                                                                        |                                                                                                                                                                                   `32` |
| Sad                        | `":-(("`                                                                                                                                                                                                                                                                                      |                                                                                                                                                                                    `2` |
| Angry                      | `":-h"`                                                                                                                                                                                                                                                                                       |                                                                                                                                                                                   `20` |
| Clear / Remove             | `""`                                                                                                                                                                                                                                                                                          |                                                                                                                                                                                   `-1` |
| Pinned / Extended examples | `"👏"`, `"🎉"`, `"⛄️"`, `"🎁"`, `"🎄"`, `"/-rose"`, `"/-break"`, `"/-shit"`, `"/-weak"`, `"/-ok"`, `"/-v"`, `"/-thanks"`, `"/-punch"`, `":handclap"`, `"/-fade"`, `"/-bd"`, `"/-bome"`, `"/-no"`, `"/-bad"`, `"/-loveu"`, `":-*", ":')", ":b", ":d", ":3", ":p", ";xx", ";-)", ";-/", "_()_"` | `100`, `101`, `86`, `95`, `84`, `120`, `65`, `66`, `4`, `68`, `69`, `70`, `71`, `46`, `121`, `126`, `127`, `131`, `132`, `133`, `8`, `7`, `10`, `6`, `9`, `18`, `29`, `45`, `51`, `73` |

For arbitrary Unicode emojis outside the fixed registry, `rIcon` is the raw UTF-8 emoji string (max 30 chars) and `rType` is the positive 32-bit hash:

```text
simpleHash(str):
  h = 0 (wrapping 32-bit signed int)
  for each UTF-16 code unit c in str:
    h = to_i32((h << 5) - h + c)
  return abs(h)
```

---

## 4. Exact Message Identity Reconciliation Contract [O, V]

Implemented in `crates/alolite-core/src/protocol/messaging/` and tested in `crates/alolite-core/tests/message_identity_integration.rs`:

- **Allocation**: Process-local monotonic millisecond-shaped `clientId` generator shared across outbound text, group, attachment, link, sticker, reply, and forward calls so retries/fallbacks carry one caller-owned ID.
- **Matching Rules**:
  - Nonempty server IDs match strictly (`globalMsgId` / `msgId`; zero, empty, negative, or fractional IDs establish no identity).
  - Persisted canonical `id` serves as an exact compatibility alias unless both rows carry explicit differing server wire IDs (which rejects aliasing).
  - Nonempty `cliMsgId` (`client_message_id`) bridges local `out_*` echo rows and server pushes regardless of arrival order, but differing known directions, differing known wire senders, or ambiguous multi-row index matches never merge.
  - Message body text and clock timestamps **never** establish identity equality.
  - Delay-ordered send acknowledgements preserve the existing server row timestamp rather than jumping the message to the later ACK time.

---

## 5. Mobile Social Feed & Zalo Video Platform Split [O]

- **Web/PC `zpw_sek` Restriction**: Desktop/Web sessions expose only basic profile, friend roster, and own avatar APIs; there is no REST feed wall endpoint for friend timelines (`zpw_sek` calls to short-video APIs return `err: -106`).
- **Mobile Feed Transport**: Native mobile clients query/post timelines over binary TCP socket `CMD 50001` (`0xC351`) with big-endian 4-byte subcommands:
  - `GET_FEED` (`0x00150102`), `POST_FEED` (`0x00220411`), `EDIT_FEED` (`0x26580022`), HTTP fallbacks `GET/POST /api/feed` (`1057`, `1058` on `api-talk.api.zaloapp.com`), and photo upload `POST /api/photo` on `photo.talk.zing.vn` (returning `.jxl` CDN URLs).
  - Binary `GET_FEED` frame layout (`[u32 totalLen][u16 cmd=50001][u32 subCmd=0x00150102][payload]`): `u8 magic=0x01`, `i32 feed_version=2`, `i32 tab (0|1)`, `i32 page`, `i32 count (20)`, `i64 last_feed_id_server`, `i64 last_feed_id_local`, `i64 owner_id`, `i64 viewer_id`, `i16 filter_flags`.
- **Zalo Video Service**: Separate hosts (`api.zalo.video`, `uploadapi.zalo.video` with temporary S3 credentials, `wss://wss-core.zalo.video`) authenticated via dedicated `OauthToken.access_token` (`oauth.zaloapp.com`) passed as an `Authorization: Bearer` header rather than `zpw_sek`.

---

## 6. Outbound Group Mentions (`mentionInfo`) [O]

- **Text with mentions (`POST /api/group/mention`, `commandId = 11198`, `ApiDomain::Group`)**: Non-E2EE group text messages carrying at least one mention route to `/api/group/mention` instead of `/api/group/sendmsg` (`11163`). Encrypted `params` JSON carries `grid` (numeric group ID without prefix), `message`, `clientId`, `mentionInfo`, `language` (`"vi"`), `visibility` (`0`), `imei`, and optional `textProperties`.
- **`mentionInfo` wire format**: JSON-encoded string of an array of objects `{ "pos": <u32>, "len": <u32>, "uid": <string>, "type": <u8> }`, where `pos` and `len` are UTF-16 code-unit offsets into `message`, `type = 0` denotes an individual member UID, and `type = 1` with `uid = "-1"` denotes `@all`.
- **Quote and link mentions**: `/api/group/quote` (`11197`) and `/api/group/sendlink` (`11193`) accept the same JSON-encoded `mentionInfo` string inside `params` for group threads.

---

## 7. Sticker Catalog, Owned Packs & Keyword Suggestions [O, V]

All sticker catalog and suggestion endpoints target the `sticker` domain (`zpw_service_map_v3.sticker`), use `GET` with standard common query parameters, and pass AES-encrypted JSON in `&params=` (except `11748` which omits `params`).

### 7.1 Sticker Domain Endpoint Summary [O, V]

| `commandId` | Endpoint path                                  | Encrypted `params` payload                                                   | Purpose                                        |
| ----------: | :--------------------------------------------- | :--------------------------------------------------------------------------- | :--------------------------------------------- |
|     `11155` | `/api/message/sticker/category/list`           | `""`                                                                         | Legacy v1 sticker category list                |
|     `11156` | `/api/message/sticker/category/detail`         | `{"cid":<cateId>}`                                                           | Single category metadata (private/missing)     |
|     `11279` | `/api/message/sticker/sticker_detail`          | `{"sid":<stickerId>}`                                                        | Single sticker descriptor                      |
|     `11284` | `/api/message/sticker/category/sticker_detail` | `{"cid":"<cateId>"}` (`cid` as string)                                       | All sticker descriptors in a category          |
|     `11740` | `/api/message/sticker/suggest/keywords`        | `{"imei":"<client_id>"}`                                                     | Composer suggestion keyword dictionary         |
|     `11741` | `/api/message/sticker/suggest/stickers`        | `{"keyword":"<kw>","gif":1,"guggy":0\|1,"imei":"<id>"[,zmd_type,zmd_class]}` | Suggested stickers/GIFs/Guggies for a keyword  |
|     `11742` | `/api/message/effects`                         | `{"effect_ids":[<id>,...]}`                                                  | Batch sticker effect metadata                  |
|     `11743` | `/api/message/effect/get`                      | `{"id":<effectId>,"size":130}`                                               | Single sticker effect descriptor               |
|     `11745` | `/api/message/sticker/personalized/list`       | `{"imei":"<client_id>"}`                                                     | Owned/personalized sticker pack list           |
|     `11746` | `/api/message/sticker/personalized/update`     | `{"version":<u64>,"sticker_cates":[<cateId>,...],"imei":"<client_id>"}`      | Add, remove, or reorder owned sticker packs    |
|     `11747` | `/api/message/sticker/search`                  | `{"keyword":"<kw>","limit":<u32>,"srcType":<u32>,"imei":"<client_id>"}`      | Sticker search (default `limit=10, srcType=0`) |
|     `11748` | `/api/message/sticker/recommended`             | _(none; omits `&params=`)_                                                   | Recommended sticker categories                 |
|     `11751` | `/api/message/sticker/suggestion`              | `{"imei":"<client_id>"}`                                                     | Greeting ("hello") sticker suggestions         |
|     `12015` | `/api/message/sticker/tenor/mapping`           | `{"imei":"<client_id>"}`                                                     | Tenor-to-Zalo sticker mapping table            |
|     `12020` | `/api/message/sticker/category/list/v2`        | `""`                                                                         | Catalog v2 bootstrap (`dataUrl`, `cs`, `data`) |
|     `12190` | `/api/message/sticker/ai/list`                 | `{"imei":"<client_id>"}`                                                     | AI-generated sticker list                      |

### 7.2 Owned Sticker Packs & Catalog Resolution [O, V]

- **Owned Pack List (`11745` `GET /api/message/sticker/personalized/list`)**:
  - Request `params`: `{"imei":"<client_id>"}`.
  - Response `data`: `{"sticker_cates":[<cateId>,...],"version":<u64>,"removeSticker":[{"sticker_id":<u64>}],"expired_time":<seconds>}`.
  - `sticker_cates` is ordered by display precedence (fallback `[0]` for the built-in Onion pack). `expired_time` is in seconds (`refetchDelayMs = expired_time * 1000`). `removeSticker` lists individually hidden sticker IDs excluded from search and suggestion results.
- **Owned Pack Mutation (`11746` `GET /api/message/sticker/personalized/update`)**:
  - Request `params`: `{"version":<u64>,"sticker_cates":[<cateId>,...],"imei":"<client_id>"}`.
  - Response `data`: `{"version":<u64>,"sticker_cates":[<cateId>,...]}`. Adding a pack prepends (`unshift`) its `cateId`; removing splices it; reordering submits the full ordered array.
- **Catalog Bootstrap (`12020` `GET /api/message/sticker/category/list/v2`)**:
  - Request `params`: `""` (AES-encrypted empty string).
  - Response `data`: `{"dataUrl":"https://...","cs":"<md5_hex>","data":[...],"exCateIds":[<cateId>,...]}`.
  - The client fetches `dataUrl` (upgraded to HTTPS, optionally gzip-compressed), validates the response body against `cs` (falling back to inline `data` on mismatch), and filters out any category whose `id` is in `exCateIds`.
  - Category visibility (`is_hidden`): `0` (`PUBLIC`), `1` (`OFF`), `2` (`DEV`), `5` (`HIDE_STORE`), `6` (`PRIVATE`), `7` (`EXCLUSIVE`). Public store listings hide `OFF` and `HIDE_STORE`.
- **Private / Missing Pack Metadata (`11156` `GET /api/message/sticker/category/detail`)**:
  - Request `params`: `{"cid":<cateId>}`. Used to resolve metadata for an owned pack ID absent from the public `12020` catalog (such as `PRIVATE` or `EXCLUSIVE` packs).
- **Pack Stickers (`11284` `GET /api/message/sticker/category/sticker_detail`) & Single Sticker (`11279` `GET /api/message/sticker/sticker_detail`)**:
  - `11284` request `params`: `{"cid":"<cateId>"}` (`cid` serialized as string); returns an array of sticker descriptors (`id`, `cateId`, `type`, `stickerUrl`, `stickerSpriteUrl`, `stickerWebpUrl`, `totalFrames`, `version`, `checksum`).
  - `11279` request `params`: `{"sid":<stickerId>}`; returns a single sticker descriptor.
- **Multi-Device Sync**:
  - Control events with `act == "sync"` carry `{"version":<u64>,"stickerCates":[<cateId>,...]}`. Clients apply the update only when `incoming.version > local.version`, triggering a `11745` refetch if `stickerCates` is absent or empty.

### 7.3 Keyword-Driven Composer Suggestions (`11740`, `11741`) [O, V]

- **Keyword Dictionary (`11740` `GET /api/message/sticker/suggest/keywords`)**:
  - Request `params`: `{"imei":"<client_id>"}`. Refreshed when server config `ver_sticker_giphy_suggest` differs from the locally stored `ver_sticker_suggest`.
  - Response `data`: `{"keywords":["..."],"word_search":<u32>}`, where `word_search` caps the maximum word count eligible for composer suggestions.
- **Composer Matching Rules (V2)**:
  - Rejects empty text, `#`-prefixed text, multiline text (`\n`), and inputs whose whitespace-delimited word count exceeds `word_search`.
  - Lowercases trimmed text (`VNM`) and computes a Vietnamese diacritic-stripped copy (`STRIP`). Looks up the accented phrase in the keyword set first; if absent, checks the diacritic-stripped phrase.
- **Suggestion Lookup (`11741` `GET /api/message/sticker/suggest/stickers`)**:
  - Request `params`: `{"keyword":"<matched>","gif":1,"guggy":0|1,"imei":"<client_id>"}` (plus optional `zmd_type: 1` and `zmd_class` when model-predicted).
  - Response `data`: `{"sugg_sticker":[{"cate_id":<u64>,"sticker_id":<u64>}],"sugg_gif":[...],"sugg_guggy":[...],"expired_time":<u64>}`. Non-empty responses are cached by keyword for `expired_time`.
- **E2EE Privacy Boundary**:
  - E2EE threads do not send typed composer text to `11741`; suggestions in E2EE chats are evaluated locally and hydrated by `(cate_id, sticker_id)` only.

---

## 8. Hidden Conversations & PIN Sync (`hiddenconvers`) [O, V]

All four hidden-conversation endpoints target the `conversation` domain (`zpw_service_map_v3.conversation`) and use standard common query parameters.

- **List Hidden Threads & PIN (`10048` `GET /api/hiddenconvers/get-all`)**:
  - Request `params`: AES-encrypted `{"imei":"<client_id>"}`.
  - Response `data`: `{"pin":"<md5_hex>","threads":[{"thread_id":"<raw_id>","is_group":0|1}]}`.
  - `pin` is the unsalted lowercase 32-char MD5 hex digest of the 4-digit PIN, or `""` when no PIN is configured on the server (clients clear any local PIN credential when `pin === ""`). Group IDs are returned without the `g` prefix and marked with `is_group: 1`.
  - Clients re-poll `10048` on a 24-hour interval and on control-polling resync warnings.
- **Hide / Unhide Threads (`10049` `POST /api/hiddenconvers/add-remove`)**:
  - Form body: `params=<AES(JSON)>` where the inner JSON is `{"del_threads":"<json_string>","add_threads":"<json_string>","imei":"<client_id>"}`.
  - Both `add_threads` and `del_threads` are **double-encoded JSON strings** (serialized arrays of `{"thread_id":"<raw_id>","is_group":0|1}`, or `"null"` / `"[]"` when empty), not raw JSON arrays.
- **Set / Update PIN (`10050` `GET /api/hiddenconvers/update-pin`)**:
  - Request `params`: AES-encrypted `{"new_pin":"<md5_hex>","imei":"<client_id>"}` where `new_pin` is the unsalted lowercase MD5 hex digest of the 4-digit PIN.
- **Reset PIN (`10051` `GET /api/hiddenconvers/reset`)**:
  - Sent with common query parameters only (`?` + common params, omitting `&params=` and `imei`). Resets the server PIN and clears hidden threads.
- **Real-Time Multi-Device Sync (WS `cmd=601` `CTRL_PUSH_CTRL`)**:
  - Delivered under control key `"hidden_chat"` as an array of events dispatched by `act`:
    - `act: "add_remove"` — `data: {"add_items":[{"thread_id":"<raw_id>","is_group":0|1}],"del_items":[...]}`.
    - `act: "change_pin"` — `data: {"pin":"<md5_hex>"}`.
    - `act: "reset"` — clears the local PIN credential and hidden-thread list.

---

## 9. Conversation Mute & Unmute (`setmute` / `getmute`) [O, V]

Notification muting targets the `profile` domain (`zpw_service_map_v3.profile`) with standard common query parameters and AES-encrypted JSON `params`.

- **Set / Unset Mute (`11288` `POST /api/social/profile/setmute`)**:
  - Form body: `params=<URL-encoded AES(JSON)>` with inner payload `{"toid":"<raw_id>","duration":<i64>,"action":1|3,"startTime":<unix_sec>,"muteType":1|2,"imei":"<client_id>"}`.
  - `toid`: raw peer or group ID with any `g` prefix stripped.
  - `action`: **`1`** (`SET_MUTE`) to mute, **`3`** (`UNSET_MUTE`) to unmute. Sending `action: 2` is rejected by the server with invalid-parameter errors.
  - `muteType`: `1` for 1-1 conversations, `2` for groups.
  - `duration`: mute length in seconds (`-1` for indefinite mute; unmute requests also send `-1`). Standard desktop presets include `3600` (1 hour), `14400` (4 hours), seconds until next `08:00` local time, and `-1` (until manually re-enabled); any positive finite duration in seconds (e.g. `900` for 15 minutes) is also accepted.
  - `startTime`: current Unix timestamp in seconds.
- **Fetch Muted Snapshot (`11280` `GET /api/social/profile/getmute`)**:
  - Query: `?` + common params + `&params=<URL-encoded AES({"imei":"<client_id>"})>`.
  - Response `data`: `{"chatEntries":[...],"groupChatEntries":[...]}`, where each entry carries `id`, `duration` (`-1` = indefinite), and `startTime`/`systemTime`.
- **Real-Time Sync (WS `cmd=601` `CTRL_PUSH_CTRL`)**:
  - Delivered under control key `"mute"` as an array of `{"act":"set"|"unset","data":{"toId":"<raw_id>","duration":<i64>,"systemTime":<unix_sec>,"muteType":1|2}}`.
  - `muteType == 1` maps to `toId`; `muteType == 2` maps to `g` + `toId`. Expired finite `"set"` events (`now_sec - systemTime > duration`) are ignored.

---

## 10. GIF Search, Trending & Send Protocol (`giphy` / `gif`) [O, V]

Online GIF browsing and search target the `sticker` domain (`zpw_service_map_v3.sticker`), while sending an online GIF targets the `file` domain (`zpw_service_map_v3.file`).

### 10.1 Giphy Catalog & Search Endpoints (`ApiDomain::Sticker`) [O, V]

All Giphy catalog endpoints use `GET` with standard common query parameters and `&params=<URL-encoded AES(JSON)>`.

| `commandId` | Endpoint path                   | Encrypted `params` payload                            | Response `data` field |
| ----------: | :------------------------------ | :---------------------------------------------------- | :-------------------- |
|     `11294` | `/api/message/giphy/cates`      | `{"offset":<u32>,"limit":<u32>}`                      | `data.data_list`      |
|     `11295` | `/api/message/giphy/gifs`       | `{"cate_id":<u64>,"offset":<u32>,"limit":<u32>}`      | `data.data_list`      |
|     `11296` | `/api/message/giphy/trending`   | `{"offset":<u32>,"limit":<u32>,"imei":"<client_id>"}` | `data.data_list`      |
|     `11297` | `/api/message/giphy/search`     | `{"keyword":"<kw>","offset":<u32>,"limit":<u32>}`     | `data.data_list`      |
|     `11298` | `/api/message/giphy/dicts`      | `{"offset":<u32>,"limit":<u32>}`                      | `data.data_list`      |
|     `11299` | `/api/message/giphy/gifsbydict` | `{"dic_id":<u64>,"offset":<u32>,"limit":<u32>}`       | `data.data_list`      |

Each entry in `data.data_list` carries:

- `id`: Giphy item identifier string (sent back as `contentId`).
- `original`: `{ "url": "<https_url>", "width": <u32>, "height": <u32> }` — full-size animated GIF asset and dimensions.
- `normal`: `{ "url": "<https_url>", "width": <u32>, "height": <u32> }` — downsized preview/thumbnail asset.
- Optional `hd` (`{ "url": "..." }`) and `preview` (`{ "url": "..." }`) variants used as fallbacks when `normal.url` or `original.url` is absent.

### 10.2 Outbound Online GIF (`11292` 1:1, `11194` Group) [O, V]

- **Endpoints**: `POST /api/message/gif` (`commandId: 11292`, 1:1) and `POST /api/group/gif` (`commandId: 11194`, group), both routed to `ApiDomain::File` (`zpw_service_map_v3.file`).
- **Transport**: `POST` with `?` + standard common query parameters + `&params=<URL-encoded AES(JSON)>`, `Content-Type: application/x-www-form-urlencoded`, and an empty request body.
- **Encrypted inner JSON (`type: 0`, online Giphy GIF)**:
  - Common fields: `thumb` (`normal.url` fallback `original.url`), `width` (`original.width`), `height` (`original.height`), `msg` (`""`), `type` (`0`; `type: 1` is reserved for chunked local GIF uploads), `href` (`original.url`), `contentId` (`id`), `src` (`-1` default source), `ttl` (`0`), and `clientId` (JSON-stringified client message ID, e.g. `"1731215400123"`).
  - 1:1 adds `toid: "<uid>"`.
  - Group adds `grid: "<clean_gid>"` (with any `g` prefix stripped) and `visibility: 0`.
- **E2EE Boundary**: E2EE GIF delivery uses dedicated endpoints (`16011` `/api/e2ee/pc/message/gif`, `16113` `/api/e2ee/pc/group/gif`) and is outside standard non-E2EE online GIF send.

### 10.3 Chunked GIF Upload (`type: 1`, `11293` + `11292` / `11194`) [O, V]

Local or external GIFs outside Giphy/Zalo CDN are uploaded in two stages on `ApiDomain::File`:

1. **Thumbnail Upload (`11293` `POST /api/message/upthumb`)**:
   - Query: `?` + standard common params + `&params=<URL-encoded AES({"clientId":<u64>,"imei":"<client_id>"[, "isGroup":true]})>`.
   - Multipart form field `fileContent` carries a JPEG/PNG preview frame; decrypted response `data` returns `{"clientFileId":<u64>,"url":"<https_thumb_url>"}`.
2. **Chunked GIF Send (`11292` `/api/message/gif` or `11194` `/api/group/gif`)**:
   - Splits raw GIF bytes into `512_000`-byte chunks (`chunkId` `1..=totalChunk`) with MD5 hex `checksum` of the full file.
   - Each chunk is sent as `POST` with multipart field `chunkContent` and encrypted query `params` containing `{ clientId, fileName, totalSize, width, height, msg, type: 1, ttl: 0, thumb, checksum, totalChunk, chunkId, toid | (grid + visibility: 0) }`.
   - Intermediate chunks return `error_code: 220` or `1`; the final chunk returns `error_code: 0` (or `data.isFinish: true`) with `msgId`.

---

## 11. Contact Aliases (`alias` / `12200..12202`, `12205`) [O, V]

Contact nicknames target the `alias` domain (`zpw_service_map_v3.alias`, fallback `tt-alias-wpa.chat.zalo.me`) using `GET` requests with standard common query parameters and `&params=<URL-encoded AES(JSON)>`.

### 11.1 Alias Endpoint Summary [O, V]

| `commandId` | Endpoint path        | Encrypted `params` payload                                       | Purpose                                   |
| ----------: | :------------------- | :--------------------------------------------------------------- | :---------------------------------------- |
|     `12200` | `/api/alias/list`    | `{"page":<u32>,"count":<u32>,"imei":"<client_id>"}`              | Legacy paginated alias list               |
|     `12201` | `/api/alias/update`  | `{"friendId":"<uid>","alias":"<nickname>","imei":"<client_id>"}` | Set or update a friend's alias            |
|     `12202` | `/api/alias/remove`  | `{"friendId":"<uid>"}`                                           | Remove a friend's alias                   |
|     `12205` | `/api/alias/list/v2` | `{"page":<u32>,"count":<u32>,"src":<i32>,"imei":"<client_id>"}`  | Paginated alias list v2 (with sync `src`) |

### 11.2 Pagination, Precedence & Error Codes [O, V]

- **List Response (`12200` / `12205`)**: `data` contains `{"items":[{"userId":"<uid>","alias":"<nickname>"},...],"updateTime":<u64>,"hasMore":<bool>}`.
- **Pagination**: `page` is 1-based (`page = 1, 2, ...`, `count = 100` max). Clients continue fetching while `hasMore === true` (or while `items.length === count` if `hasMore` is omitted).
- **Precedence & Filtering**: Entries where `userId == self_uin` or `alias` is empty are ignored. Display name precedence is `aliasName > phonebookName > zaloName / displayName`.
- **Sync `src` values (`12205`)**: `-1` default, `4` real-time update signal, `5` periodic sync, `7` login/initial sync.
- **Mutation Error Codes (`12201`)**: `237` (alias list full), `221` (rate-limited / too many requests), `239` (strangers not supported — friends only).

### 11.3 Real-Time Sync (WS `cmd=601` `CTRL_PUSH_CTRL` / `cmd=603` `CTRL_PULL_CTRL`) [O, V]

- Delivered either inside `controls[].content` control items or under control key `"alias"` / `"profile"` as an array of event objects.
- Any entry with `act_type == "alias"` signals that aliases were added, updated, or removed on another device and triggers a full `12205` (`src = 4`) refresh.

---

## 12. Open Questions [U]

- Complete per-field schemas for infrequently called `Group` (`57` endpoints) and `File` (`43` endpoints) families remain partially mapped and should be documented on demand as each command is exercised.
