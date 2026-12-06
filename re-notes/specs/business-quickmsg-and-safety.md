# Quick Messages, zBusiness Catalog / Auto-Reply, and Link Safety (`scanURL`)

Domain: business-quickmsg-safety
Last verified: 2026-12-06
Status: Reference
Evidence tags: **[O]** Observed from Zalo PC `26.11.20` protocol handlers, **[I]** Inferred from surrounding wire structure and cross-referenced clean-room protocol schemas.

> **Clean-Room Compliance Notice (`docs/standards/compliance-and-ip.md`):** This specification documents clean-room HTTP command IDs, AES-encrypted request/response schemas, and caching invariants for Quick Messages (`#147`, `#191`), zBusiness / Product Catalog / Auto-Reply (`#147`, `#192`), and Link Safety `scanURL` (`#146`). No proprietary binaries, verbatim source extracts, bundle hashes, or user PII are included.

## 1. Quick Messages CRUD (`#147`, `#191`) **[O]**

All endpoints target `zpw_service_map_v3` `quick_message` domain (`https://quickmsg-wpa.chat.zalo.me`) with AES-encrypted JSON `params` in query string:

| Command ID | Method | Path                       | Request `params` (AES-encrypted JSON)                                                  | Response `data` **[I]**                                             |
| :--------- | :----- | :------------------------- | :------------------------------------------------------------------------------------- | :------------------------------------------------------------------ |
| `12025`    | `GET`  | `/api/quickmessage/list`   | `{"version": <i64>, "lang": <i32>, "imei": "<imei>"}`                                  | `{"cursor": <i64>, "version": <i64>, "items": [QuickMessage, ...]}` |
| `12029`    | `GET`  | `/api/quickmessage/create` | `{"keyword", "message": {"title", "params"}, "type": 0\|1, "imei", "media"?}`          | `{"item": QuickMessage, "version": <i64>}`                          |
| `12026`    | `GET`  | `/api/quickmessage/update` | `{"itemId": <i64>, "keyword", "message": {"title", "params"}, "type": 0\|1, "media"?}` | `{"item": QuickMessage, "version": <i64>}`                          |
| `12032`    | `GET`  | `/api/quickmessage/delete` | `{"itemIds": [<i64>, ...]}`                                                            | `{"itemIds": [<i64>, ...], "version": <i64>}`                       |

- **`version`**: Monotonic collection sync cursor (`0` on initial/forced full pull). When `local_version > 0` and server state is unchanged, `items` may be omitted or empty with `version == local_version` (or `0`); clients must not wipe local cache on no-op sync.
- **`lang`**: Integer language code (`0` = default).
- **`message`**: Object payload `{"title": "<text>", "params": "" | null}` (not a bare string).
- **`type`**: `0` for text-only quick messages, `1` for media quick messages.
- **`media`**: Optional attachment object `{"items": [{"type": 0, "photoId": <i64>, "title": "", "width": <i64|str>, "height": <i64|str>, "previewThumb": "<url>", "rawUrl": "<url>", "thumbUrl": "<url>", "normalUrl": "<url>", "hdUrl": "<url>"}]}` (omitted or `null` for text-only items).
- **`QuickMessage` item fields**: `id` (`i64`), `keyword` (`String`), `type` (`i32`), `createdTime` (`i64`), `lastModified` (`i64`), `message` (`{"title", "params"}`), `media` (`null` or `{"items": [...]}`).
- **Known error codes **[I]****: `212` = target `itemId` does not exist on server; `821` = account reached maximum quick message quota.

---

## 2. zBusiness Profile, Product Catalog & Auto-Reply (`#147`, `#192`) **[O]**

### 2.1 zBusiness & Enterprise Profile Lookup

Both endpoints send `params=<URL-encoded AES JSON>` in the `POST` form body (`application/x-www-form-urlencoded`):

| Command ID | Method | Domain    | Path                            | Request `params` (AES-encrypted JSON) | Semantics                                                              |
| :--------- | :----- | :-------- | :------------------------------ | :------------------------------------ | :--------------------------------------------------------------------- |
| `12074`    | `POST` | `profile` | `/api/social/friend/get-bizacc` | `{"fid": "<uid>"}`                    | Fetch business account metadata (`biz`, `setting_start_page`, `pkgId`) |
| `12193`    | `POST` | `profile` | `/api/enterprise/profiles`      | `{"uids": ["<uid>", ...]}`            | Batch fetch enterprise organization profile records                    |

- **`12074` response `data` fields**: `pkgId` (integer package tier; `0` when non-business), optional `biz` (`desc`, `cate` enum `0..14`, `addr`, `website`, `email`), optional `setting_start_page` (`enable_biz_label`, `enable_cate`, `enable_add`, `cta_profile`, `cta_catalog` relative storefront path).

### 2.2 Product & Catalog Management (`catalog` & `file` Domains)

All `catalog` domain endpoints send `params=<URL-encoded AES JSON>` in the `POST` form body (`application/x-www-form-urlencoded`). Product photo upload (`12036`) targets the `file` domain with `params=<URL-encoded AES JSON>` in the query string and a `multipart/form-data` body carrying part `chunkContent` (`application/octet-stream`):

| Command ID | Method | Domain    | Path                                | Request `params` (AES-encrypted JSON)                                                                                    |
| :--------- | :----- | :-------- | :---------------------------------- | :----------------------------------------------------------------------------------------------------------------------- |
| `12031`    | `POST` | `catalog` | `/api/prodcatalog/catalog/register` | `{"enable": 0\|1}` (toggle catalog feature; response `data` is empty ack)                                                |
| `12038`    | `POST` | `catalog` | `/api/prodcatalog/catalog/list`     | `{"version_list_catalog": <int>, "limit": <int>, "last_product_id": <int>, "page": <int>}`                               |
| `12073`    | `POST` | `catalog` | `/api/prodcatalog/catalog/create`   | `{"catalog_name": "<name>", "catalog_photo": "<url-or-empty>"}`                                                          |
| `12078`    | `POST` | `catalog` | `/api/prodcatalog/catalog/update`   | `{"catalog_id": "<id>", "catalog_name": "<name>", "catalog_photo": "<url-or-empty>"}`                                    |
| `12079`    | `POST` | `catalog` | `/api/prodcatalog/catalog/delete`   | `{"catalog_id": "<id>"}` (response `data` is empty ack)                                                                  |
| `12039`    | `POST` | `catalog` | `/api/prodcatalog/product/list`     | `{"catalog_id": "<id>", "limit": <int>, "version_catalog": <int>, "last_product_id": <id-or--1>, "page": <int>}`         |
| `12057`    | `POST` | `catalog` | `/api/prodcatalog/product/view`     | `{"product_id": "<id>"}` (fetch single product)                                                                          |
| `12040`    | `POST` | `catalog` | `/api/prodcatalog/product/create`   | `{"create_time", "product_name", "price", "description", "product_photos", "catalog_id", "currency_unit"}`               |
| `12041`    | `POST` | `catalog` | `/api/prodcatalog/product/update`   | `{"product_id", "product_name", "price", "description", "product_photos", "catalog_id", "currency_unit", "create_time"}` |
| `12042`    | `POST` | `catalog` | `/api/prodcatalog/product/delete`   | `{"product_id": "<id>", "catalog_id": "<id>"}` **[I]**                                                                   |
| `12127`    | `POST` | `catalog` | `/api/prodcatalog/product/mdelete`  | `{"product_ids": ["<id>", ...], "catalog_id": "<id>"}` (single or batch delete)                                          |
| `12036`    | `POST` | `file`    | `/api/product/upload/photo`         | Query `params`: `{"totalChunk": 1, "fileName", "clientId", "totalSize", "imei", "chunkId": 1, "toid", "featureId": 1}`   |

- **Catalog item fields**: `id`, `name`, `version`, `ownerId`, `isDefault`, `path` (relative storefront path under `https://catalog.zalo.me/`), `catalogPhoto` / `catalog_photo`, `totalProduct`, `created_time`. List response `data`: `{"items": [...], "version": <int>, "has_more": 0|1}`. Create/update response `data`: `{"item": {...}, "version_ls_catalog": <int>, "version_catalog": <int>}`.
- **Product fields**: `product_id`, `catalog_id`, `owner_id`, `product_name`, `price` (string, `""` if unset), `currency_unit` (defaults to `"₫"`), `description`, `product_photos` (up to 5 uploaded CDN URLs), `path`, `create_time`. List response `data`: `{"items": [...], "version": <int>, "has_more": 0|1}`. Create/update response `data`: `{"item": {...}, "version_ls_catalog": <int>, "version_catalog": <int>}`. Batch delete (`12127`) response `data`: `{"item": [<deleted_id>, ...], "version_ls_catalog": <int>, "version_catalog": <int>}`.
- **Product photo upload (`12036`) response `data`**: `{"photoId", "normalUrl", "hdUrl", "thumbUrl", "finished", "clientFileId", "chunkId"}`.

### 2.3 Auto-Reply Rules (`auto_reply` Domain)

All endpoints pass `params=<URL-encoded AES JSON>` in the query string:

| Command ID | Method | Path                    | Request `params` (AES-encrypted JSON)                                                           |
| :--------- | :----- | :---------------------- | :---------------------------------------------------------------------------------------------- |
| `12048`    | `GET`  | `/api/autoreply/list`   | `{"version": 0, "cliLang": "<lang>"}`                                                           |
| `12049`    | `POST` | `/api/autoreply/create` | `{"cliLang", "enable", "content", "startTime", "endTime", "recurrence", "scope", "uids"}`       |
| `12050`    | `POST` | `/api/autoreply/update` | `{"cliLang", "id", "enable", "content", "startTime", "endTime", "recurrence", "scope", "uids"}` |
| `12051`    | `POST` | `/api/autoreply/delete` | `{"cliLang", "id"}`                                                                             |

- **`recurrence`**: Array of schedule recurrence descriptors; **`scope`**: target audience scope integer (`0` = default) paired with optional `uids` allow/deny array.

---

## 3. Link Safety Check `scanURL` (`#146`) **[O]**

### 3.1 Endpoint & Response Schema

| Command ID | Method | Domain | Path                   | Request `params` (AES-encrypted JSON) | Response `data`         | Timeout  |
| :--------- | :----- | :----- | :--------------------- | :------------------------------------ | :---------------------- | :------- |
| `12400`    | `POST` | `file` | `/api/message/scanurl` | `{"url": "<normalized_url>"}`         | `{"isSafe": <boolean>}` | `5000ms` |

### 3.2 Client Validation & Caching Invariants

1. **URL normalization**: Normalize input via `String(url).toLowerCase().trim()` before cache lookup.
2. **Pre-flight scheme check**: If the URL fails `validOpenUrl(url)` (non-HTTP/HTTPS or malformed scheme), short-circuit locally and return `{ isSafe: false }` without issuing an HTTP call.
3. **LRU cache**: Cache scan responses in memory (`maxSize = 100` entries keyed by normalized URL); cache hits return immediately without network round-trips.
4. **Failure handling**: On network timeout (`5000ms`, `GENERAL_UI_SCAN_URL_TIMEOUT`) or HTTP error (`GENERAL_UI_SCAN_URL_ERROR`), do not cache the failure; default click flow treats missing/errored response as fallback-open or prompts according to caller policy.
