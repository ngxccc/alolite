# Zalo PC `.zl.zip` Backup Container Format & Key Derivation

Domain: zl-zip-backup
Last verified: 2026-12-04
Status: Reference
Evidence tags: **[O]** Observed from Zalo PC `26.11.20` export/import pipeline, **[V]** Cross-verified against `crates/alolite-core/src/protocol/auth/login.rs`, **[I]** Inferred from surrounding container structure.

> **Clean-Room Compliance Notice (`docs/standards/compliance-and-ip.md`):** This specification documents the clean-room container layout, cryptographic key derivation inputs, restore scope validation rules, and media attachment path mapping for local Zalo PC `.zl.zip` backup archives (`#253`). No proprietary binaries, verbatim source extracts, bundle hashes, or user PII are included.

## 1. Container Format & Archive Versioning **[O]**

Despite the `.zl.zip` / `.zip` file extension, a Zalo PC local backup archive is **not** a PKZIP file. It is an **AES-256-CBC encrypted POSIX TAR stream** (produced by streaming directory packing directly through an AES-256-CBC cipher into disk):

| Archive Format   | File Extension | Default Naming Pattern          | Container Pipeline                                                  |
| :--------------- | :------------- | :------------------------------ | :------------------------------------------------------------------ |
| **V2 (current)** | `.zl.zip`      | `backup_zalo_DD_MM_YYYY.zl.zip` | `TAR(ZaloPC root, entries) -> AES-256-CBC (V2 key/IV) -> file`      |
| **V1 (legacy)**  | `.zip`         | `backup_zalo_DD_MM_YYYY.zip`    | `TAR(ZaloPC root, entries) -> AES-256-CBC (EVP_BytesToKey) -> file` |

- Export writes to a temporary `backup_zalo_DD_MM_YYYY.ztemp` file and atomically renames to `backup_zalo_DD_MM_YYYY.zl.zip` on close (prefixing `(1)_`, `(2)_`, ... on filename collision).
- Import detects V2 vs V1 strictly from the filename suffix (`.endsWith(".zl.zip")` -> V2; otherwise V1), streams `ReadStream -> Decipher -> TAR extract` into `<tempDir>/Zalo Temp/z_export_import_<uid>_temp`.

---

## 2. Key Derivation from `loginInfo` & Cipher Parameters **[O, V]**

### 2.1 Inputs from `getLoginInfo`

| Logical Role           | `getLoginInfo` JSON Field | Usage in `.zl.zip` Backup                                            |
| :--------------------- | :------------------------ | :------------------------------------------------------------------- |
| **Passphrase (`UIN`)** | `data.dkey`               | Direct UTF-8 input to container AES-256-CBC KDF and legacy `.zb` XOR |
| **Account ID (`uid`)** | `data.uid`                | Top-level TAR directory name (`<uid>/`) and DB dump filename prefix  |

> **Implementation note (`crates/alolite-core/src/protocol/auth/login.rs`) [V]**: `alolite-core` currently resolves `LoginInfo::dkey()` with precedence `uid > userId > ... > dkey`. For `.zl.zip` decryption, implementations must preserve raw `data.dkey` separately from `data.uid` whenever the two values differ.

### 2.2 Container Cipher Parameters

Let `P = UTF-8(loginInfo.data.dkey)` and `K_sha = SHA-256(P)` (32 raw bytes).

- **V2 (`.zl.zip`, current)**:
  - Cipher: `AES-256-CBC` with standard PKCS#7 padding.
  - Key (32 bytes): `K_sha = SHA-256(P)`.
  - IV (16 bytes): `UTF-8("zie" + dkey[0..13])` (3-byte ASCII prefix `"zie"` concatenated with the first 13 characters of `dkey`).
- **V1 (`.zip`, legacy)**:
  - Cipher: `AES-256-CBC` with standard PKCS#7 padding.
  - Key (32 bytes) & IV (16 bytes): derived from `K_sha` using OpenSSL `EVP_BytesToKey` with `MD5`, empty salt, 1 iteration:
    - `D_1 = MD5(K_sha)` (16 bytes)
    - `D_2 = MD5(D_1 || K_sha)` (16 bytes)
    - `D_3 = MD5(D_2 || K_sha)` (16 bytes)
    - `key = D_1 || D_2` (bytes `0..32`), `iv = D_3` (bytes `32..48`).

### 2.3 Inner Database Dump Encryption (`.zdb` vs `.zb`)

| Dump Version     | Extension | Record Encoding                                                                               |
| :--------------- | :-------- | :-------------------------------------------------------------------------------------------- |
| **V4 (current)** | `.zdb`    | Plaintext UTF-8 NDJSON (one JSON object per `\n`-delimited line; relies on outer AES-256-CBC) |
| **V0 (legacy)**  | `.zb`     | UTF-8 NDJSON where each message's `message` string field is XOR-obfuscated with `dkey`        |

- **V0 (`.zb`) `message` field decryption**: repeating-key UTF-16 code-unit XOR (`charCodeAt(i) ^ dkey.charCodeAt(i % dkey.length)`) followed by `JSON.parse`.
- **Probe order on import**: check `.zb` (V0) file sizes first; if total size is `0`, fall back to `.zdb` (V4).

---

## 3. TAR Entry Layout & Database Record Schema **[O]**

All paths inside the decrypted TAR archive are relative to the Zalo PC user data root and rooted under `<uid>/`:

```text
<uid>/
└── ZaloDownloads/
    ├── database/
    │   ├── <uid>_zmessage.zdb        # (or .zb for V0) NDJSON message records
    │   └── <uid>_zconversation.zdb   # (or .zb for V0) NDJSON conversation records
    ├── resource/                     # Path Structure V2 (current)
    │   └── <convId>/
    │       ├── picture/
    │       ├── video/
    │       ├── file/
    │       ├── fileNoise/
    │       └── Cache/
    ├── file/                         # Top-level downloaded files (V1 & V2)
    ├── fileNoise/                    # Top-level noised-ID files (V1 & V2)
    ├── picture/                      # Path Structure V1 (legacy; *_group vs personal subdirs)
    ├── video/                        # Path Structure V1 (legacy)
    └── Cache/                        # Path Structure V1 (legacy)
```

### 3.1 NDJSON Record Normalization & Idempotency Rules

- **Conversations (`<uid>_zconversation.{zdb,zb}`)**:
  - Lines missing `userId` or failing `JSON.parse` are skipped.
  - Upserted via `(userId, firstSmsLocalId, lastSmsLocalId, respondedByMe, numMsg)`.
- **Messages (`<uid>_zmessage.{zdb,zb}`)**:
  - Lines missing `msgId` or failing `JSON.parse` are skipped.
  - Numeric `sendDttm` and `serverTime` are coerced to strings; transient fields `actionId` and `zglobalMsgId` are stripped.
  - Deduplicated in-batch by `msgId`, grouped by `toUid`, and inserted with `replace = false` (idempotent merge preserving existing local messages).
  - Messages carrying `staredDttm` are registered in the starred-messages index; `MSG_FILE` messages populate the file-cache index (`msgId`, `userId = toUid`, `message`, `sendDttm`, `localPath`, `fromUid`).
  - After message and conversation import completes, thread previews are rebuilt for all known conversation IDs and `<uid>/ZaloDownloads/database/` is deleted from the temp extract directory before copying media.

---

## 4. Restore Scope Validation & Error Taxonomy **[O]**

| Validation Check                 | Condition / Rule                                                                              | Failure Error Code (`error_no`) |
| :------------------------------- | :-------------------------------------------------------------------------------------------- | :------------------------------ |
| **Container decryption**         | AES-256-CBC padding / TAR stream error (wrong `dkey` or corrupted archive)                    | `IMPORT_UNZIP_ERROR` (`8`)      |
| **Disk space**                   | `ENOSPC` during TAR extraction or media copy/migration                                        | `IMPORT_ERR_NO_SPACE` (`3`)     |
| **Account scope (`uid`)**        | Extracted directory `<importTempPath>/<uid>` must exist and match active `loginInfo.data.uid` | `UNZIP_WRONG_USER_ID` (`9`)     |
| **Group membership scope**       | Group records (`userId` starting with `g`) are imported only if present in active group store | _(Record silently skipped)_     |
| **Path structure compatibility** | If archive contains `<uid>/ZaloDownloads/resource/` (V2) but client is V1-only, abort restore | `MEDIA_NOT_COMPATIBLE` (`11`)   |
| **Database ingestion**           | Missing temp path, concurrent import lock, or store write failure                             | `DB_IMPORT_ERROR` (`10`)        |

---

## 5. Media Attachment Mapping & Path Structure Migration **[O]**

Media attachment restoration depends on whether the archive and target client use **Path Structure V1** (type-first: `ZaloDownloads/<type>/...`) or **Path Structure V2** (conversation-first: `ZaloDownloads/resource/<convId>/<type>/...`):

1. **V2 archive -> V2 client (`resource/` exists in temp extract)**:
   - Copy `<importTempPath>/<uid>/` directly into `<ZaloPCDir>/<uid>/` without clobbering existing files (`clobber: false`).
   - Rebuild filesystem hardlinks for `file` and `fileNoise` entries when the target filesystem supports hardlinks.
2. **V1 archive -> V2 client (`resource/` absent in temp extract)**:
   - During DB ingestion, messages with `msgType` in `{ MSG_VIDEO, MSG_CONTACT, MSG_PHOTO, MSG_PHOTO_2, MSG_DOODLE, MSG_FILE }` are queued with `{ cliMsgId, toUid, message, fromUid, msgType, msgId }`.
   - `pathMigrationService` runs in media-only migration mode (`concurrency = max(4, cpuCount)`), resolving existing V1 media paths under `<importTempPath>/<uid>/ZaloDownloads/` and copying/linking each attachment into `<ZaloPCDir>/<uid>/ZaloDownloads/resource/<toUid>/<mediaType>/`.
3. **V1 archive -> V1 client**:
   - Copy `<importTempPath>/<uid>/` into `<ZaloPCDir>/<uid>/` (`clobber: false`).
4. **V2 archive -> V1 client**:
   - Rejected upfront with `MEDIA_NOT_COMPATIBLE` (`11`).
5. **Cleanup**: Always remove `<importTempPath>` (`z_export_import_<uid>_temp`) upon completion, cancellation, or error.
