---
title: "Preserve Recalled Messages Locally"
docType: "feature-workflow"
status: "approved"
date: 2026-12-06
author: "ngxccc"
version: "1.0.0"
---

# Preserve recalled messages locally

Specification for GitHub Issue [#161](https://github.com/ngxccc/alolite/issues/161): opt-in local preservation of recalled messages in `MessageStore` (`PRAGMA user_version = 8`) with a subtle `"Đã thu hồi"` indicator in `AloLite` Desktop UI.

## Overview & Context

### Problem statement

When a participant recalls a message, `AloLite` currently processes recall through two asymmetric paths that either destroy previously received content or drop recall state:

1. **Outbound self-recall (`CoreEngine::recall_message`).** Emits `CoreEvent::MessageRecalled` to `apps/desktop` (which mutates in-memory Zustand state) without updating SQLite or `threads_cache.json`. Restarting `AloLite` before a server sync restores the message as un-recalled.
2. **Inbound wire recall (`chat.undo` / `msgType: 31`).** `ChatMessage::reconcile_incoming` overwrites `text`, clears media metadata, overwrites `kind` with `MessageKind::Recall`, and overwrites `ts` with the recall packet's timestamp. Meanwhile, `MessageUpsertStmts::upsert` only runs `UPDATE_MESSAGE_SQL` when `!msg.raw_json.is_empty()` (silently dropping plain-text recalls on conflict), `merge_thread_updates_in_memory` skips existing message IDs in `threads_cache.json`, and frontend `mergeMessages` blindly overwrites `prev` with the incoming stub.
3. **Coupled recall detection.** `isRecalledMessage` checks only `msg.text.trim() === "[Tin nhắn đã thu hồi]"`, while notification and admin-delete guards check only `kind == MessageKind::Recall`.

### Goals

- Add opt-in `preserve_recalled_messages: bool` (default `false`) to `AppSettings` and expose it in the `Cài đặt tin nhắn` (`messages-tab.tsx`) settings tab.
- Migrate `MessageStore` atomically from schema `v7` to `v8`, adding `is_recalled INTEGER NOT NULL DEFAULT 0` to `messages` and backfilling legacy recalled stubs.
- Introduce `RecallPolicy` (`Overwrite` vs `Preserve`) across `protocol/messaging`, `storage/`, `CoreEngine`, and frontend domain helpers while preserving `INV-5`.
- Render preserved recalled messages with their original content and a subtle `"Đã thu hồi"` badge (`lucide-react` icon, Zinc tokens) while disabling invalid server actions (Reactions, Recall, Group Admin Delete, Reply, Forward) and adding a local Copy action.
- Enforce zero side-channel leakage when `preserve_recalled_messages = false` across UI bubbles, FTS5 search, MCP `zalo_search_messages`, InfoDrawer shared media, and desktop notifications.

### Non-goals

- Recovering messages that were recalled before `AloLite` ever received them (server-only recall stubs continue rendering `"Tin nhắn đã được thu hồi"`).
- Destructively purging previously preserved rows when the user toggles `preserve_recalled_messages` from `true` back to `false` (toggling off masks UI and filters FTS5/MCP/InfoDrawer reversibly).

## Architecture

Persistence stays inside `crates/alolite-core/src/storage/` (`INV-5`), while `crates/alolite-core/src/protocol/` defines the pure `RecallPolicy` value type without importing `AppSettings` or `rusqlite`.

### Schema migration (`PRAGMA user_version = 8`)

`MIGRATION_V8` runs atomically inside `BEGIN IMMEDIATE` in `crates/alolite-core/src/storage/migrations.rs`:

```sql
ALTER TABLE messages ADD COLUMN is_recalled INTEGER NOT NULL DEFAULT 0;
UPDATE messages
SET is_recalled = 1
WHERE text = '[Tin nhắn đã thu hồi]'
   OR msg_type IN ('chat.undo', 'undo', '31');
```

- Adding `is_recalled` with a constant default is an O(1) metadata-only `ALTER TABLE` in SQLite.
- The backfill does not touch `text_folded` or `sender_name_folded`, so `messages_au` FTS5 triggers do not fire.
- No extra index is added on `is_recalled` (YAGNI; hot paths already use `PRIMARY KEY (msg_id)`, `idx_messages_thread_ts_id`, and `messages_fts`).

### Policy semantics (locked decisions)

| Dimension                                       | Decision                                                                                                                                                                                                                                                                                    |
| :---------------------------------------------- | :------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| **Toggle `true -> false`**                      | Mask preserved recalled messages in UI as `"Tin nhắn đã được thu hồi"` and exclude `is_recalled = 1` from FTS5 search, MCP `zalo_search_messages`, and InfoDrawer shared media; do not destructively purge SQLite rows on toggle. Future recalls while `false` overwrite content in SQLite. |
| **FTS5 / MCP / InfoDrawer when `true`**         | Include `is_recalled = 1` rows in FTS5 and MCP search (exposing `is_recalled: true` on `StoredMessage`); always exclude `is_recalled = 1` from InfoDrawer `extractThreadSharedMedia` to avoid broken revoked CDN thumbnails.                                                                |
| **Sidebar preview**                             | Show `"[Đã thu hồi] <original text>"` when `preserve_recalled_messages = true` and original content exists; otherwise show `"Tin nhắn đã được thu hồi"`. Rebuild `thread.preview` on both local self-recall and inbound WS/polling recall.                                                  |
| **Context menu on preserved recalled messages** | Keep `Sao chép` (Copy, newly added), `Gắn sao` (local-only Star), and `Xóa chỉ ở phía tôi` (Delete for me, real SQLite `DELETE`). Disable Reactions, Recall, Group Admin Delete, Reply, and Forward.                                                                                        |

## Core Invariants

- **INV-R1 (Monotonic recall flag).** Once `is_recalled = 1` for a `msg_id`, no subsequent polling batch, history fetch, cache merge, or upsert may reset `is_recalled` back to `0`.
- **INV-R2 (Timestamp and kind stability).** Reconciling a `chat.undo` into an existing message with `ts > 0` never overwrites `ts`/`time` with the recall packet's timestamp, and under `RecallPolicy::Preserve` retains original `kind`, `text`, and media metadata.
- **INV-R3 (No side-channel leakage).** When `preserve_recalled_messages = false`, no recalled original text or media surfaces in chat bubbles, FTS5 search, MCP `zalo_search_messages`, InfoDrawer shared media, or desktop notifications.
- **INV-R4 (Recall guard completeness).** All recall guards (`is_notifiable_message`, `build_delete_message_payload`, `Thread::can_admin_delete_message_at`, TS `canAdminDeleteMessage`) check `is_recalled || kind == Recall`.

## Quality Control Gates

- **QC-1 (Default overwrite mode).** `AppSettings::default().preserve_recalled_messages == false`; both inbound `chat.undo` and outbound `mark_message_recalled` with `RecallPolicy::Overwrite` replace original text with `"[Tin nhắn đã thu hồi]"`, clear media metadata, and set `is_recalled = 1` (including for plain-text rows with empty `raw_json`).
- **QC-2 (Preserved mode — inbound and outbound).** Under `RecallPolicy::Preserve`, both inbound `chat.undo` and outbound `mark_message_recalled` retain original text, `kind`, `ts`, and media metadata while setting `is_recalled = 1`.
- **QC-3 (Re-sync idempotency — INV-4, INV-R1, INV-R2).** Re-delivering `chat.undo` via Rust `reconcile_incoming`, SQLite `MessageUpsertStmts`, `threads_cache.json`, or TS `mergeMessages` never clobbers preserved content or original timestamp and never resets `is_recalled`.
- **QC-4 (Migration & side-channel gating — INV-R3).** `v7 -> v8` migrates cleanly, backfills legacy stubs, and rejects `v9+`; `search_messages` excludes `is_recalled = 1` when `include_recalled = false` and returns `is_recalled = true` when `include_recalled = true`; `extractThreadSharedMedia` excludes recalled messages.
- **QC-5 (Guards & IPC parity — INV-R4).** Preserved recalled messages with non-`Recall` kinds are rejected by `is_notifiable_message`, `can_admin_delete_message_at`, `build_delete_message_payload`, and TS `canAdminDeleteMessage`; `ipc_types_sync` and `bun run check:arch` pass.
