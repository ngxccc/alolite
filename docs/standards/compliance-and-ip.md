# Compliance, intellectual property, and clean-room standards

This document sets the intellectual property and legal compliance rules for all contributors and AI agents working on `alolite`.

---

## 1. Core invariants

### 1.1 Clean-room re-implementation

- **Specification-only implementation.** Analyze only wire formats, parameter schemas, cryptographic handshakes, and public network protocols.
- **Forbidden.** Committing verbatim decompiled code (from Ghidra, Hopper, IDA, or Wakaru), decompiled C/C++ fragments, or minified JavaScript extracted from `app.asar`.
- **Forbidden.** Distributing or vendoring proprietary binary blobs, dynamic libraries (`.dll`, `.so`, `.dylib`), or compiled helper executables.

### 1.2 Zero copyrighted media assets in Git

- **No bundled third-party artwork.** Never commit proprietary graphic assets to the Git tree:
  - Official brand logos, favicons, or application icons.
  - Proprietary sticker packs (such as Ami Fat Cat, Onion, or artist-copyrighted sticker sets).
  - Proprietary audio assets (ring tones, call alerts, notification sounds).
- **Dynamic fetching requirement.** User-facing stickers, avatars, and media must be fetched over HTTPS into the user's private cache directory (`~/.cache/alolite/`) using active session credentials.

### 1.3 Trademark and naming discipline

- **Public naming.** Use the brand display name AloLite for user-facing text, including UI window titles, notifications, desktop entry names, and documentation. Technical identifiers such as binary names, packages, and data directories use lowercase `alolite` or `alolite-desktop`. Do not use trademarked third-party names.
- **Internal structure.** Keep protocol logic under neutral technical namespaces (`crates/alolite-core/src/protocol/`).
- **Nominative fair use.** References to the target service are permitted only in technical comments and interoperability notes where needed to describe protocol compatibility.

### 1.4 Secret and session isolation

- `session.json`, SQLite databases (`*.db`), authentication cookies, device IMEIs, and session encryption keys (`zpw_sek`, `zpw_enk`) are personal user secrets.
- Keep them in `.gitignore` and never commit them to Git.

---

## 2. Pull request review checklist

Every pull request must pass this compliance audit before merging:

| Check             | Requirement                                                             | Violation action                                    |
| :---------------- | :---------------------------------------------------------------------- | :-------------------------------------------------- |
| **Binaries**      | No `.exe`, `.dll`, `.so`, `.asar`, or proprietary blobs added.          | Immediate rejection.                                |
| **Media assets**  | No proprietary stickers, brand logos, or copyrighted audio files added. | Immediate rejection; require dynamic CDN retrieval. |
| **Naming**        | No public-facing branding conflicts or misleading trademark usages.     | Require renaming to neutral technical identifiers.  |
| **Legal notices** | Disclaimers, copyright notices, and license headers remain intact.      | Require re-addition before merge.                   |
