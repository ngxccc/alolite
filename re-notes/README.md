# `re-notes`: Clean-Room Protocol Specification Index

> **Purpose.** Specification store for clean-room protocol interoperability research. These notes record observed wire formats, cryptographic state machines, command routing catalogs, and protocol invariants. They are **not** product user documentation (`README.md`) and **not** issue tickets (`docs/standards/issue-tracker.md`).
>
> **Clean-Room Boundary (`docs/standards/compliance-and-ip.md`, `docs/LEGAL.md`).** Only wire schemas, command IDs, container layouts, mathematical state machines, and verified runtime invariants are permitted. Verbatim extracted JavaScript, C/C++ decompilations, proprietary binary blobs, bundle chunk hashes, secrets, and real user PII are prohibited and enforced by `bun run check:arch` (`re-notes-clean-room`).
>
> **Language.** English only (`AGENTS.md`), except verbatim quoted upstream wire strings where exact matching is required.

## Evidence Tags

| Tag     | Meaning                                                                  |
| :------ | :----------------------------------------------------------------------- |
| **[O]** | Observed directly from official protocol traffic or artifact inspection. |
| **[V]** | Cross-verified against a live session or differential clean-room tests.  |
| **[I]** | Inferred from surrounding wire structure; not directly observed.         |
| **[U]** | Unknown or unresolved; tracked under Open Questions.                     |

## Canonical Header (`re-notes/specs/*.md`)

Every domain specification under `re-notes/specs/` must begin with:

```markdown
# <Specification Title>

Domain: <domain-slug>
Last verified: YYYY-MM-DD
Status: <Ground-Truth Verified | Reference | Draft>
Evidence tags: **[O]** ..., **[V]** ...

> **Clean-Room Compliance Notice (`docs/standards/compliance-and-ip.md`):** ...
```

## Specification Catalog

| Spec                                                                             | Domain                        | Last verified | Status                | Scope                                                                                                                                                                                                      |
| :------------------------------------------------------------------------------- | :---------------------------- | :------------ | :-------------------- | :--------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Authentication & Session](specs/auth-and-session.md)                            | `auth-session`                | 2026-12-02    | Ground-Truth Verified | `ParamCipher v2`, `PasswordCipher`, `signkey`, QR1/QR2 (`chk_wait_scan`, `chk_wait_cfirm`), `getLoginInfo`, `me-v2`, cookie precedence, Trusted Device XEdDSA/Curve25519                                   |
| [Realtime & Polling](specs/realtime-and-polling.md)                              | `realtime-polling`            | 2026-12-02    | Ground-Truth Verified | `zpw_ws` binary framing, `AUTHEN` pull queues, WS `cmd` registry, `lp_chat` `queueStatus` keys `1..16`, monotonic cursor invariants                                                                        |
| [Messaging & Social](specs/messaging-and-social.md)                              | `messaging-social`            | 2026-12-02    | Ground-Truth Verified | Bootstrap vs cloud history boundaries, core chat/group/pin schemas, reaction wire tokens & hashing, exact message identity, mobile Feed & Video split                                                      |
| [Sync & E2EE](specs/sync-and-e2ee.md)                                            | `sync-e2ee`                   | 2026-12-02    | Ground-Truth Verified | Sync V1 (RSA-2048, `ZDB4.0`, `ChatContent`, `BinNet` TLV), Sync V2 (`proto.Sync2.*` Protobuf, Zstd), PC-to-Mobile backup, multi-device Signal E2EE                                                         |
| [ZaloCall Media & IPC](specs/zalocall-architecture-and-media.md)                 | `zalocall-media`              | 2026-12-04    | Reference             | ZaloCall local IPC (`AES-128-CBC`), `zalocall_config.ini` schema, 1-1/group SFU/SVC state machines, SRTP profiles, adaptive bitrate ladder, platform capture matrix                                        |
| [Calls & ZRTC](specs/calls-and-zrtc.md)                                          | `calls-zrtc`                  | 2026-11-26    | Ground-Truth Verified | VoIP HTTP signaling (`401..416`), SRTP key derivation, ZRTP UDP framing, `REQ_FORWARD`, P2P (`0x7f`), network handover, Opus/NetEq/PulseAudio playout, video framing                                       |
| [ZaloCap & OCR](specs/zalocap-and-ocr.md)                                        | `zalocap-ocr`                 | 2026-12-04    | Reference             | ZaloCap `zalo:*`/`cap:*` JSON IPC, `R0..R4` region & `P0..P5` scroll state machines, annotation UX, Windows `ZOCRPIP1` pipe & macOS `libzocr_vision.dylib`                                                 |
| [Call Sync, Screen Share & Rich Cards](specs/call-sync-sharescreen-and-cards.md) | `call-sync-sharescreen-cards` | 2026-12-04    | Reference             | Multi-device call sync (`HandledElsewhere`), `12064`/`12044` screen-share & group SFU rules, bank/location/notice/OA rich card wire schemas                                                                |
| [Stickers, Delete & Tabs](specs/stickers-delete-and-tabs.md)                     | `stickers-delete-tabs`        | 2026-12-04    | Reference             | Animated sticker sprite-sheet metadata & frame stepping, delete-for-me / admin delete / `DeleteConversationAnchor`, Priority/Other/Archived tabs (`12076`/`12077`), unread-reaction jump (`12448`/`12449`) |
| [`.zl.zip` Backup Format](specs/zl-zip-backup-format.md)                         | `zl-zip-backup`               | 2026-12-04    | Reference             | `.zl.zip` AES-256-CBC encrypted TAR container (V1/V2), `loginInfo.dkey` key/IV derivation, `.zdb`/`.zb` NDJSON dumps, restore scope validation, V1/V2 media mapping                                        |
| [Polls & Group Board](specs/polls-and-group-board.md)                            | `polls-group-board`           | 2026-12-04    | Reference             | Zalo Polls (`12080..12089`), Group Board notes/reminders/pinned topics (`12001..12010`, `12140..12145`, `12429..12430`)                                                                                    |
| [Business, QuickMsg & Safety](specs/business-quickmsg-and-safety.md)             | `business-quickmsg-safety`    | 2026-12-04    | Reference             | Quick Messages CRUD (`12025..12032`), zBusiness/Product Catalog (`12031..12127`), Auto-Reply (`12048..12051`), `scanURL` (`12400`)                                                                         |
| [E2EE Attachments & Session](specs/e2ee-attachments-and-session.md)              | `e2ee-attachments-session`    | 2026-12-04    | Reference             | WS `E2EE_*` key-exchange/push signals (`514..552`), E2EE HTTP receipts/delete/undo (`16007..16204`), `e2esession=` cloud headers                                                                           |
| [Labels, Aliases & Privacy](specs/labels-aliases-and-privacy.md)                 | `labels-aliases-privacy`      | 2026-12-04    | Reference             | Conversation labels (`12160..12161`), contact aliases (`12200..12205`), hidden chats (`10048..10051`), account/privacy/2FA settings                                                                        |
| [Command Registry](specs/command-registry.md)                                    | `command-registry`            | 2026-12-02    | Ground-Truth Verified | Transport pipeline, error taxonomy, `zpw_service_map_v3` domains, 437-entry HTTP `commandId` table, WebSocket `cmd` catalog                                                                                |

## Source-of-Truth Rust Pointers

| Concern                                           | Authoritative Implementation                                                                     |
| :------------------------------------------------ | :----------------------------------------------------------------------------------------------- |
| Host resolution (`zpw_service_map_v3`, fallbacks) | `crates/alolite-core/src/protocol/endpoints.rs`                                                  |
| HTTP `commandId` lookup table                     | `crates/alolite-core/src/protocol/registry/http_table.rs`                                        |
| WebSocket `cmd` & close code constants            | `crates/alolite-core/src/protocol/registry/ws.rs`                                                |
| Shared JSON wire envelopes & coercion             | `crates/alolite-core/src/protocol/wire.rs`                                                       |
| ParamCipher v2 & AES/MD5 primitives               | `crates/alolite-core/src/protocol/param_cipher.rs`, `crates/alolite-core/src/protocol/crypto.rs` |
| Trusted Device XEdDSA & Protobuf codecs           | `crates/alolite-core/src/protocol/auth/trust/`                                                   |
| Sync V1/V2 parsers (`ZDB4.0`, `BinNet`, `Sync2`)  | `crates/alolite-core/src/protocol/sync/`                                                         |

> **Local Archive (`re-notes/local/`).** Unstructured working captures and historical dev notes are excluded from Git via `.gitignore` (`re-notes/local/`) and do not form part of the public clean-room specification set.
