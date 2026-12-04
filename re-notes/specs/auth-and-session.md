# Authentication, Session Lifecycle & Trusted Device Protocol

Domain: `auth-session`
Last verified: 2026-12-03
Status: Ground-Truth Verified
Evidence tags: **[O]** Observed directly in wire traffic and official protocol behavior, **[V]** Cross-verified against live sessions and clean-room differential tests.

> **Clean-Room Compliance Notice (`docs/standards/compliance-and-ip.md`):** This document specifies only wire schemas, key derivations, signature equations, cookie precedence, and state transitions. Zero proprietary source code, binaries, or private credentials are included.

---

## 1. Request Encryption & Signing Primitives [O, V]

Every authenticated and pre-auth request passes through one pipeline implemented in `crates/alolite-core/src/protocol/param_cipher.rs` and `crates/alolite-core/src/protocol/crypto.rs`:

### 1.1 Protocol Constants [O]

| Constant                 | Wire Value                                              | Role                                                       |
| :----------------------- | :------------------------------------------------------ | :--------------------------------------------------------- |
| `paramCipherKey`         | `"3FC4F0D2AB50057BCE0D90D9187A22B1"`                    | 32-byte ASCII AES-256 key used to encrypt `zcid`           |
| `passwordCipherKey`      | `"9fc5vEW3"`                                            | Salt-prefix input for `loginByPasswv2` password encryption |
| `apiType` (`zpw_type`)   | `30` (Desktop/macOS `23`, Win `24`, Linux wrapper `23`) | Client platform discriminator                              |
| `apiVersion` (`zpw_ver`) | `695` (also `693`/`694` in earlier builds)              | Protocol revision identifier                               |

### 1.2 AES Zero-IV Primitive (`encodeAES` / `decodeAES`) [O, V]

- Cipher: **AES-256-CBC** (or **AES-128-CBC** for 16-byte `zpw_enk` session keys).
- IV: **16 zero bytes** (`0x00 * 16`).
- Padding: **PKCS#7**.
- Key interpretation: UTF-8/ASCII bytes when 16 or 32 bytes; otherwise Base64-decoded raw bytes.

### 1.3 `ParamCipher v2` (`enc_ver=v2`) [O, V]

Plain unencrypted `params=` requests are rejected with `error_code: 18060 ("Invalid encryption protocol")`.

1. Compute device ticket:
   ```text
   zcid     = hex_upper(AES256_CBC(key = paramCipherKey, iv = 0^16, "{type},{imei},{firstLaunchTime}"))
   zcid_ext = random_hex(6..12)
   ```
2. Derive per-request AES-256 key (`enk`, 32 ASCII hex chars):
   ```text
   n = hex_upper(MD5(zcid_ext))
   even(s) = characters at 0-based even indices 0, 2, 4, ...
   odd(s)  = characters at 0-based odd indices 1, 3, 5, ...
   enk = even(n)[0..8] || even(zcid)[0..12] || reverse(odd(zcid))[0..12]
   ```
3. Encrypt payload and flatten query/form parameters:
   ```text
   m = {
     zcid,
     zcid_ext,
     enc_ver: "v2",
     params: base64(AES256_CBC(key = enk, iv = 0^16, json_stringify(payload))),
     type: apiType,
     client_version: apiVersion
   }
   m.signkey = hex_lower(MD5("zsecure" || tag || concat_values_sorted_by_key(m)))
   ```
4. Decrypt response: when HTTP response JSON carries `{ error_code: 0, data: "<base64>" }`, decrypt `data` with `AES256_CBC(key = enk, iv = 0^16)`. The decrypted JSON replaces the outer response envelope directly (`{ error_code, error_message, data }` — never wrapped in an extra `{ data: ... }` layer).

### 1.4 `PasswordCipher` (`loginByPasswv2`) [O]

```text
salt    = random_hex(8)
enk_src = hex_upper(SHA256("{passwordCipherKey}-{phone}-{imei}-{salt}"))
enk     = even(enk_src)[0..16] || reverse(odd(enk_src))[0..16]   # 32 ASCII bytes
cipher  = base64(AES256_CBC(key = enk, iv = 0^16, salt || reverse(password)))
```

RSA is not used on the desktop password path.

---

## 2. Device Identity & Anti-Phishing Prompts [O, V]

Implemented in `crates/alolite-core/src/protocol/session/persistence.rs`:

- **Stable `imei` (`z_uuid`)**: Generated once per data directory as `<uuid_v4>-<md5_hex(UserAgent)>` (69 ASCII chars) and persisted in `device.json` across logouts.
- **`logged_uids`**: Comma-joined list of previously authenticated UIDs (`"<uid1>,<uid2>"`), sent as a plain string in `/api/login/reqqr` (never a JSON array).
- **Server Check**: Changing `imei` or omitting a previously known UID triggers an "unknown device" phishing warning prompt on Zalo Mobile during QR confirmation.
- **User-Agent**: `ZaloPC-linux-23v695` on API requests (`Zalo-linux-23v695` on `/api/login/chkUpdate`).

---

## 3. Pre-Auth, QR1 & Password Login Flows [O, V]

### 3.1 `GET /api/login/getServerInfo` (`commandId: 11323`) [O, V]

- Unauthenticated call signed with `signkey = md5("zsecure" + "getserverinfo" + sorted values)` over inline query params `{ imei, type, client_version, computer_name, sp_mtn: -1, bkt: -1 }`.
- Returns dynamic host tables (`zpw_chts_new`, `zpw_ctrs_new`, `zpw_service_map_v3`, `zpw_ws`) plus feature flags under `setttings.authen.trusted_device`:
  - `self_g` (`0 | 1`)
  - `qr_format_trust_device` (`0 | 1`)
  - `logo_qr` (`0 | 1`)
- Note: `setttings.authen.trusted_device` is only populated on **unauthenticated** `getServerInfo` responses (`{"logo_qr":0,"qr_format_trust_device":0,"self_g":0}` observed across `wpa.zaloapp.com`, `wpa.zalo.me`, and `wpa.chat.zalo.me`). Authenticated calls omit it.

### 3.2 QR1 Login (`GET /api/login/reqqr`, `commandId: 11133`) [O, V]

1. **Request**: `ParamCipher v2` (or plain signed form with tag `"reqqr"`) with `{ language, client_time, imei, computer_name, logged_uids, self_g: 0|1, qr_form: 0|1 }`.
   - `self_g = 0` returns `base64_qr` (server-rendered 512x512 PNG); `self_g = 1` returns `qr_cnt` (`http://zaloapp.com/qr/l?tk=...`). Both share `token_id`.
   - Reply also includes `qr_timeout` (`180` s), `qr_retry` (`3`), `chk_wait_scan`, and `chk_wait_cfirm`.
2. **Wait for Scan (`chk_wait_scan + "&lang=vi"`)**:
   - Long-poll endpoint returning **HTTP 408** or `error_code: 18012` (`Invalid status`) while awaiting scan; keep polling until `qr_timeout` rather than issuing a new `reqqr`.
   - Periodically rotates `token_id` without returning a new `chk_wait_scan` URL; clients must discard the stale wait URL and request a fresh QR pair instead of polling the expired `chk_wait_scan`.
   - Once scanned (`200 OK`, `error_code: 0`), `data` contains `{ avatar, display_name, link_data: { enc_link_data, enc_link_hmac } }`.
   - `avatar` is a plain HTTPS image URL on `*.zadn.vn` (normalizable for UI rendering; prefetched without cookies when rendering outside restricted WebViews).
3. **Wait for Confirmation (`chk_wait_cfirm`)**:
   - Returns `error_code: 18012` while scanned but awaiting tap on Mobile (`"ĐĂNG NHẬP"`).
   - Returns `error_code: 18010` (`data: null`, user rejected login on mobile) when the user cancels/rejects confirmation on Mobile; desktop clients discard the rejected ticket and request a fresh QR code.
   - No FaceID/biometric prompt is triggered by QR1 when `qr_format_trust_device == 0`; any biometric prompt during PC setup belongs instead to Sync V1/V2 message-key transfer (`transfer_after_login`, see `re-notes/specs/sync-and-e2ee.md`).
   - Returns authenticated session cookies + account info upon user confirmation.

### 3.3 Password Login (`POST /api/login/loginByPasswv2`, `commandId: 11176`) [O, V]

- **Transport**: Encoded query params sent inside the `application/x-www-form-urlencoded` **POST body**.
- **Signature Invariant**: Desktop clients MUST **omit `ref`** from the request because `ref` is excluded from `signkey`; appending `ref` causes `error_code: 18022 ("Invalid Signature")`.
- **Captcha Challenge (`error_code: 18029`)**: Returns `{ captcha_img, token, expiration_time }`; refresh via `GET /api/login/getCaptcha` (`commandId: 11325`, tag `"getcaptcha"`) and resubmit `cptch_token` + `cptch_answer`.

### 3.4 Credential Hydration (`getLoginInfo`, `commandId: 11134`) & Cookie Precedence [O, V]

- Request: `{ imei, computer_name, language, ts }` encrypted with `ParamCipher v2` tag `"getlogininfo"`.
- Response `data` includes `dkey` (account UIN), `zpw_enk` (session AES key), `zpw_sek`, and `account: { userId, display_name, zpw_sek }`.
- **Authoritative Token Rule**: The `Set-Cookie: zpw_sek=...` HTTP response header takes strict precedence over the `zpw_sek` field echoed in the decrypted JSON body (observed 104-char header token accepted everywhere vs stale/empty body echo that triggers `error_code: 600` across service hosts).
- **Wildcard Cookie Scope**: Seed `zpw_sek` (`HttpOnly`, `Secure`, `SameSite=None`, +7 days) onto `.zalo.me`, `.zaloapp.com`, and `chat.zalo.me`. Host-only seeding fails on subdomain microservices (`tt-profile-wpa.chat.zalo.me`) with `error_code: 600 ("zpw_sek bị thiếu hoặc không đúng")`. Keep `reqwest` cookie-jar management intact rather than overwriting the `Cookie` header globally so ancillary cookies (`zpsid`) remain preserved.

### 3.5 Session Probe & Own Avatar (`GET /api/social/profile/me-v2`, `commandId: 11139`) [O, V]

- **Domain**: `profile` (`SERVICE_MAP_V3.profile`).
- **Payload**: `{ avatar_size: 160, imei }` AES-CBC encrypted with `session_key` (`zpw_enk`), sent as `params=<enc>&os=8` **without** `signkey`.
- **Response**: Encrypted `data.profile` containing `userId`, `displayName` / `zaloName`, `avatar`, and `bgavatar`. `avatar` resolves via unauthenticated HTTPS `GET` (`200 OK`, `image/jpg`).
- Expired or missing `zpw_sek` returns `error_code: 600 ("zpw_sek bị thiếu hoặc không đúng")`.

---

## 4. Trusted Device Protocol (`qr_form: 1` / QR2) [O, V]

When server config enables `qr_format_trust_device == 1`, login switches from QR1 to cryptographic companion linking (`crates/alolite-core/src/protocol/auth/trust/`). Production currently leaves this flag at `0`; `ZALO_QR_TRUSTED=1|0` overrides it for protocol testing.

### 4.1 Identity Key Format & XEdDSA Signatures [O, V]

- **Public Identity Key (`IK`)**: `33` bytes `[0x05] || X25519_Montgomery_u(32 bytes)` (Signal `Djb` type identifier `0x05`).
- **Private Scalar (`a`)**: `32` bytes clamped per RFC 7748 (`a[0] &= 248`, `a[31] &= 127`, `a[31] |= 64`), basepoint `u = X25519(a, 9)`.
- **XEdDSA Signature (`64` bytes `R || s`)**:
  - Derive Edwards point `A_E = a * B`, sign bit `sign_bit = A_E.compress()[31] & 0x80`.
  - Nonce `r = Scalar::from_hash(SHA512(0xFE || 0xFF^31 || a || M || Z_64))`, commitment `R = r * B`.
  - Challenge `h = Scalar::from_hash(SHA512(R.compress() || A_E.compress() || M))`, scalar `s = (h * a + r) mod L`.
  - Pack `sign_bit` into bit 7 of `signature[63]`.
  - Verification checks `s[31] & 0xE0 == 0`, recovers `y = (u - 1)/(u + 1) mod p` with `sign_bit`, and verifies `s * B - h * A_E == R` in constant time.

### 4.2 Domain-Separated Signature Messages & MACs [O, V]

| Artifact             | Construction                                                                                        |
| :------------------- | :-------------------------------------------------------------------------------------------------- |
| `relinkId`           | `HMAC_SHA256(linkingSecret, LE64(ts) \|\| companionIK_33 \|\| primaryIK_33)`                        |
| `linkingMAC`         | `HMAC_SHA256(linkingSecret, linkingDataBytes \|\| primaryIK_33)`                                    |
| `M_account` (`"A1"`) | `0x41 0x31 \|\| encode(LinkingMetadataProto[fields 1..5]) \|\| companionIK_33` _(field 6 excluded)_ |
| `M_device` (`"D2"`)  | `0x44 0x32 \|\| encode(LinkingMetadataProto[fields 1..6]) \|\| companionIK_33 \|\| primaryIK_33`    |
| `M_list` (`"L3"`)    | `0x4C 0x33 \|\| master_id \|\| primaryIK_33 \|\| LE64(ts) \|\| CompanionDataProtoBytes`             |

### 4.3 Protobuf Wire Schemas (`proto3`) [O, V]

1. **`LinkingQr` (`"Z1@" || basE91(bytes)`)**:
   - `1: string token`
   - `2: bytes companion_ik` (33 B)
   - `3: bytes linking_secret` (32 B; omitted on relink)
   - `4: uint64 timestamp` (ms)
   - `5: uint32 platform` (`0 = Web`, `1 = Pc`)
   - `6: bytes relink_id` (32 B; present on relink)
2. **`LinkingDataProto`** (delivered encrypted in `chk_wait_scan.link_data`):
   - `1: LinkingMetadataProto metadata`
   - `2: bytes account_signature` (64 B)
   - `3: fixed64 linking_timestamp` (ms)
3. **`LinkingMetadataProto`**:
   - `1: string master_id`
   - `2: bytes primary_ik_public` (33 B)
   - `3: bytes companion_ik_public` (33 B)
   - `4: uint32 companion_id` (`u32`, note JS glue bugs previously truncated to 8 bits, wire carries full varint)
   - `5: uint64 link_id`
   - `6: int32 platform` (`0 = Web`, `1 = Pc`)
4. **`DeviceListProto`**:
   - `1: string master_id`
   - `2: bytes identity_key` (33 B)
   - `3: bytes companion_list` (serialized `CompanionDataProto` with repeated field `1: CompanionDeviceProto`, strictly sorted by `companion_id` ascending with last-write-wins deduplication)
   - `4: fixed64 timestamp` (ms)
   - `5: bytes signature` (64 B `M_list`)
5. **`CompanionDeviceProto`**:
   - `1: uint32 companion_id`, `2: bytes public_identity_key`, `3: uint64 link_id`, `4: int32 device_type` (`0 = Web`, `1 = Pc`), `5: int32 device_status` (`0 = Stale`, `1 = Active`), `6: bytes account_signature`, `7: bytes device_signature`, `8: uint64 expiration` (ms).

### 4.4 Validation Rules & Error Taxonomy [O, V]

- **Device List TTL (`Active` status)**: `21 days = 1,814,400,000 ms` from `DeviceListProto.timestamp`.
- **Stale Companion TTL (`Stale = 0`)**: `CompanionDeviceProto.expiration` checked against `verify_at`.
- **Validation Precedence**:
  1. Primary IK match (`WrongPrimaryIdentityKey = 3`)
  2. `M_list` XEdDSA verification (`InvalidDeviceListSignature = 1`)
  3. Companion key lookup (`CompanionDeviceDoesNotExist = 6`)
  4. `M_device` XEdDSA verification (`InvalidCompanionDeviceSignature = 4`)
  5. Stale companion expiration (`StaleCompanionDeviceHasExpired = 5`)
  6. List TTL overflow/expiry (`TimeOverflow = 8`, `DeviceListHasExpired = 2`)
- **Codec Error Codes**: `7` (`ParseIntError`), `8` (`TimeOverflow`), `10` (`InternalError`), `101` (`InvalidKeySize`), `102` (`InvalidKeyType`), `103` (`UnknownAlgorithm`), `104` (`InvalidQrUtf8Token`), `105` (`InvalidQrPrefix`), `106` (`InvalidQrFormat`), `107` (`UnsupportedQrVersion`), `109` (`InvalidDataEncoding`), `111` (`InvalidLinkingMac`), `112` (`InvalidAccountSignature`), `113` (`InvalidDeviceSignature`), `114` (`InvalidDeviceStatus`), `116` (`InvalidDeviceType`), `117` (`InvalidInputDeviceListStruct`).
- **Known-Answer Vectors**: `crates/alolite-core/tests/fixtures/trusted_device_kat.json` verified by `crates/alolite-core/tests/protocol_trusted_device.rs`.

---

## 5. Open Questions [U]

- Exact field requirements for enterprise email login (`/api/enterprise/login/emailPassword`, `11177`) have not been exercised live.
