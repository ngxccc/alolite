# Quick Messages, zBusiness Catalog / Auto-Reply, and Link Safety (`scanURL`)

Domain: business-quickmsg-safety
Last verified: 2026-12-04
Status: Reference
Evidence tags: **[O]** Observed from Zalo PC `26.11.20` protocol handlers, **[I]** Inferred from surrounding wire structure.

> **Clean-Room Compliance Notice (`docs/standards/compliance-and-ip.md`):** This specification documents clean-room HTTP command IDs, AES-encrypted request/response schemas, and caching invariants for Quick Messages (`#147`, `#191`), zBusiness / Product Catalog / Auto-Reply (`#147`, `#192`), and Link Safety `scanURL` (`#146`). No proprietary binaries, verbatim source extracts, bundle hashes, or user PII are included.

## 1. Quick Messages CRUD (`#147`, `#191`) **[O]**

All endpoints target `zpw_service_map_v3` Quick Message domain with AES-encrypted JSON `params` in query string:

| Command ID | Method | Path                       | Request `params` (AES-encrypted JSON)                 |
| :--------- | :----- | :------------------------- | :---------------------------------------------------- |
| `12025`    | `GET`  | `/api/quickmessage/list`   | `{"version": <int>, "lang": <int>, "imei": "<imei>"}` |
| `12029`    | `GET`  | `/api/quickmessage/create` | `{"keyword", "message", "media", "type", "imei"}`     |
| `12026`    | `GET`  | `/api/quickmessage/update` | `{"itemId", "keyword", "message", "media", "type"}`   |
| `12032`    | `GET`  | `/api/quickmessage/delete` | `{"itemIds": [<id>, ...]}`                            |

- **`version`**: Monotonic sync cursor (`0` on initial bootstrap).
- **`media`**: Optional attachment descriptor payload when `type` indicates a media quick reply.

---

## 2. zBusiness Profile, Product Catalog & Auto-Reply (`#147`, `#192`) **[O]**

### 2.1 zBusiness & Enterprise Profile Lookup

| Command ID | Method | Domain    | Path                            | Request `params` (AES-encrypted JSON) | Semantics                                              |
| :--------- | :----- | :-------- | :------------------------------ | :------------------------------------ | :----------------------------------------------------- |
| `12074`    | `POST` | `profile` | `/api/social/friend/get-bizacc` | `{"fid": "<uid>"}`                    | Fetch business account metadata (`bizPkg` / `bizInfo`) |
| `12193`    | `POST` | `profile` | `/api/enterprise/profiles`      | `{"uids": ["<uid>", ...]}`            | Batch fetch enterprise organization profile records    |

### 2.2 Product & Catalog Management (`catalog` Domain)

All endpoints use `POST` with `params=<URL-encoded AES JSON>`:

| Command ID | Method | Path                                | Request `params` (AES-encrypted JSON)                                                                                    |
| :--------- | :----- | :---------------------------------- | :----------------------------------------------------------------------------------------------------------------------- |
| `12031`    | `POST` | `/api/prodcatalog/catalog/register` | `{"enable": 0\|1}` (toggle catalog feature)                                                                              |
| `12038`    | `POST` | `/api/prodcatalog/catalog/list`     | List catalogs for account (`limit`, `page`, `version_catalog`) **[I]**                                                   |
| `12073`    | `POST` | `/api/prodcatalog/catalog/create`   | Create catalog (`catalog_name`, `catalog_photo`) **[I]**                                                                 |
| `12078`    | `POST` | `/api/prodcatalog/catalog/update`   | Update catalog (`catalog_id`, `catalog_name`, `catalog_photo`) **[I]**                                                   |
| `12079`    | `POST` | `/api/prodcatalog/catalog/delete`   | Delete catalog (`catalog_id`) **[I]**                                                                                    |
| `12039`    | `POST` | `/api/prodcatalog/product/list`     | List products in a catalog (`catalog_id`, `limit`, `page`, `version_catalog`) **[I]**                                    |
| `12057`    | `POST` | `/api/prodcatalog/product/view`     | `{"product_id": "<id>"}` (fetch single product)                                                                          |
| `12040`    | `POST` | `/api/prodcatalog/product/create`   | `{"create_time", "product_name", "price", "description", "product_photos", "catalog_id", "currency_unit"}`               |
| `12041`    | `POST` | `/api/prodcatalog/product/update`   | `{"product_id", "product_name", "price", "description", "product_photos", "catalog_id", "currency_unit", "create_time"}` |
| `12042`    | `POST` | `/api/prodcatalog/product/delete`   | Delete single product (`product_id`, `catalog_id`) **[I]**                                                               |
| `12127`    | `POST` | `/api/prodcatalog/product/mdelete`  | Batch delete multiple products (`product_ids`, `catalog_id`) **[I]**                                                     |

- **Catalog item fields**: `id` -> `catalog_id`, `name` -> `catalog_name`, `created_time`, `version` -> `version_catalog`, `ownerId`, `isDefault`, `catalog_photo`, `totalProduct`.
- **Product fields**: `price` is serialized as string (`""` if unset); `product_photos` is an array of uploaded photo URLs; `currency_unit` defaults to client currency config; catalog count is capped by `limit_total_catalog_create`.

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
