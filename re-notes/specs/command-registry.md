# HTTP REST Endpoint Catalog, Envelopes & WebSocket Registry

Domain: `command-registry`
Last verified: 2026-12-03
Status: Ground-Truth Verified
Evidence tags: **[O]** Observed directly from official protocol behavior and live traffic, **[V]** Cross-verified against live QR-authenticated sessions and `alolite-core`.

> **Clean-Room Compliance Notice (`docs/standards/compliance-and-ip.md`):** This document records only transport routing metadata, `(commandId, domain, path)` tables, error codes, and typed wire struct pointers. No proprietary code or private credentials are included.

> **Source of Truth.** For Rust code, `crates/alolite-core/src/protocol/endpoints.rs` owns all host URLs (`SERVICE_MAP_V3` + fallbacks), `crates/alolite-core/src/protocol/registry/http_table.rs` owns all HTTP `commandId` mappings, and `crates/alolite-core/src/protocol/registry/ws.rs` owns all WebSocket `cmd` constants.

---

## 1. Outbound Pipeline, Envelopes & Error Codes [O, V]

Every outbound HTTP call follows one uniform pipeline:

```text
build params (JSON object)
  -> ParamCipher v2 (AES-CBC, MD5 signkey)   crates/alolite-core/src/protocol/param_cipher.rs
  -> signkey over sorted signed field set    crates/alolite-core/src/protocol/crypto.rs
  -> attach session cookies (zpw_sek)        crates/alolite-core/src/protocol/session/
  -> send via shared reqwest client
```

- **Canonical Headers**: `Origin: https://chat.zalo.me`, `Referer: https://chat.zalo.me/`.
- **Standard Envelope**: `{ "error_code": 0, "error_message": "Successful", "data": ... }`. `crates/alolite-core/src/protocol/wire.rs` (`unwrap_data`) handles double-encoded stringified JSON inside `data`.

| `error_code`   | Meaning                            | Handling in `alolite-core`                                  |
| :------------- | :--------------------------------- | :---------------------------------------------------------- |
| `0`            | Success                            | Decrypt and deserialize `data`                              |
| `114`          | Invalid parameter type             | Malformed nested JSON payload; do not retry                 |
| `161`          | Invalid or inaccessible group      | Poll create (`12080`): invalid group; no retry              |
| `212`          | Quick message item not found       | Update/delete (`12026`/`12032`): trigger `version=0` resync |
| `821`          | Quick message quota exceeded       | Create (`12029`): fail closed; do not retry                 |
| `429`          | Rate limited                       | Exponential backoff with jitter                             |
| `600` / `-102` | Session missing or expired         | Fail closed; clear session and trigger re-auth              |
| `10002`        | Group not found (`cm/getrecentv2`) | Expected when called with a 1:1 UID                         |
| `18010`        | QR login rejected on mobile        | Discard ticket and request a fresh QR code                  |
| `18012`        | QR scanned, awaiting confirmation  | Continue `chk_wait_cfirm` polling                           |
| `18022`        | Invalid signature                  | Wrong `signkey` field set (e.g. unwanted `ref`)             |
| `18029`        | Captcha required                   | Prompt captcha via `11325` and retry `11176`                |
| `18060`        | Invalid encryption protocol        | Request bypassed `ParamCipher v2`; do not retry             |

---

## 2. Dynamic Service Host Map (`zpw_service_map_v3`) [O, V]

| Service Key                    | Representative Host / Source                                        | Purpose                                                         |
| :----------------------------- | :------------------------------------------------------------------ | :-------------------------------------------------------------- |
| `auth` / `wpa`                 | `https://wpa.chat.zalo.me`                                          | Login, QR, server info, captcha                                 |
| `chat`                         | `zpw_chts_new` / `https://tt-chat3-wpa.api.zaloapp.com`             | Message send & polling                                          |
| `conversation`                 | `zpw_ctrs_new` / `https://p5-ctl-chat.zaloapp.com`                  | Conversation control plane                                      |
| `file`                         | `zpw_service_map_v3.file` / `https://tt-files-wpa.zaloapp.com`      | Attachments & Sync V1 snapshots                                 |
| `sticker`                      | `zpw_service_map_v3.sticker` / `https://tt-sticker-wpa.zaloapp.com` | Sticker catalog                                                 |
| `profile` / `friend` / `group` | `zpw_service_map_v3`                                                | Social graph, groups, profiles                                  |
| `reaction`                     | `https://reaction.api.zaloapp.com`                                  | Message/group reactions                                         |
| `zwid`                         | `https://zwid.api.zalo.me`                                          | `/api/znoise` (`12390`) plain-to-noised ID lookup               |
| WebSocket                      | `config.zpw_ws` (`wss://ws{1..8}-msg.chat.zalo.me`)                 | Realtime push & pull (`re-notes/specs/realtime-and-polling.md`) |

---

## 3. Complete HTTP `commandId` Catalog (437 entries) [O]

Grouped by `ApiDomain`. Source of truth: `crates/alolite-core/src/protocol/registry/http_table.rs`
(sorted ascending for binary search). Grouped by `ApiDomain`.

### Auth — 38 endpoints

Authentication, session lifecycle, registration, account settings, and 2FA.

| `commandId` | Endpoint path                          |
| ----------: | :------------------------------------- |
|     `11133` | `/api/login/reqqr`                     |
|     `11134` | `/api/login/getLoginInfo`              |
|     `11135` | `/api/login/logOut`                    |
|     `11160` | `/api/login/chkUpdate`                 |
|     `11172` | `/api/feedback`                        |
|     `11176` | `/api/login/loginByPasswv2`            |
|     `11177` | `/api/enterprise/login/emailPassword`  |
|     `11179` | `/api/login/completeRemoveData`        |
|     `11322` | `/api/login/getSupportCountry`         |
|     `11323` | `/api/login/getServerInfo`             |
|     `11325` | `/api/login/getCaptcha`                |
|     `11327` | `/api/login/popup`                     |
|     `11329` | `/api/login/setting`                   |
|     `11330` | `/api/register/verifyPhone`            |
|     `11331` | `/api/register/getActiveCodeBySms`     |
|     `11332` | `/api/register/getActiveCodeByVoice`   |
|     `11333` | `/api/register/validateActiveCode`     |
|     `11334` | `/api/update/profile`                  |
|     `11335` | `/api/update/password`                 |
|     `11336` | `/api/login/loginByFacebook`           |
|     `11337` | `/api/login/getActiveCodeByZalo`       |
|     `11338` | `/api/login/linkFacebook`              |
|     `11339` | `/api/login/fblogout`                  |
|     `11341` | `/api/login/fbAuth`                    |
|     `11343` | `/api/login/getFbAuthInfo`             |
|     `11346` | `/api/login/actlistv2`                 |
|     `11347` | `/api/register/verifyExt`              |
|     `12018` | `/api/register/signUpWithPwd`          |
|     `12019` | `/api/update/checkHasPassword`         |
|     `12021` | `/api/login/loginByResetPwd`           |
|     `12033` | `/api/setting/update`                  |
|     `12066` | `/api/update/setting/2FA`              |
|     `12110` | `/api/setting/rating`                  |
|     `12111` | `/api/syncmsg/confirm`                 |
|     `12113` | `/api/setting/me`                      |
|     `12382` | `/api/login/hasNewMsg`                 |
|     `12600` | `/api/login/ssoSyncMp3`                |
|     `12601` | `/api/login/loginByFacebookWithSecure` |

### Profile — 43 endpoints

User profiles, social graph queries, avatars, mute settings, and presence.

| `commandId` | Endpoint path                               |
| ----------: | :------------------------------------------ |
|     `11137` | `/api/social/friend/getfriends`             |
|     `11138` | `/api/social/friend/verify`                 |
|     `11139` | `/api/social/profile/me-v2`                 |
|     `11140` | `/api/social/friend/getprofiles/v2`         |
|     `11141` | `/api/social/friend/getclosedfriends`       |
|     `11142` | `/api/social/profile/ping`                  |
|     `11143` | `/api/social/profile/deactive`              |
|     `11280` | `/api/social/profile/getmute`               |
|     `11288` | `/api/social/profile/setmute`               |
|     `11289` | `/api/social/profile/updatelang`            |
|     `11290` | `/api/social/friend/onlines`                |
|     `11291` | `/api/social/profile/status`                |
|     `11860` | `/api/social/profile/avatar`                |
|     `11862` | `/api/social/friend/phonebook`              |
|     `11863` | `/api/social/oa/convertid`                  |
|     `11864` | `/api/social/profile/extra`                 |
|     `11865` | `/api/social/profile/mode`                  |
|     `12012` | `/api/social/profile/getrank`               |
|     `12030` | `/api/social/group/members`                 |
|     `12053` | `/api/gid/encrypt`                          |
|     `12054` | `/api/gid/decrypt`                          |
|     `12072` | `/api/social/friend/active-pcweb`           |
|     `12074` | `/api/social/friend/get-bizacc`             |
|     `12075` | `/api/social/profile/update`                |
|     `12090` | `/api/social/profile/lastOnline`            |
|     `12130` | `/api/social/profile/biz-register-trial`    |
|     `12131` | `/api/social/profile/biz-off-remind`        |
|     `12134` | `/api/social/friend/getminiprofiles`        |
|     `12135` | `/api/social/profile/changefgtobg`          |
|     `12150` | `/api/social/profile/verification/status`   |
|     `12151` | `/api/social/ekyc/push-oa`                  |
|     `12152` | `/api/social/profile/biz-register-trial-v2` |
|     `12153` | `/api/social/profile/avatar-url`            |
|     `12193` | `/api/enterprise/profiles`                  |
|     `12390` | `/api/znoise`                               |
|     `12428` | `/api/social/friend/phonebook/v2`           |
|     `12451` | `/api/social/avatar-list`                   |
|     `12452` | `/api/social/del-avatars`                   |
|     `12453` | `/api/social/reuse-avatar`                  |
|     `12681` | `/api/social/oa/block`                      |
|     `12682` | `/api/social/oa/unblock`                    |
|     `15295` | `/api/report/abuse-v2`                      |
|     `31582` | `/api/social/profile/reportabuse`           |

### Friend — 24 endpoints

Friend roster management, requests, blocking, and phone lookup.

| `commandId` | Endpoint path                            |
| ----------: | :--------------------------------------- |
|     `10004` | `/api/friend/search/by-user-name`        |
|     `11420` | `/api/friend/profile/get`                |
|     `11421` | `/api/friend/closefr/update`             |
|     `11422` | `/api/friend/block`                      |
|     `11423` | `/api/friend/remove`                     |
|     `11424` | `/api/friend/sendreq`                    |
|     `11427` | `/api/friend/accept`                     |
|     `11428` | `/api/friend/reject`                     |
|     `11429` | `/api/friend/blocklistv2`                |
|     `11430` | `/api/friend/reqstatus`                  |
|     `11432` | `/api/friend/recommends/remove`          |
|     `11433` | `/api/friend/unblock`                    |
|     `11437` | `/api/friend/recommendsv2/list`          |
|     `11438` | `/api/friend/recommendsv2/remove`        |
|     `11439` | `/api/friend/group/related`              |
|     `11440` | `/api/friend/profile/multiget`           |
|     `11441` | `/api/friend/undo`                       |
|     `11442` | `/api/friend/context/multiget`           |
|     `12128` | `/api/friend/mget-qr`                    |
|     `12203` | `/api/friend/requested/list`             |
|     `12204` | `/api/friend/feed/block`                 |
|     `12230` | `/api/friend/last-read-contact-tab`      |
|     `12231` | `/api/friend/read-contact-tab`           |
|     `12232` | `/api/friend/recommendsv2/read-requests` |

### Alias — 4 endpoints

Personal contact aliases (nicknames) for friends.

| `commandId` | Endpoint path        |
| ----------: | :------------------- |
|     `12200` | `/api/alias/list`    |
|     `12201` | `/api/alias/update`  |
|     `12202` | `/api/alias/remove`  |
|     `12205` | `/api/alias/list/v2` |

### FriendBoard — 4 endpoints

Per-friend notes and personal todos.

| `commandId` | Endpoint path                  |
| ----------: | :----------------------------- |
|     `12065` | `/api/friendboard/list`        |
|     `12067` | `/api/friendboard/create`      |
|     `12068` | `/api/friendboard/reorder`     |
|     `12069` | `/api/friendboard/multi_unpin` |

### FriendLan — 5 endpoints

LAN discovery peers and same-network transfer.

| `commandId` | Endpoint path       |
| ----------: | :------------------ |
|     `12260` | `/api/lan/friends`  |
|     `12261` | `/api/lan/samemacs` |
|     `12262` | `/api/lan/leave`    |
|     `12263` | `/api/lan/submit`   |
|     `12264` | `/api/lan/status`   |

### Conversation — 17 endpoints

Conversation list state: unread marks, pins, hidden, archived, labels.

| `commandId` | Endpoint path                        |
| ----------: | :----------------------------------- |
|     `10048` | `/api/hiddenconvers/get-all`         |
|     `10049` | `/api/hiddenconvers/add-remove`      |
|     `10050` | `/api/hiddenconvers/update-pin`      |
|     `10051` | `/api/hiddenconvers/reset`           |
|     `10053` | `/api/preloadconvers/get-last-msgs`  |
|     `11233` | `/api/suggestconvers/list`           |
|     `12011` | `/api/conv/getUnreadMark`            |
|     `12013` | `/api/conv/addUnreadMark`            |
|     `12014` | `/api/conv/removeUnreadMark`         |
|     `12022` | `/api/conv/autodelete/getConvers`    |
|     `12023` | `/api/conv/autodelete/updateConvers` |
|     `12076` | `/api/archivedchat/list`             |
|     `12077` | `/api/archivedchat/update`           |
|     `12120` | `/api/pinconvers/list`               |
|     `12121` | `/api/pinconvers/update`             |
|     `12122` | `/api/pinconvers/updatev2`           |
|     `12300` | `/api/conv/cm/grOfl`                 |

### Chat — 18 endpoints

1-1 messaging: send, quote, forward, recall, typing, seen, stickers, reactions.

| `commandId` | Endpoint path                       |
| ----------: | :---------------------------------- |
|     `11144` | `/api/message/typing`               |
|     `11150` | `/api/message/seen`                 |
|     `11151` | `/api/message/sms`                  |
|     `11153` | `/api/message/delivered`            |
|     `11154` | `/api/message/sticker`              |
|     `11281` | `/api/message/undo`                 |
|     `11286` | `/api/message/link`                 |
|     `11770` | `/keepalive`                        |
|     `11771` | `/api/message/quote`                |
|     `11774` | `/api/message/contact`              |
|     `11778` | `/api/message/deleteconver`         |
|     `11779` | `/api/message/delete`               |
|     `12009` | `/api/preloadconvers/get-last-seen` |
|     `12016` | `/api/message/getStatusMsg`         |
|     `12114` | `/api/message/fetchImportant`       |
|     `12115` | `/api/message/multi_undo`           |
|     `12117` | `/api/message/deliveredv2`          |
|     `12118` | `/api/message/seenv2`               |

### File — 43 endpoints

File, photo, voice, and video upload and sharing.

| `commandId` | Endpoint path                             |
| ----------: | :---------------------------------------- |
|     `11145` | `/api/message/sharefile`                  |
|     `11146` | `/api/message/sharefile_full`             |
|     `11148` | `/api/message/voicemp3`                   |
|     `11152` | `/api/message/photo`                      |
|     `11164` | `/api/group/sendpt`                       |
|     `11169` | `/api/group/sendmp3`                      |
|     `11190` | `/api/group/sharefile`                    |
|     `11191` | `/api/group/sharefile_full`               |
|     `11194` | `/api/group/gif`                          |
|     `11195` | `/api/group/upavatar`                     |
|     `11199` | `/api/message/forward`                    |
|     `11285` | `/api/message/parselink`                  |
|     `11292` | `/api/message/gif`                        |
|     `11293` | `/api/message/upthumb`                    |
|     `11772` | `/api/message/photo_original/upload`      |
|     `11773` | `/api/message/photo_original/send`        |
|     `11775` | `/api/message/photo_url`                  |
|     `11776` | `/api/message/asyncfile/upload`           |
|     `11777` | `/api/message/asyncfile/msg`              |
|     `11818` | `/api/group/forward`                      |
|     `11819` | `/api/profile/upavatar`                   |
|     `11820` | `/api/group/photo_original/upload`        |
|     `11826` | `/api/group/photo_original/send`          |
|     `11830` | `/api/group/photo_url`                    |
|     `12000` | `/api/message/pull_mobile_msg`            |
|     `12003` | `/api/message/delete_snapshot_mobile_msg` |
|     `12036` | `/api/product/upload/photo`               |
|     `12058` | `/api/message/video/file/upload`          |
|     `12059` | `/api/message/video/thumb/upload`         |
|     `12060` | `/api/message/voice/upload`               |
|     `12061` | `/api/group/video/file/upload`            |
|     `12062` | `/api/group/video/thumb/upload`           |
|     `12063` | `/api/group/voice/upload`                 |
|     `12094` | `/api/message/renewlink`                  |
|     `12096` | `/api/message/get_backupmsginfo`          |
|     `12400` | `/api/message/scanurl`                    |
|     `12412` | `/api/message/get_crossdb`                |
|     `12440` | `/api/message/mforward`                   |
|     `12442` | `/api/group/mforward`                     |
|     `12700` | `/api/message/cancel_pull_mobile_msg`     |
|     `12888` | `/api/transfer-sync-v2/request-sync`      |
|     `13000` | `/api/group/asyncfile/upload`             |
|     `13001` | `/api/group/asyncfile/msg`                |

### Photo — 2 endpoints

Photo sharing endpoints.

| `commandId` | Endpoint path               |
| ----------: | :-------------------------- |
|     `12651` | `/api/message/upload/photo` |
|     `12652` | `/api/group/upload/photo`   |

### PhotoOriginal — 2 endpoints

Original-quality photo upload and URL resolution.

| `commandId` | Endpoint path                      |
| ----------: | :--------------------------------- |
|     `12671` | `/api/message/zcloud-upload/photo` |
|     `12672` | `/api/group/zcloud-upload/photo`   |

### Sticker — 24 endpoints

Sticker store catalog, category listing, and keyword search.

| `commandId` | Endpoint path                                  |
| ----------: | :--------------------------------------------- |
|     `11155` | `/api/message/sticker/category/list`           |
|     `11156` | `/api/message/sticker/category/detail`         |
|     `11279` | `/api/message/sticker/sticker_detail`          |
|     `11284` | `/api/message/sticker/category/sticker_detail` |
|     `11294` | `/api/message/giphy/cates`                     |
|     `11295` | `/api/message/giphy/gifs`                      |
|     `11296` | `/api/message/giphy/trending`                  |
|     `11297` | `/api/message/giphy/search`                    |
|     `11298` | `/api/message/giphy/dicts`                     |
|     `11299` | `/api/message/giphy/gifsbydict`                |
|     `11740` | `/api/message/sticker/suggest/keywords`        |
|     `11741` | `/api/message/sticker/suggest/stickers`        |
|     `11742` | `/api/message/effects`                         |
|     `11743` | `/api/message/effect/get`                      |
|     `11745` | `/api/message/sticker/personalized/list`       |
|     `11746` | `/api/message/sticker/personalized/update`     |
|     `11747` | `/api/message/sticker/search`                  |
|     `11748` | `/api/message/sticker/recommended`             |
|     `11749` | `/api/message/guggy/default`                   |
|     `11750` | `/api/message/guggy/search`                    |
|     `11751` | `/api/message/sticker/suggestion`              |
|     `12015` | `/api/message/sticker/tenor/mapping`           |
|     `12020` | `/api/message/sticker/category/list/v2`        |
|     `12190` | `/api/message/sticker/ai/list`                 |

### EmojiStatus — 2 endpoints

Emoji status set/clear operations.

| `commandId` | Endpoint path                          |
| ----------: | :------------------------------------- |
|     `16300` | `/api/v1/emoji-status/resource-config` |
|     `16301` | `/api/v1/emoji-status/friends`         |

### Group — 57 endpoints

Group and community management: members, admins, invites, history, settings.

| `commandId` | Endpoint path                    |
| ----------: | :------------------------------- |
|     `10063` | `/api/group/change-owner`        |
|     `10064` | `/api/group/pending-mems/list`   |
|     `10065` | `/api/group/pending-mems/review` |
|     `11161` | `/api/group/getlg/v3`            |
|     `11162` | `/api/group/getgi/v2`            |
|     `11163` | `/api/group/sendmsg`             |
|     `11165` | `/api/group/sticker`             |
|     `11166` | `/api/group/delivered`           |
|     `11167` | `/api/group/seen`                |
|     `11185` | `/api/group/create`              |
|     `11186` | `/api/group/invite`              |
|     `11187` | `/api/group/kickout`             |
|     `11188` | `/api/group/updateinfo`          |
|     `11189` | `/api/group/leave`               |
|     `11192` | `/api/group/undomsg`             |
|     `11193` | `/api/group/sendlink`            |
|     `11196` | `/api/group/typing`              |
|     `11197` | `/api/group/quote`               |
|     `11198` | `/api/group/mention`             |
|     `11240` | `/api/group/history`             |
|     `11811` | `/api/group/blockedmems/list`    |
|     `11812` | `/api/group/blockedmems/add`     |
|     `11813` | `/api/group/blockedmems/remove`  |
|     `11814` | `/api/group/admins/add`          |
|     `11815` | `/api/group/admins/remove`       |
|     `11816` | `/api/group/setting/update`      |
|     `11821` | `/api/group/link/detail`         |
|     `11822` | `/api/group/link/new`            |
|     `11823` | `/api/group/link/disable`        |
|     `11824` | `/api/group/link/ginfo`          |
|     `11825` | `/api/group/link/join`           |
|     `11827` | `/api/group/contact`             |
|     `11829` | `/api/group/topic/remove`        |
|     `11832` | `/api/group/disperse`            |
|     `11834` | `/api/group/deletemsg`           |
|     `11835` | `/api/group/deleteconver`        |
|     `12017` | `/api/group/getStatusMsg`        |
|     `12027` | `/api/group/getlg/v4`            |
|     `12028` | `/api/group/getmg-v2`            |
|     `12116` | `/api/group/multi_undomsg`       |
|     `12119` | `/api/group/deliveredv2`         |
|     `12124` | `/api/group/seenv2`              |
|     `12146` | `/api/group/getlg/e2ee`          |
|     `12170` | `/api/group/inv-box/list`        |
|     `12171` | `/api/group/inv-box/mdel-inv`    |
|     `12172` | `/api/group/inv-box/join`        |
|     `12173` | `/api/group/inv-box/inv-info`    |
|     `12180` | `/api/group/upgrade/community`   |
|     `12181` | `/api/group/quota/community`     |
|     `12182` | `/api/group/quota/members-comm`  |
|     `12407` | `/api/group/analyse`             |
|     `12443` | `/api/group/create/v2`           |
|     `12444` | `/api/group/invite/v2`           |
|     `12604` | `/api/group/getmg`               |
|     `12605` | `/api/group/invite/multi`        |
|     `12606` | `/api/group/kickout/multi`       |
|     `12607` | `/api/group/userctx/multiget`    |

### GroupBoard — 21 endpoints

Group topic boards, pinned notices, reminders, and polls.

| `commandId` | Endpoint path                          |
| ----------: | :------------------------------------- |
|     `12001` | `/api/board/pin/list`                  |
|     `12002` | `/api/board/pin/update`                |
|     `12004` | `/api/board/pinv2`                     |
|     `12005` | `/api/board/unpinv2`                   |
|     `12007` | `/api/board/topic/createv2`            |
|     `12008` | `/api/board/topic/updatev2`            |
|     `12010` | `/api/board/multi_unpin`               |
|     `12086` | `/api/board/topic/listResponseEvent`   |
|     `12087` | `/api/board/topic/updateEventResponse` |
|     `12088` | `/api/board/topic/getReminder`         |
|     `12140` | `/api/board/list`                      |
|     `12141` | `/api/board/topic/create`              |
|     `12142` | `/api/board/topic/update`              |
|     `12143` | `/api/board/topic/remove`              |
|     `12144` | `/api/board/pin`                       |
|     `12145` | `/api/board/unpin`                     |
|     `12425` | `/api/board/listReminder`              |
|     `12429` | `/api/board/oneone/create`             |
|     `12430` | `/api/board/oneone/update`             |
|     `12431` | `/api/board/oneone/remove`             |
|     `12432` | `/api/board/oneone/list`               |

### GroupCloud — 6 endpoints

Group cloud message history retrieval.

| `commandId` | Endpoint path         |
| ----------: | :-------------------- |
|     `12503` | `/api/cm/mget`        |
|     `12504` | `/api/cm/getpath`     |
|     `12506` | `/api/cm/getrecentv2` |
|     `12507` | `/api/cm/getoldv2`    |
|     `12508` | `/api/cm/rgetv2`      |
|     `12509` | `/api/cm/pc/dl`       |

### GroupPoll — 6 endpoints

Group polls: create, detail, vote, share, end.

| `commandId` | Endpoint path          |
| ----------: | :--------------------- |
|     `12080` | `/api/poll/create`     |
|     `12081` | `/api/poll/detail`     |
|     `12083` | `/api/poll/option/add` |
|     `12084` | `/api/poll/vote`       |
|     `12085` | `/api/poll/share`      |
|     `12089` | `/api/poll/end`        |

### Board — 9 endpoints

Personal note boards and todo lists.

| `commandId` | Endpoint path                      |
| ----------: | :--------------------------------- |
|     `12413` | `/api/board/personal/todo/create`  |
|     `12414` | `/api/board/personal/todo/update`  |
|     `12415` | `/api/board/personal/delete`       |
|     `12416` | `/api/board/personal/list`         |
|     `12417` | `/api/board/personal/get`          |
|     `12418` | `/api/board/personal/todo/status`  |
|     `12426` | `/api/board/personal/todo/ding`    |
|     `12427` | `/api/board/personal/todo/dingack` |
|     `12603` | `/api/board/personal/todo/verify`  |

### Reaction — 7 endpoints

Message reactions: add, remove, delivered/seen receipts. Full wire payload specification, `react_list` structure, and `msgType` table → [Messaging & Social](messaging-and-social.md).

| `commandId` | Endpoint path                  |
| ----------: | :----------------------------- |
|     `12410` | `/api/message/reaction`        |
|     `12411` | `/api/group/reaction`          |
|     `12423` | `/api/message/react_delivered` |
|     `12424` | `/api/group/react_delivered`   |
|     `12448` | `/api/message/react_seen`      |
|     `12449` | `/api/group/react_seen`        |
|     `12450` | `/api/react/gLastSn`           |

### MediaStore — 3 endpoints

Media store listing, removal, and preview.

| `commandId` | Endpoint path             |
| ----------: | :------------------------ |
|     `11841` | `/api/mediastore/list`    |
|     `11842` | `/api/mediastore/remove`  |
|     `11843` | `/api/mediastore/preview` |

### MediaStoreSend2Me — 3 endpoints

Send-to-self media store operations.

| `commandId` | Endpoint path               |
| ----------: | :-------------------------- |
|     `12220` | `/api/media/oneone/list`    |
|     `12221` | `/api/media/oneone/preview` |
|     `12222` | `/api/media/oneone/remove`  |

### Catalog — 11 endpoints

Business catalog and product listings.

| `commandId` | Endpoint path                       |
| ----------: | :---------------------------------- |
|     `12031` | `/api/prodcatalog/catalog/register` |
|     `12038` | `/api/prodcatalog/catalog/list`     |
|     `12039` | `/api/prodcatalog/product/list`     |
|     `12040` | `/api/prodcatalog/product/create`   |
|     `12041` | `/api/prodcatalog/product/update`   |
|     `12042` | `/api/prodcatalog/product/delete`   |
|     `12057` | `/api/prodcatalog/product/view`     |
|     `12073` | `/api/prodcatalog/catalog/create`   |
|     `12078` | `/api/prodcatalog/catalog/update`   |
|     `12079` | `/api/prodcatalog/catalog/delete`   |
|     `12127` | `/api/prodcatalog/product/mdelete`  |

### VoiceCall — 29 endpoints

1-1 and group VoIP call signalling and session control.

| `commandId` | Endpoint path                       |
| ----------: | :---------------------------------- |
|     `11300` | `/api/voicecall/requestcall`        |
|     `11301` | `/api/voicecall/request`            |
|     `11302` | `/api/voicecall/ringring`           |
|     `11303` | `/api/voicecall/answer`             |
|     `11304` | `/api/voicecall/answerack`          |
|     `11305` | `/api/voicecall/cancel`             |
|     `11306` | `/api/voicecall/endcall`            |
|     `11307` | `/api/voicecall/holdreq`            |
|     `11308` | `/api/voicecall/holdresp`           |
|     `11309` | `/api/voicecall/unholdreq`          |
|     `11310` | `/api/voicecall/unholdresp`         |
|     `11311` | `/api/voicecall/logendcall`         |
|     `12006` | `/api/voicecall/conf`               |
|     `12043` | `/api/voicecall/group/join`         |
|     `12044` | `/api/voicecall/group/sharescreen`  |
|     `12056` | `/api/voicecall/requestaudio2video` |
|     `12064` | `/api/voicecall/requestsharescreen` |
|     `12097` | `/api/voicecall/group/ping`         |
|     `12098` | `/api/voicecall/group/broadcast`    |
|     `12433` | `/api/voicecall/group/requestcall`  |
|     `12434` | `/api/voicecall/group/request`      |
|     `12435` | `/api/voicecall/group/adduser`      |
|     `12436` | `/api/voicecall/group/answer`       |
|     `12437` | `/api/voicecall/group/cancel`       |
|     `12438` | `/api/voicecall/group/endcall`      |
|     `12439` | `/api/voicecall/group/ringring`     |
|     `12445` | `/api/voicecall/group/state`        |
|     `12446` | `/api/voicecall/group/finish`       |
|     `12447` | `/api/voicecall/group/notify`       |

### QuickMessage — 4 endpoints

Saved quick-message templates.

| `commandId` | Endpoint path              |
| ----------: | :------------------------- |
|     `12025` | `/api/quickmessage/list`   |
|     `12026` | `/api/quickmessage/update` |
|     `12029` | `/api/quickmessage/create` |
|     `12032` | `/api/quickmessage/delete` |

### AutoReply — 4 endpoints

Autoreply rules for incoming messages.

| `commandId` | Endpoint path           |
| ----------: | :---------------------- |
|     `12048` | `/api/autoreply/list`   |
|     `12049` | `/api/autoreply/create` |
|     `12050` | `/api/autoreply/update` |
|     `12051` | `/api/autoreply/delete` |

### RecentSearch — 2 endpoints

Recent search history entries.

| `commandId` | Endpoint path              |
| ----------: | :------------------------- |
|     `12125` | `/api/recentsearch/list`   |
|     `12126` | `/api/recentsearch/update` |

### Label — 2 endpoints

Conversation labels.

| `commandId` | Endpoint path           |
| ----------: | :---------------------- |
|     `12160` | `/api/convlabel/update` |
|     `12161` | `/api/convlabel/get`    |

### ZInstantMsg — 6 endpoints

Zalo instant message auxiliary endpoints.

| `commandId` | Endpoint path          |
| ----------: | :--------------------- |
|     `15220` | `/api/transfer/card`   |
|     `15298` | `/api/transfer/list`   |
|     `15306` | `/api/transfer/create` |
|     `15307` | `/api/transfer/update` |
|     `15308` | `/api/transfer/delete` |
|     `15309` | `/api/transfer/conf`   |

### ChatE2ee — 15 endpoints

1-1 end-to-end encrypted messaging (Signal protocol).

| `commandId` | Endpoint path                       |
| ----------: | :---------------------------------- |
|     `16000` | `/api/e2ee/pc/message/sms`          |
|     `16001` | `/api/e2ee/pc/message/sticker`      |
|     `16002` | `/api/e2ee/pc/message/link`         |
|     `16003` | `/api/e2ee/pc/message/quote`        |
|     `16004` | `/api/e2ee/pc/message/photo`        |
|     `16005` | `/api/e2ee/pc/message/file`         |
|     `16006` | `/api/e2ee/pc/message/contact`      |
|     `16007` | `/api/e2ee/pc/message/undo`         |
|     `16008` | `/api/e2ee/pc/message/multi_undo`   |
|     `16009` | `/api/e2ee/pc/message/delete`       |
|     `16010` | `/api/e2ee/pc/message/deleteconver` |
|     `16011` | `/api/e2ee/pc/message/gif`          |
|     `16012` | `/api/e2ee/pc/message/forward`      |
|     `16200` | `/api/e2ee/pc/t/message/delivered`  |
|     `16201` | `/api/e2ee/pc/t/message/seen`       |

### ChatE2eeGroup — 16 endpoints

Group end-to-end encrypted messaging (Signal protocol).

| `commandId` | Endpoint path                     |
| ----------: | :-------------------------------- |
|     `16100` | `/api/e2ee/pc/group/sms`          |
|     `16101` | `/api/e2ee/pc/group/sticker`      |
|     `16102` | `/api/e2ee/pc/group/link`         |
|     `16103` | `/api/e2ee/pc/group/quote`        |
|     `16104` | `/api/e2ee/pc/group/photo`        |
|     `16105` | `/api/e2ee/pc/group/file`         |
|     `16106` | `/api/e2ee/pc/group/contact`      |
|     `16107` | `/api/e2ee/pc/group/undoMsg`      |
|     `16108` | `/api/e2ee/pc/group/multiUndoMsg` |
|     `16109` | `/api/e2ee/pc/group/deleteMsg`    |
|     `16110` | `/api/e2ee/pc/group/deleteConv`   |
|     `16111` | `/api/e2ee/pc/group/mention`      |
|     `16112` | `/api/e2ee/pc/group/forward`      |
|     `16113` | `/api/e2ee/pc/group/gif`          |
|     `16203` | `/api/e2ee/pc/t/group/delivered`  |
|     `16204` | `/api/e2ee/pc/t/group/seen`       |

### AiFeatures — 6 endpoints

AI-assisted features such as translation.

| `commandId` | Endpoint path                          |
| ----------: | :------------------------------------- |
|     `13394` | `/api/aifeatures/voice2text`           |
|     `13395` | `/api/aifeatures/translate/v1/setting` |
|     `13396` | `/api/aifeatures/translate/v1/setting` |
|     `13397` | `/api/aifeatures/translate/v1/manual`  |
|     `13398` | `/api/aifeatures/translate/v1/auto`    |
|     `13399` | `/api/aifeatures/translate/v1/suggest` |

### BackupPcMobile — 1 endpoints

PC-to-mobile message backup.

| `commandId` | Endpoint path             |
| ----------: | :------------------------ |
|     `13538` | `/api/backuppc2mb/upload` |

### Banner — 1 endpoints

In-app banner content.

| `commandId` | Endpoint path         |
| ----------: | :-------------------- |
|     `16181` | `/api/banner/v1/info` |

### SyncAction — 1 endpoints

Cross-device sync actions.

| `commandId` | Endpoint path            |
| ----------: | :----------------------- |
|     `16213` | `/api/sync_action/media` |

### FallbackLp — 1 endpoints

Long-polling fallback transport.

| `commandId` | Endpoint path |
| ----------: | :------------ |
|     `16228` | `/api/flp/sn` |

---

---

## 4. Typed Wire Structs & Companion Specs [O]

| Area                                                                                                  | Location                                                                                                                                                                                  |
| :---------------------------------------------------------------------------------------------------- | :---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Authentication, `ParamCipher`, Trusted Device                                                         | `re-notes/specs/auth-and-session.md`                                                                                                                                                      |
| WebSocket frames, `lp_chat` & WS command registry                                                     | `re-notes/specs/realtime-and-polling.md`                                                                                                                                                  |
| Chat, Pins, Reactions & Identity Reconciliation                                                       | `re-notes/specs/messaging-and-social.md`                                                                                                                                                  |
| Sync V1 (`ZDB4.0` / `BinNet`), Sync V2 & Signal E2EE                                                  | `re-notes/specs/sync-and-e2ee.md`                                                                                                                                                         |
| VoIP Signaling, ZRTC UDP & Audio/Video                                                                | `re-notes/specs/calls-and-zrtc.md`                                                                                                                                                        |
| Shared Envelopes (`ZaloWireEnvelope`, `SendMessageReceipt`, `ActionAck`)                              | `crates/alolite-core/src/protocol/wire.rs`                                                                                                                                                |
| Social & Messaging Wire Entities (`ChatMessage`, `Thread`, `LastOnlineWireData`, `PhoneLookupResult`) | `crates/alolite-core/src/protocol/social/friends/mod.rs`, `crates/alolite-core/src/protocol/messaging/threads/entity.rs`, `crates/alolite-core/src/protocol/messaging/threads/message.rs` |

---

## 5. Open Questions [U]

- Exact `signkey` field sets for rarely invoked endpoints inside `Group` (`57`) and `File` (`43`) families remain to be captured when each endpoint is implemented.
