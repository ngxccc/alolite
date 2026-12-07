# Zalo Polls & Group Board (Notes, Reminders, Pinned Topics)

Domain: polls-group-board
Last verified: 2026-12-06
Status: Reference
Evidence tags: **[O]** Observed from Zalo PC `26.11.20` protocol handlers and clean-room wire cross-checks, **[I]** Inferred from surrounding wire structure.

> **Clean-Room Compliance Notice (`docs/standards/compliance-and-ip.md`):** This specification documents clean-room HTTP command IDs, AES-encrypted parameter schemas, and state transitions for Zalo Polls (`#144`, `#199`, `#200`) and Group Board topics/reminders/personal todos. No proprietary binaries, verbatim source extracts, bundle hashes, or user PII are included.

## 1. Zalo Polls (`#144`, `#199`, `#200`)

### 1.1 Poll HTTP Endpoints (`group_poll` Domain) **[O]**

All endpoints use standard common query params plus AES-encrypted JSON `params`:

| Command ID | Method | Path                   | Request `params` (AES-encrypted JSON)                                                                                                                      |
| :--------- | :----- | :--------------------- | :--------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `12080`    | `POST` | `/api/poll/create`     | `{"group_id", "question", "options", "allow_multi_choices", "allow_add_new_option", "is_anonymous", "poll_type", "expired_time", "pinAct", "src", "imei"}` |
| `12081`    | `GET`  | `/api/poll/detail`     | `{"poll_id", "imei"}`                                                                                                                                      |
| `12083`    | `GET`  | `/api/poll/option/add` | `{"poll_id", "new_options", "voted_option_ids"}`                                                                                                           |
| `12084`    | `GET`  | `/api/poll/vote`       | `{"poll_id", "option_ids", "imei"}`                                                                                                                        |
| `12085`    | `POST` | `/api/poll/share`      | `{"poll_id", "imei"}`                                                                                                                                      |
| `12089`    | `POST` | `/api/poll/end`        | `{"poll_id", "imei"}` (locks the poll permanently)                                                                                                         |

### 1.2 Poll Creation & Detail Fields **[O]**

| Field                  | Type    | Semantics                                                                                                                                                    |
| :--------------------- | :------ | :----------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `group_id`             | string  | Bare numeric group ID (strip local `g` prefix).                                                                                                              |
| `poll_id`              | integer | Server-assigned poll identifier returned by `12080` and embedded in `MSG_POLL` (`message.params.pollId`).                                                    |
| `creator`              | string  | Poll creator UID (`creator` / `creatorUid` / `creatorId`).                                                                                                   |
| `question`             | string  | Poll title / prompt text.                                                                                                                                    |
| `options`              | array   | On create: string array (`min_options = 2`, `max_options = 30`, overridable via `settings.group_poll`). On detail: option objects carrying `{ votes, ... }`. |
| `allow_multi_choices`  | boolean | Allow selecting more than one option per voter.                                                                                                              |
| `allow_add_new_option` | boolean | Allow non-creator group members to append options via `12083`.                                                                                               |
| `is_anonymous`         | boolean | Hide voter identities; disables voter-detail inspection in UI.                                                                                               |
| `is_hide_vote_preview` | boolean | Hide vote breakdown until user votes or poll ends; disables preview detail.                                                                                  |
| `poll_type`            | integer | `0` for standard group poll.                                                                                                                                 |
| `expired_time`         | integer | Unix timestamp (ms) when poll auto-closes; `0` for no expiration.                                                                                            |
| `pinAct`               | integer | `1` to pin created poll as a group board topic (`POLL_TOPIC`), `0` otherwise.                                                                                |

### 1.3 Poll Interaction & Error Rules **[O]**

- **Vote detail visibility**: Disabled when total votes across all options `<= 0`, OR `is_anonymous == true`, OR `is_hide_vote_preview == true`.
- **Add option + auto-vote (`12083`)**: Supplies both `new_options` (array of new option texts) and `voted_option_ids` (currently selected option IDs to preserve/apply in one round-trip).
- **Pinning**: Polls integrate with Group Board pinned topics (`POLL_TOPIC`) using `poll_id.toString()` as `topicId` and `{ title: question, pollId: poll_id }` in topic `params`.
- **Invalid group error**: `error_code === 161` on `12080` signals an invalid/inaccessible group (`handleInvalidGroup`).

---

## 2. Group Board: Notes, Reminders & Pinned Topics **[O]**

### 2.1 Group Board HTTP Endpoints (`group_board` Domain)

| Command ID | Method | Path                                 | Request `params` (AES-encrypted JSON)                                                                                 | Response `data` notes                                                                                |
| :--------- | :----- | :----------------------------------- | :-------------------------------------------------------------------------------------------------------------------- | :--------------------------------------------------------------------------------------------------- |
| `12140`    | `GET`  | `/api/board/list`                    | `{"group_id", "board_type": 0, "page", "count", "last_id": 0, "last_type": 0, "imei"}`                                | `{ items: [{ boardType, data }], count }`; non-poll `data.params` may arrive as a JSON string        |
| `12001`    | `GET`  | `/api/board/pin/list`                | `{"groupId", "boardVersion", "imei"}`                                                                                 | `{ items \| topics, boardVersion, pinLimit }`                                                        |
| `12002`    | `POST` | `/api/board/pin/update`              | `{"groupId", "topics", "boardVersion"}` (reorder pinned topics)                                                       | Ack / updated `boardVersion`                                                                         |
| `12007`    | `POST` | `/api/board/topic/createv2`          | `{"grid", "type": 0, "color", "emoji", "startTime", "duration": -1, "params", "pinAct", "repeat", "src": 1, "imei"}`  | Created note or group reminder object; `params` may arrive as a JSON string                          |
| `12141`    | `POST` | `/api/board/topic/create`            | Legacy v1 create (`needPin` boolean instead of `pinAct`)                                                              | Superseded by `12007`                                                                                |
| `12008`    | `POST` | `/api/board/topic/updatev2`          | `{"grid", "type": 0, "color", "emoji", "startTime", "duration": -1, "params", "topicId", "pinAct", "repeat", "imei"}` | Updated note or group reminder object; `params` may arrive as a JSON string                          |
| `12142`    | `POST` | `/api/board/topic/update`            | Legacy v1 update (`needPin` boolean instead of `pinAct`)                                                              | Superseded by `12008`                                                                                |
| `12143`    | `POST` | `/api/board/topic/remove`            | `{"grid", "topicId", "imei"}`                                                                                         | Empty string or numeric ack                                                                          |
| `12004`    | `GET`  | `/api/board/pinv2`                   | `{"grid", "topicId", "type"}` (legacy `12144` `/api/board/pin`)                                                       | Ack                                                                                                  |
| `12005`    | `GET`  | `/api/board/unpinv2`                 | `{"grid", "topic": {"topicId", "topicType"}, "boardVersion", "imei"}` (legacy `12145` `/api/board/unpin`)             | Ack                                                                                                  |
| `12010`    | `GET`  | `/api/board/multi_unpin`             | `{"grid", "topics": [{"topicId", "topicType"}], "boardVersion"}`                                                      | Ack                                                                                                  |
| `12086`    | `GET`  | `/api/board/topic/listResponseEvent` | `{"eventId"}` (reminder RSVP attendance list)                                                                         | `{ acceptMember: string[], rejectMember: string[] }`                                                 |
| `12088`    | `GET`  | `/api/board/topic/getReminder`       | `{"eventId", "imei"}`                                                                                                 | Group reminder detail (`id`, `groupId`, `creatorId`, `startTime`, `repeat`, `params`, `responseMem`) |
| `12425`    | `GET`  | `/api/board/listReminder`            | `{"objectData": "<JSON { group_id, board_type: 1, page, count, last_id: 0, last_type: 0 }>", "imei"}`                 | `data` arrives as a JSON-encoded string representing a list of group reminder objects                |

### 2.2 1:1 Reminders & Personal Todos (`group_board` / `boards` Domain) **[O]**

| Command ID | Method | Path                               | Request `params` (AES-encrypted JSON)                                                                                                                       | Response `data` notes                                                                  |
| :--------- | :----- | :--------------------------------- | :---------------------------------------------------------------------------------------------------------------------------------------------------------- | :------------------------------------------------------------------------------------- |
| `12429`    | `POST` | `/api/board/oneone/create`         | `{"objectData": "<JSON { toUid, type: 0, color, emoji, startTime, duration: -1, params: { title }, needPin: false, repeat, creatorUid, src: 1 }>", "imei"}` | Created 1:1 reminder (`reminderId`, `creatorUid`, `toUid`, `startTime`, `repeat`, ...) |
| `12430`    | `POST` | `/api/board/oneone/update`         | `{"objectData": "<JSON { toUid, type: 0, color, emoji, startTime, duration: -1, params: { title }, needPin: false, reminderId, repeat }>"}`                 | Updated 1:1 reminder                                                                   |
| `12431`    | `POST` | `/api/board/oneone/remove`         | `{"uid", "reminderId"}`                                                                                                                                     | Empty string or numeric ack                                                            |
| `12432`    | `GET`  | `/api/board/oneone/list`           | `{"objectData": "<JSON { uid, board_type: 1, page, count, last_id: 0, last_type: 0 }>"}`                                                                    | `data` arrives as a JSON-encoded string representing a list of 1:1 reminder objects    |
| `12413`    | `POST` | `/api/board/personal/todo/create`  | `{"creator", "content", "dueDate", "assignees", "extra", "description", "watchers", "status", "src", "imei"}`                                               | Created personal todo                                                                  |
| `12414`    | `POST` | `/api/board/personal/todo/update`  | `{"id", "content", "dueDate", "assignees", "description", "watchers", "status"}`                                                                            | Updated personal todo                                                                  |
| `12415`    | `GET`  | `/api/board/personal/delete`       | `{"id": "<taskId>"}`                                                                                                                                        | Ack                                                                                    |
| `12416`    | `GET`  | `/api/board/personal/list`         | `{"page", "count", "imei"}` **[I]**                                                                                                                         | List of personal todos                                                                 |
| `12417`    | `GET`  | `/api/board/personal/get`          | `{"id": "<taskId>", "imei": "<imei>"}`                                                                                                                      | Single personal todo                                                                   |
| `12418`    | `GET`  | `/api/board/personal/todo/status`  | `{"id": "<taskId>", "status": <int>, "imei": "<imei>"}`                                                                                                     | Updated todo status ack                                                                |
| `12426`    | `GET`  | `/api/board/personal/todo/ding`    | `{"taskIds": [<id>, ...]}` (nudge assignees)                                                                                                                | Ack                                                                                    |
| `12427`    | `GET`  | `/api/board/personal/todo/dingack` | `{"taskIds": [<id>, ...]}` (acknowledge nudge)                                                                                                              | Ack                                                                                    |
| `12603`    | `GET`  | `/api/board/personal/todo/verify`  | `{"scrollId": "<cursor>", "lastUpdatedTime": <ms>, "imei": "<imei>"}`                                                                                       | Incremental todo sync payload                                                          |

- **Todo `extra` object**: `{ toUid, msgId, isGroup, cliMsgId, msgType, mention, ownerMsgUId, message }` (`dueDate = -1` for no due date; `watchers = "[]"`).

### 2.3 Wire Enums & Payload Invariants **[O]**

- **Board type (`boardType` / `board_type`)**: `0` = all (request filter for `12140`), `1` = note / reminder list (`12425`, `12432`), `2` = pinned message, `3` = poll.
- **Topic type (`type`)**: `0` = note or reminder, `2` = pinned message, `3` = poll.
- **Repeat mode (`repeat`)**: `0` = none, `1` = daily, `2` = weekly, `3` = monthly.
- **Pin action (`pinAct`)**: On create (`12007`): `0` = unpinned, `1` = pin. On update (`12008`): `1` = pin, `2` = unpinned.
- **Color default**: `-16777216` (`0xFF000000` ARGB) for notes and edits; `-16245706` default for newly created reminders.
- **Unset schedule sentinels**: `startTime = -1`, `duration = -1`, `repeat = 0`; `src = 1` on create.
- **`params` encoding**: For group topics (`12007`/`12008`), JSON-stringified object containing `{ title, ...extraParams }` (plus `onlyMe: 1` for private reminders). For 1:1 reminders (`12429`/`12430`), `objectData` is stringified while inner `params` remains a plain JSON object `{ title }`.
- **Reminder permissions**:
  - When `audience === "onlyMe"`: only `creatorId` may view, edit, or delete (`canRsvp = false`).
  - In group scope: `creatorId`, group owner (`isOwner`), and group admins (`isAdmin`) may edit/delete; all non-deleted group members may RSVP (`canRsvp = true`).

### 2.4 Pinned Messages (Group `type = 2` & 1:1 `friend_board`) **[O]**

- **Group pinned message (`POST /api/board/topic/createv2`, `12007`)**:
  - Uses `type: 2` (`MSG_TOPIC`), `color: -16777216`, `emoji`, `startTime: -1`, `duration: -1`, `repeat: 0`, `pinAct: 1`, `src: 1`, and stringified `params` containing `{"client_msg_id", "global_msg_id", "senderUid", "senderName", "msg_type", "title"}` (plus `"href"`, `"linkCaption"`, `"thumb"` when present). Poll messages pin via `GET /api/board/pinv2` (`12004`) with `type: 3`.
- **1:1 pinned messages (`friend_board` Domain)**:
  - `12065` `GET /api/friendboard/list`: `{"conversationId": "<uid>", "version": 0}` -> `{ "data": [...], "version": N }`.
  - `12067` `GET /api/friendboard/create`: `{"conversationId": "<uid>", "topic": {"type": 2, "color", "emoji", "startTime": -1, "duration": -1, "repeat": 0, "pinAct": 1, "src": -1, "params": "<JSON>"}, "version": N, "lang": "vi"}`.
  - `12068` `GET /api/friendboard/reorder`: `{"conversationId": "<uid>", "topics": [{"topicId", "topicType"}], "version": N, "lang": "vi"}`.
  - `12069` `GET /api/friendboard/multi_unpin`: `{"conversationId": "<uid>", "topics": [{"topicId", "topicType"}], "version": N, "lang": "vi"}`.
