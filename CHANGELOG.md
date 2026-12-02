# Changelog

Generated at release time from merged pull requests, by `bun run release`.
Do not edit by hand; the sections come from the same generator as the GitHub release.

## 0.3.0 - 2026-12-02

<!-- Release notes generated using configuration in .github/release.yml at 2ee62118395dfb347a32a508c129af0f5a39a395 -->

## What's Changed

### Features

- feat(call): add pure-Rust 1-1 ZRTC audio call engine and desktop UI by @ngxccc in https://github.com/ngxccc/alolite/pull/93
- feat(ci): add online Linux installer and clean up README by @ngxccc in https://github.com/ngxccc/alolite/pull/95
- feat(ui): migrate desktop controls to shadcn Base UI primitives by @ngxccc in https://github.com/ngxccc/alolite/pull/101
- feat(core): add Windows Desktop MVP support and consolidate alolite-mcp by @ngxccc in https://github.com/ngxccc/alolite/pull/111

### Refactors

- refactor(core): add StoreHandle and instance-owned sync state by @ngxccc in https://github.com/ngxccc/alolite/pull/104
- refactor(core): extract MessageSyncPipeline behind SyncTransport by @ngxccc in https://github.com/ngxccc/alolite/pull/105
- refactor(media): extract CallMediaEngine behind MediaTransport by @ngxccc in https://github.com/ngxccc/alolite/pull/106
- refactor(ipc): replace 53 Tauri wrappers with CoreCommand by @ngxccc in https://github.com/ngxccc/alolite/pull/107
- refactor(ui): route store actions via IpcClient and useSettingsStore by @ngxccc in https://github.com/ngxccc/alolite/pull/108
- refactor(core): deepen CallManager, StoreHandle, and IpcClient seams with guardrails by @ngxccc in https://github.com/ngxccc/alolite/pull/109
- refactor(core,ui): architecture deepening wave 2 (sync, paths, adapters, topology) by @ngxccc in https://github.com/ngxccc/alolite/pull/121

### CI

- chore(core): remove noise comments and resolve clippy suppressions by @ngxccc in https://github.com/ngxccc/alolite/pull/100
- chore(ci): unify root and desktop under one Bun workspace lockfile by @ngxccc in https://github.com/ngxccc/alolite/pull/103

### Documentation

- docs(docs): document installer version and uninstall flags by @ngxccc in https://github.com/ngxccc/alolite/pull/96
- docs(docs): unslop documentation prose and headings by @ngxccc in https://github.com/ngxccc/alolite/pull/99

### Other Changes

- refactor: migrate legacy aliases and remove dead helpers by @ngxccc in https://github.com/ngxccc/alolite/pull/102

**Full Changelog**: https://github.com/ngxccc/alolite/compare/v0.2.1...v0.3.0

## 0.2.1 - 2026-11-26

<!-- Release notes generated using configuration in .github/release.yml at 41c5940f23235a311b9d3c1ff0e98dddf24d0828 -->

## What's Changed

### Bug Fixes

- fix(chat): trigger mobile confirmation prompt when syncing messages from phone by @ngxccc in https://github.com/ngxccc/alolite/pull/75
- fix(chat): resolve and preserve real group names after phone sync by @ngxccc in https://github.com/ngxccc/alolite/pull/76
- fix(store): persist read/unread state and poll cursor across restarts by @ngxccc in https://github.com/ngxccc/alolite/pull/82

### Refactors

- refactor(ui): simplify desktop UI to MVP and add Tailwind/primitives hygiene by @ngxccc in https://github.com/ngxccc/alolite/pull/70

### CI

- chore(repo): refine issue templates and dev-desktop make target by @ngxccc in https://github.com/ngxccc/alolite/pull/78

### Documentation

- docs(standards): align engineering standards and AGENTS.md by @ngxccc in https://github.com/ngxccc/alolite/pull/77

**Full Changelog**: https://github.com/ngxccc/alolite/compare/v0.2.0...v0.2.1

## 0.2.0 - 2026-11-25

<!-- Release notes generated using configuration in .github/release.yml at 1f6907211fee68b99a8bc8caa43ddc86f3a5c718 -->

## What's Changed

### Features

- feat(ui): apply ZChat minimalist Zinc layout and pinned message board by @ngxccc in https://github.com/ngxccc/alolite/pull/67

### Bug Fixes

- fix(ci): strip commas from rustup component list by @ngxccc in https://github.com/ngxccc/alolite/pull/62

### Performance

- perf(ui): drop thread IPC round-trips, prune legacy commands, and add ADR-0005 by @ngxccc in https://github.com/ngxccc/alolite/pull/51

### Refactors

- refactor(ui): consolidate frontend state into domain stores with selector discipline by @ngxccc in https://github.com/ngxccc/alolite/pull/65
- refactor(ui): migrate desktop UI to shadcn Base UI and Zinc design system by @ngxccc in https://github.com/ngxccc/alolite/pull/66

### CI

- chore(harness): unify root oxfmt config and auto-format release changelog by @ngxccc in https://github.com/ngxccc/alolite/pull/52
- chore(ci): suppress unfixable glib GHSA-wrw7-89jp-8q8g in Trivy by @ngxccc in https://github.com/ngxccc/alolite/pull/58
- chore(core): update Rust workspace dependencies to latest stable by @ngxccc in https://github.com/ngxccc/alolite/pull/60
- ci(packaging): add AppStream metainfo, appstreamcli, and gnupg2 by @ngxccc in https://github.com/ngxccc/alolite/pull/63
- chore(release): upgrade release, version, and tag-detection workflow by @ngxccc in https://github.com/ngxccc/alolite/pull/68

### Other Changes

- ci(ci): run security scan on all PRs to satisfy code scanning ruleset by @ngxccc in https://github.com/ngxccc/alolite/pull/54
- style(docs): format repository markdown files with oxfmt by @ngxccc in https://github.com/ngxccc/alolite/pull/53

**Full Changelog**: https://github.com/ngxccc/alolite/compare/v0.1.2...v0.2.0

## 0.1.2 - 2026-11-11

<!-- Release notes generated using configuration in .github/release.yml at 1db31ef71926b82d2f5ee30e3a43a5d28ae5924d -->

## What's Changed

### Bug Fixes

- fix(auth): harden the session lifecycle from login to polling by @ngxccc in <https://github.com/ngxccc/alolite/pull/49>

### Performance

- perf(ui): integrate React Compiler, domain stores, and eliminate prop drilling by @ngxccc in <https://github.com/ngxccc/alolite/pull/42>

### Refactors

- refactor(social): extract post_friend_api helper and update endpoint by @ngxccc in <https://github.com/ngxccc/alolite/pull/37>
- refactor(ui): standardize all desktop frontend filenames to kebab-case by @ngxccc in <https://github.com/ngxccc/alolite/pull/39>
- refactor(protocol): introduce two-tier wire documentation and typed WireData models (#41) by @ngxccc in <https://github.com/ngxccc/alolite/pull/46>
- refactor(net): remove outbound proxy support by @ngxccc in <https://github.com/ngxccc/alolite/pull/48>

### CI

- ci(hooks): add native git hooks for formatting and conventional commits by @ngxccc in <https://github.com/ngxccc/alolite/pull/18>
- ci(infra): optimize CI pipeline, add docker image, pin ubuntu-22.04 by @ngxccc in <https://github.com/ngxccc/alolite/pull/20>
- ci(container): add .dockerignore, registry cache, and tool auto-skip by @ngxccc in <https://github.com/ngxccc/alolite/pull/22>
- ci(workflows): fix GitHub Actions cache permissions and sccache gha export by @ngxccc in <https://github.com/ngxccc/alolite/pull/29>
- ci(setup-rust): route sccache to actions cache v2 endpoint by @ngxccc in <https://github.com/ngxccc/alolite/pull/30>
- chore(harness): standardize project naming across workspace crates, packages, and UI by @ngxccc in <https://github.com/ngxccc/alolite/pull/34>

## New Contributors

- @dependabot[bot] made their first contribution in <https://github.com/ngxccc/alolite/pull/21>

**Full Changelog**: <https://github.com/ngxccc/alolite/compare/v0.1.1...v0.1.2>

## 0.1.1 - 2026-11-09

<!-- Release notes generated using configuration in .github/release.yml at bacef0e672874466e02927d5459f8dde3907ff50 -->

## What's Changed

### Refactors & Tech Debt

- refactor(assets): relocate branding and icon assets to workspace root by @ngxccc in <https://github.com/ngxccc/alo-lite/pull/14>

### CI & Tooling

- ci(workflows): add path labeler, security scan, and concurrency filters by @ngxccc in <https://github.com/ngxccc/alo-lite/pull/16>

### Documentation

- docs(all): renumber ADRs, add contributing guide, and refresh readme by @ngxccc in <https://github.com/ngxccc/alo-lite/pull/15>

## New Contributors

- @ngxccc made their first contribution in <https://github.com/ngxccc/alo-lite/pull/14>

**Full Changelog**: <https://github.com/ngxccc/alo-lite/compare/v0.1.0...v0.1.1>

## 0.1.0 - 2026-11-09

### v0.1.0

Lightweight, native messaging desktop client for Linux written in Rust (Zero Node.js, Zero Electron).

#### Available Linux Packages

- **Debian / Ubuntu / Linux Mint / Pop!\_OS:** `alolite_*_amd64.deb`
- **Fedora / RHEL / Rocky / openSUSE:** `alolite-*-1.x86_64.rpm`
- **Universal Single-File Executable:** `alolite-*-x86_64.AppImage`
- **Portable Standalone Archive:** `alolite-*-linux-x86_64.tar.gz`

#### Checksums

Verify downloaded assets with `sha256sum -c SHA256SUMS.txt`.

<!-- Release notes generated using configuration in .github/release.yml at v0.1.0 -->

**Full Changelog**: <https://github.com/ngxccc/alo-lite/commits/v0.1.0>
