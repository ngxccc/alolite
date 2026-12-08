# Conversation Labels, Contact Aliases, Hidden Chats & Account Settings

Domain: labels-aliases-privacy
Last verified: 2026-12-04
Status: Reference
Evidence tags: **[O]** Observed from Zalo PC `26.11.20` protocol handlers, **[V]** Cross-verified against `crates/alolite-core/src/protocol/messaging/threads/mutations/mod.rs`.

> **Clean-Room Compliance Notice (`docs/standards/compliance-and-ip.md`):** This specification documents clean-room HTTP command IDs and AES-encrypted JSON payload schemas for conversation labels, contact aliases, hidden conversations (PIN-protected threads), and account/privacy/2FA settings. No proprietary binaries, verbatim source extracts, bundle hashes, or user PII are included.

## 1. Conversation Labels (`label` Domain) **[O]**

| Command ID | Method | Path                    | Request `params` (AES-encrypted JSON)                          |
| :--------- | :----- | :---------------------- | :------------------------------------------------------------- |
| `12161`    | `GET`  | `/api/convlabel/get`    | `{"imei": "<imei>"}`                                           |
| `12160`    | `POST` | `/api/convlabel/update` | `{"labelData": <payload>, "version": <int>, "imei": "<imei>"}` |

- `version` acts as an optimistic concurrency token; clients send the full updated `labelData` snapshot along with their last known `version`.
- Both `12161` and `12160` return a nested decrypted `{ error_code, error_message, data }` envelope inside the outer `data` field. When `version` is stale on `12160`, the outer envelope returns `error_code: 0` while the inner envelope returns `error_code: 230` (`"Outdated input"`); clients must re-fetch `12161` and retry.

---

## 2. Contact Aliases (`alias` Domain) **[O]**

| Command ID | Method | Path                 | Request `params` (AES-encrypted JSON)                                        |
| :--------- | :----- | :------------------- | :--------------------------------------------------------------------------- |
| `12200`    | `GET`  | `/api/alias/list`    | `{"page": <int>, "count": <int>, "imei": "<imei>"}` (defaults: `1`, `20`)    |
| `12205`    | `GET`  | `/api/alias/list/v2` | `{"page": <int>, "count": <int>, "src": <int>, "imei": "<imei>"}` (`src=-1`) |
| `12201`    | `GET`  | `/api/alias/update`  | `{"friendId": "<uid>", "alias": "<name>", "imei": "<imei>"}`                 |
| `12202`    | `GET`  | `/api/alias/remove`  | `{"friendId": "<uid>"}`                                                      |

---

## 3. Hidden Conversations (`conversation` Domain) **[O, V]**

| Command ID | Method | Path                            | Request `params` (AES-encrypted JSON)                                              |
| :--------- | :----- | :------------------------------ | :--------------------------------------------------------------------------------- |
| `10048`    | `GET`  | `/api/hiddenconvers/get-all`    | `{"imei": "<imei>"}`                                                               |
| `10049`    | `POST` | `/api/hiddenconvers/add-remove` | `{"del_threads": "<JSON array>", "add_threads": "<JSON array>", "imei": "<imei>"}` |
| `10050`    | `GET`  | `/api/hiddenconvers/update-pin` | `{"new_pin": "<pin>", "imei": "<imei>"}`                                           |
| `10051`    | `GET`  | `/api/hiddenconvers/reset`      | _(common params only; resets hidden-chat PIN and unhides threads)_                 |

- **`add_threads` / `del_threads` encoding**: Both fields are JSON-stringified arrays inside the outer encrypted `params` JSON object.
- Cross-verified `[V]` with `update_hidden_pin` and `reset_hidden_pin` in `crates/alolite-core/src/protocol/messaging/threads/mutations/mod.rs`.

---

## 4. Account, Privacy & 2FA Settings (`auth` Domain) **[O]**

| Command ID | Method | Path                      | Request `params` (AES-encrypted JSON)                                                            |
| :--------- | :----- | :------------------------ | :----------------------------------------------------------------------------------------------- |
| `12113`    | `GET`  | `/api/setting/me`         | _(common params only; returns account & `privacy_settings` map)_                                 |
| `12033`    | `GET`  | `/api/setting/update`     | `{<settingKey>: <value>, ...}` (e.g., `{"archivedChatStatus": 0\|1}`)                            |
| `12066`    | `GET`  | `/api/update/setting/2FA` | `{"updateType": 1\|2, "submitOTP": 0\|1, "otp"?: "<otp_code>"}`                                  |
| `12110`    | `GET`  | `/api/setting/rating`     | Query params (unencrypted): `type`, `client_version`, `imei`, `question_id`, `rating`, `comment` |

- **2FA two-step flow (`12066`)**:
  - `updateType = 1` turns 2FA **ON**; `updateType = 2` turns 2FA **OFF**.
  - First call sends `submitOTP = 0` to request/trigger OTP verification (or complete immediately if no OTP challenge is required); second call sends `submitOTP = 1` with `"otp": "<user_otp>"`.
