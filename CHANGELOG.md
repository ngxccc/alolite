# Changelog

Generated at release time from merged pull requests, by `bun run release`.
Do not edit by hand; the sections come from the same generator as the GitHub release.

## 0.8.0 - 2026-12-30

<!-- Release notes generated using configuration in .github/release.yml at 06f9d0fd156cad44c7d4a3e4ff8d78895166d292 -->

## What's Changed

### Features

- feat(storage): wire usage, cache clear, and safe export (#334) by @ngxccc in https://github.com/ngxccc/alolite/pull/567
- feat(desktop): add Mark Read action to message notifications by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/524
- feat(desktop,ui): wire autostart IPC commands and Settings toggle (#336) by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/477
- feat(settings): add configurable screenshot capture delays (0-10s) by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/523
- feat(appearance): add global and per-thread chat wallpapers with scrim by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/527
- feat(settings): add userscripts and custom CSS extension manager by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/529
- feat(core,chat): add chat.voice parser, validator, and inline player by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/539
- feat(protocol,threads): add group invite/approval RPCs and name editor by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/538
- feat(storage,chat): add recalled message query/clear API and drawer by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/533
- feat(core,appearance): add font/translate policy and settings UI by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/528
- feat(call-media,settings): add custom ringtone validation and picker UI by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/526

### Refactors

- refactor(services): split media_pipeline.rs into submodules by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/519
- refactor(core): split socket/engine.rs into focused submodules by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/517
- refactor(core): split quick_message/mod.rs into submodules by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/510
- refactor(core): split threads/mutations/mod.rs into focused submodules by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/507
- refactor(core): split social/friends/mod.rs into focused submodules by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/499
- refactor(settings): split business-tab into section modules by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/518
- refactor(chat): split sticker-tab into focused view modules by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/511
- refactor(contacts): split contacts-view into panel modules by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/509
- refactor(threads): split group-board-panel into tab modules by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/505
- refactor(chat): extract composer dialogs, drafts, and suggestions by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/502
- refactor(chat): split rich-card into focused card modules by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/500
- refactor(chat): split message-bubble into sibling modules by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/485
- refactor(core): split alolite-common data_dir.rs into focused submodules by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/494
- refactor(storage): split thread_cache into cache, save, and tests by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/478
- refactor(core): split reactions/mod.rs into focused submodules by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/513
- refactor(storage): split db.rs into submodules by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/520
- refactor(domain): split messages.ts into focused modules by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/506
- refactor(store): split stores/types.ts into domain type files by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/512
- refactor(store): split core-event-router into domain handlers by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/497
- refactor(settings): split utilities-tab into section modules by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/501
- refactor(api): split ipc.ts into focused domain modules by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/495
- refactor(chat): split chat-area timeline rows and helpers by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/514

### Maintenance

- ci(packaging): stop running full package build on every push to main by @ngxccc in https://github.com/ngxccc/alolite/pull/570
- ci(packaging): optimize build with dual-tier LTO and PR matrix gate by @ngxccc in https://github.com/ngxccc/alolite/pull/571
- ci(infra): remove dead sccache from setup-rust, workflows, and CI image by @ngxccc in https://github.com/ngxccc/alolite/pull/572

### Tests

- test(e2e): backfill Tier 2 Playwright specs for #527, #529, and #533 by @ngxccc in https://github.com/ngxccc/alolite/pull/568

**Full Changelog**: https://github.com/ngxccc/alolite/compare/v0.7.0...v0.8.0

## 0.7.0 - 2026-12-29

<!-- Release notes generated using configuration in .github/release.yml at f17123ed7d88f22fb5d02d621f5e5fcf7b0695b5 -->

## What's Changed

### Features

- feat(desktop): add optional Tracy profiler feature by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/459
- feat(core): implement screen-sharing capture (XDG Portal, X11, Windows) and state machine by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/262
- feat(tracy): add audio backend, neteq, limiter, and leveler spans by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/471
- feat(desktop): add Linux XDG and Windows Run autostart helpers (#336) by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/469
- feat(storage): add storage usage breakdown and cache cleaner helpers (#334) by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/472
- feat(perf): add scripts/bench-desktop.sh benchmark helper (#467) by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/473
- feat(call): group voice/video call scaffolding (signaling, srtpNoSeq, mixer, UI) by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/458
- feat(core,protocol,call): support group SFU screen-share signaling by @ngxccc in https://github.com/ngxccc/alolite/pull/553
- feat(perf): add x86-64 v2/v3 profiles and VAAPI probe helper by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/543
- feat(packaging): emit x86-64-v2 and x86-64-v3 Linux release artifacts by @ngxccc in https://github.com/ngxccc/alolite/pull/555
- feat(media): add Linux VAAPI H.264 encoder and decoder with fallback by @ngxccc in https://github.com/ngxccc/alolite/pull/556
- feat(media): add adaptive software video preset controller by @ngxccc in https://github.com/ngxccc/alolite/pull/557
- feat(call): add native PipeWire audio backend with PulseAudio fallback by @ngxccc in https://github.com/ngxccc/alolite/pull/559
- feat(call): wire group SFU runtime, mixer, and live UI state by @ngxccc in https://github.com/ngxccc/alolite/pull/560
- feat(call): wire Opus decoding, CoreCommand, and WS dispatch by @ngxccc in https://github.com/ngxccc/alolite/pull/561

### Bug Fixes

- fix(call,ui): close native PiP window on ending phase (#454) by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/455
- fix(call): detect incoming video calls from extendData by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/456
- fix(ci): fail closed when git diff fails in pr-feat-e2e-gate by @ngxccc in https://github.com/ngxccc/alolite/pull/554

### Performance

- perf(ui,linux): fix image viewer zoom/pan lag and re-enable DMA-BUF by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/475
- perf(desktop): lazy-load conditional views, group icons, drop latin-ext by @ngxccc in https://github.com/ngxccc/alolite/pull/565

### Refactors

- refactor(protocol): split call signaling into modular submodules by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/457
- refactor(storage): extract messages unit tests into messages_tests.rs by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/463
- refactor(common-storage): split logger module and sync_ingest helper by @ngxccc in https://github.com/ngxccc/alolite/pull/487
- refactor(protocol-media): split oversized files and long functions (Stack 2/5) by @ngxccc in https://github.com/ngxccc/alolite/pull/491
- refactor(core-mcp): split oversized core engine files and long functions (3/5) by @ngxccc in https://github.com/ngxccc/alolite/pull/498
- refactor(desktop): split oversized UI files and desktop functions (#482 stack 4/5) by @ngxccc in https://github.com/ngxccc/alolite/pull/508
- refactor(workspace): split five near-ceiling files below 850 lines by @ngxccc in https://github.com/ngxccc/alolite/pull/521
- refactor(protocol): rename legacy_emojis helper to active_emojis by @ngxccc in https://github.com/ngxccc/alolite/pull/564

### Maintenance

- chore(deps): upgrade workspace JS/TS and Rust dependencies to latest by @ngxccc in https://github.com/ngxccc/alolite/pull/461
- chore(ci): enforce 1000-line file and 150-line clippy limits (stack 5/5) by @ngxccc in https://github.com/ngxccc/alolite/pull/515
- ci(guardrails): enforce mandatory E2E coverage on feat PRs by @ngxccc in https://github.com/ngxccc/alolite/pull/548
- ci(pr): enforce pull request title and template format check by @ngxccc in https://github.com/ngxccc/alolite/pull/549
- ci(docs): enable shared engineered-skills docs-lint action by @ngxccc in https://github.com/ngxccc/alolite/pull/550
- chore(harness): add full-app protocol capture and decode harness by @ngxccc in https://github.com/ngxccc/alolite/pull/552
- ci(pr): add feat E2E checklist item and run E2E gate on PR edits by @ngxccc in https://github.com/ngxccc/alolite/pull/558
- chore: remove legacy CLI aliases, updater fallback, and v1 shims by @ngxccc in https://github.com/ngxccc/alolite/pull/562
- chore(storage): remove legacy_history_db and fail closed on empty UIN by @ngxccc in https://github.com/ngxccc/alolite/pull/563

### Tests

- test(desktop): add Tauri mock harness and chat UI E2E specs (Tier 2) by @ngxccc in https://github.com/ngxccc/alolite/pull/545
- test(e2e): add opt-in live Zalo contract smoke suite and docs (Tier 3) by @ngxccc in https://github.com/ngxccc/alolite/pull/546

### Other Changes

- test(core): add hermetic CoreEngine E2E suite (Tier 1) by @ngxccc in https://github.com/ngxccc/alolite/pull/544

**Full Changelog**: https://github.com/ngxccc/alolite/compare/v0.6.3...v0.7.0

## 0.6.3 - 2026-12-12

<!-- Release notes generated using configuration in .github/release.yml at ab04e3248a45bb42cd4e488ba683baf7f645da05 -->

## What's Changed

### Bug Fixes

- fix(updater): prevent single-instance restart race and surface AppImage self-update errors by @ngxccc in https://github.com/ngxccc/alolite/pull/446
- security: remediate all 38 security audit findings (H-01..H-15, M-01..M-18, L-01..L-05) by @ngxccc in https://github.com/ngxccc/alolite/pull/447

### Refactors

- refactor(workspace): split alolite-core into 7 acyclic crates by @ngxccc in https://github.com/ngxccc/alolite/pull/448

**Full Changelog**: https://github.com/ngxccc/alolite/compare/v0.6.2...v0.6.3

## 0.6.2 - 2026-12-11

<!-- Release notes generated using configuration in .github/release.yml at 3565a7c004731b4233933cf427eaef58c2cb667f -->

## What's Changed

### Bug Fixes

- security: harden local MCP HTTP, temp uploads, log redaction, clipboard IPC, and tray-unload events by @ngxccc in https://github.com/ngxccc/alolite/pull/431

### Performance

- perf(packaging): reduce desktop bundle and AppImage size (multi-call MCP, dynamic ORT, opt-level s, zstd AppDir cleanup) by @ngxccc in https://github.com/ngxccc/alolite/pull/425
- perf(desktop-ui): split frontend chunks, lazy-load heavy modals, subset Inter font, and scope Babel plugin by @ngxccc in https://github.com/ngxccc/alolite/pull/426
- perf(memory): tray webview unload, mimalloc purging, memprof, and byte-budget media caches by @ngxccc in https://github.com/ngxccc/alolite/pull/427
- perf(bundle): on-demand dfn3 weights, zstd-19/lzma packaging, and opt-level z by @ngxccc in https://github.com/ngxccc/alolite/pull/428
- perf(core,desktop): gate specta behind typegen, shrink sqlite memory, and lazy-load composer by @ngxccc in https://github.com/ngxccc/alolite/pull/429
- perf: compress app_icon.ico, split vendor-ui, upgrade keyring 4.2 & zbus 6.6 by @ngxccc in https://github.com/ngxccc/alolite/pull/430
- perf(wave2): typing smoothness, idle SQLCipher churn, WS liveness watchdog & native zbus D-Bus by @ngxccc in https://github.com/ngxccc/alolite/pull/432
- perf(wave4): isolate sidebar typing/presence renders, lazy-load modals, bound video encoder queue & allowlist notification events by @ngxccc in https://github.com/ngxccc/alolite/pull/435
- perf(storage,media): SQLite v11 indexed client_msg_id + true LRU CAS disk cache by @ngxccc in https://github.com/ngxccc/alolite/pull/436
- perf(chat): virtualize ChatMessageList + persist Tiptap Composer across thread switches by @ngxccc in https://github.com/ngxccc/alolite/pull/437

### Refactors

- refactor(desktop): unify read-point sync seam, settings scope merge, and system theme IPC by @ngxccc in https://github.com/ngxccc/alolite/pull/438
- refactor(call): extract CallVideoStreamController and useCallVideoSurface by @ngxccc in https://github.com/ngxccc/alolite/pull/439
- refactor(call-media): extract VideoMediaSession, unify CaptureDspPipeline, remove dead VideoCallPipeline by @ngxccc in https://github.com/ngxccc/alolite/pull/440
- refactor(core): unify CacheWriteTracker cache mutations and add canonical ThreadKey by @ngxccc in https://github.com/ngxccc/alolite/pull/441
- refactor(core): collapse CoreEvent / CoreEventDto 1:1 mirror into single schema by @ngxccc in https://github.com/ngxccc/alolite/pull/442
- refactor(desktop): extract clipboard & window_shell, fold 8 void commands into CoreCommand, unify linux_dbus by @ngxccc in https://github.com/ngxccc/alolite/pull/443
- refactor(desktop): remove shallow shared/commands layer and move stateful flows into owning stores by @ngxccc in https://github.com/ngxccc/alolite/pull/444

### Maintenance

- ci(wave3): activate 92 dormant Rust tests & harden CI/CD workflows by @ngxccc in https://github.com/ngxccc/alolite/pull/433
- build(call_media): suppress expected openh264 stub warning on Windows by @ngxccc in https://github.com/ngxccc/alolite/pull/434

**Full Changelog**: https://github.com/ngxccc/alolite/compare/v0.6.1...v0.6.2

## 0.6.1 - 2026-12-10

<!-- Release notes generated using configuration in .github/release.yml at 4935b4b881cabb0cbcba705151737a03e9a2a610 -->

## What's Changed

### Features

- feat(packaging): consolidate Linux & Windows packaging into cargo xtask with verification tests by @ngxccc in https://github.com/ngxccc/alolite/pull/405
- feat(updater): implement end-to-end auto-update with AppImage target resolution, background coordinator, and desktop UX by @ngxccc in https://github.com/ngxccc/alolite/pull/406
- feat: add Linux memory tuning, offline link cleaner, and OS idle anti-peeking by @ngxccc in https://github.com/ngxccc/alolite/pull/407
- feat(call): add smooth gain ramp and 1ms lookahead peak limiter by @ngxccc in https://github.com/ngxccc/alolite/pull/408
- feat(call): add pure-Rust DeepFilterNet3 AI noise suppression by @ngxccc in https://github.com/ngxccc/alolite/pull/409
- feat: platform polish (media timer, teardown, HEIC, Linux theme) & Windows 1-1 call by @ngxccc in https://github.com/ngxccc/alolite/pull/410
- feat(call,ui): 1-1 video call IPC, camera selection, and floating video window (#198) by @ngxccc in https://github.com/ngxccc/alolite/pull/411
- feat(call): add gradual jitter buffer delay shedding in NetEq by @ngxccc in https://github.com/ngxccc/alolite/pull/412
- feat(privacy): add anonymise_file_names setting for outgoing attachments by @ngxccc in https://github.com/ngxccc/alolite/pull/413
- feat(core): add feature-gated memprof process memory diagnostics by @ngxccc in https://github.com/ngxccc/alolite/pull/414
- feat(call): add Windows Media Foundation camera enumeration and capture by @ngxccc in https://github.com/ngxccc/alolite/pull/415
- feat(call): add Windows Media Foundation H.264 MFT encoder and decoder by @ngxccc in https://github.com/ngxccc/alolite/pull/416
- feat(desktop): add --help, --version, and --print-data-dir CLI flags by @ngxccc in https://github.com/ngxccc/alolite/pull/417
- feat(core): unify session-based logs and add selective log cleanup by @ngxccc in https://github.com/ngxccc/alolite/pull/421
- feat(call): add native floating call PiP window for video and audio calls by @ngxccc in https://github.com/ngxccc/alolite/pull/423

### Bug Fixes

- fix(call): use typeRequest=3 for 1-1 video calls and extract zrtc_config SRTP key by @ngxccc in https://github.com/ngxccc/alolite/pull/418
- fix(call): include video extendData and render local camera preview by @ngxccc in https://github.com/ngxccc/alolite/pull/419
- fix(call): improve video resolution/bitrate, keyframe cadence, and add full-view by @ngxccc in https://github.com/ngxccc/alolite/pull/420

### Performance

- perf(video): binary IPC channel, HW MFT/NV12, worker isolation, and RTP pacing by @ngxccc in https://github.com/ngxccc/alolite/pull/422

### Refactors

- refactor(call_media): replace C++ webrtc-audio-processing with pure-Rust sonora by @ngxccc in https://github.com/ngxccc/alolite/pull/402

### Maintenance

- ci(linux): install libopenh264-dev alongside webrtc-audio-processing by @ngxccc in https://github.com/ngxccc/alolite/pull/400
- chore(build): use line-tables-only debuginfo for dev and test profiles by @ngxccc in https://github.com/ngxccc/alolite/pull/403
- chore(build): trim unused SQLite extensions and crate default features by @ngxccc in https://github.com/ngxccc/alolite/pull/404

### Documentation

- docs(readme): add sanitized UI screenshots by @ngxccc in https://github.com/ngxccc/alolite/pull/401

**Full Changelog**: https://github.com/ngxccc/alolite/compare/v0.6.0...v0.6.1

## 0.6.0 - 2026-12-08

<!-- Release notes generated using configuration in .github/release.yml at fd63416d8eb1a8107c2cce91919d3511d06231ef -->

## What's Changed

### Features

- feat(core,ui): add scanURL link safety check before opening URLs by @ngxccc in https://github.com/ngxccc/alolite/pull/308
- feat(sync,store): import Zalo PC .zl.zip backup archives with media (#253) by @ngxccc in https://github.com/ngxccc/alolite/pull/309
- feat(auth,ui): sync account privacy and 2FA settings (#295) by @ngxccc in https://github.com/ngxccc/alolite/pull/310
- feat(chat): support group admin delete and conversation delete anchors (#255) by @ngxccc in https://github.com/ngxccc/alolite/pull/311
- feat(core,ui): sync conversation labels with Zalo server by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/304
- feat(core,store): offline-first startup and conflict-safe mutation outbox by @ngxccc in https://github.com/ngxccc/alolite/pull/314
- feat(stickers): support animated sticker sprite sheets (#254) by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/300
- feat(core,protocol): sync zBusiness auto-reply rules with Zalo server (#294) by @ngxccc in https://github.com/ngxccc/alolite/pull/316
- feat(core,protocol): add Zalo Polls wire models, endpoints, and CoreCommand/CoreEvent by @ngxccc in https://github.com/ngxccc/alolite/pull/315
- feat(ui,chat): render interactive Zalo Poll cards and activity messages by @ngxccc in https://github.com/ngxccc/alolite/pull/319
- feat(chat,core): add Priority/Other conversation tabs via archivedchat (#256) by @ngxccc in https://github.com/ngxccc/alolite/pull/322
- feat(core,protocol): add zBusiness profile lookup, catalog/product APIs, and IPC by @ngxccc in https://github.com/ngxccc/alolite/pull/320
- feat(core,protocol): sync quick messages CRUD with Zalo server by @ngxccc in https://github.com/ngxccc/alolite/pull/321
- feat(ui): add Quick Messages CRUD + /keyword composer popup and zBusiness settings tab by @ngxccc in https://github.com/ngxccc/alolite/pull/324
- feat(chat,core): preserve recalled messages locally with indicator by @ngxccc in https://github.com/ngxccc/alolite/pull/323
- feat(chat): add unread-reaction jump button and remove duplicate typing toggle by @ngxccc in https://github.com/ngxccc/alolite/pull/326
- feat(chat,ui): parse and render rich message cards (location, e-card, OA, bank card) by @ngxccc in https://github.com/ngxccc/alolite/pull/342
- feat(chat,ui): render rich-text (rtf) formatting and add composer styling (#330) by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/347
- feat(desktop): unslop UI audit fixes, Cobalt brand accent, and single contacts search by @ngxccc in https://github.com/ngxccc/alolite/pull/352
- feat(chat,ui): persist per-thread unsent message drafts and show [Nháp] indicator by @ngxccc in https://github.com/ngxccc/alolite/pull/353
- feat(chat): add multi-select message mode (#331) by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/357
- feat(chat): add incoming typing indicator and privacy toggles (#335) by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/358
- feat(ui): add anti-peeking blur mode for sidebar and chat (#337) by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/355
- feat(core,ui): support group board notes, reminders, and pinned topics (#297) by @ngxccc in https://github.com/ngxccc/alolite/pull/348
- feat(core,ui): add 1:1 reminders and personal todos in InfoDrawer (#297) by @ngxccc in https://github.com/ngxccc/alolite/pull/349
- feat(desktop,ui): add cross-platform region screenshot capture and Ctrl+Alt+S shortcut by @ngxccc in https://github.com/ngxccc/alolite/pull/343
- feat(ui): add built-in canvas annotation editor for screenshots and images by @ngxccc in https://github.com/ngxccc/alolite/pull/344
- feat(desktop,ui): add cross-platform on-device OCR for screenshots by @ngxccc in https://github.com/ngxccc/alolite/pull/345

### Bug Fixes

- fix(auth,ui): unblock QR login finalization and surface auth failures by @ngxccc in https://github.com/ngxccc/alolite/pull/312
- fix(chat,protocol): stop defaulting peer presence to online by @ngxccc in https://github.com/ngxccc/alolite/pull/313
- fix(desktop): use synchronous main with tauri::async_runtime::set by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/325
- fix(chat,core): fix reply quote sync, auto-focus composer, and hover background by @ngxccc in https://github.com/ngxccc/alolite/pull/354
- fix(ui): register Windows AUMID and suspend active thread when closed to tray by @ngxccc in https://github.com/ngxccc/alolite/pull/351
- fix(desktop): use XDG themed app_icon and ImagePath fallback on Linux by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/356
- fix(ci): bundle WebKitGTK and GTK3 runtime libs in Linux AppImage by @ngxccc in https://github.com/ngxccc/alolite/pull/378
- fix(ui): restore uint8ArrayToBase64 export used by OCR modal by @ngxccc in https://github.com/ngxccc/alolite/pull/383
- fix(core,ui): filter dissolved groups, exclude hidden unread, and add app reset by @ngxccc in https://github.com/ngxccc/alolite/pull/397

### Performance

- perf(core,build): serialize OS keyring ops on bounded worker and optimize dev codec/crypto crates by @ngxccc in https://github.com/ngxccc/alolite/pull/393
- perf(ui): add active thread window budget, inactive thread eviction, and threadGeneration by @ngxccc in https://github.com/ngxccc/alolite/pull/394
- perf(build,bench): enable fat LTO release profile and add active-window navigation benchmarks by @ngxccc in https://github.com/ngxccc/alolite/pull/395

### Refactors

- refactor(core,ui): typed core errors, explicit event stages, and architecture guardrails by @ngxccc in https://github.com/ngxccc/alolite/pull/359
- refactor(core,ui): typed CoreErrorReason with params interpolation and product.rs migration by @ngxccc in https://github.com/ngxccc/alolite/pull/361
- refactor(core): extract frontend error-dictionary and migrate protocol/business errors (ratchet 114 -> 87) by @ngxccc in https://github.com/ngxccc/alolite/pull/362
- refactor(core): migrate social, session, sync, and wire errors to CoreErrorReason (ratchet 62 -> 33) by @ngxccc in https://github.com/ngxccc/alolite/pull/370
- refactor(core): eliminate remaining Vietnamese error constructors (ratchet 33 -> 0) by @ngxccc in https://github.com/ngxccc/alolite/pull/371
- refactor(core): close typed error pipeline and harden dispatch/constructor guardrails by @ngxccc in https://github.com/ngxccc/alolite/pull/373
- refactor(desktop): decompose chat composer into focused subcomponents and triggers hook by @ngxccc in https://github.com/ngxccc/alolite/pull/374
- refactor(core): split core/ipc.rs into focused submodules by @ngxccc in https://github.com/ngxccc/alolite/pull/375
- refactor(desktop): decompose threads-sidebar into search hook, header, search results, and thread row by @ngxccc in https://github.com/ngxccc/alolite/pull/376
- refactor(core): split core/engine/sync_pipeline.rs into focused submodules by @ngxccc in https://github.com/ngxccc/alolite/pull/377
- refactor(core): split core/engine/store_handle.rs into focused submodules by @ngxccc in https://github.com/ngxccc/alolite/pull/379
- refactor(desktop): prune legacy internal APIs and dead exports by @ngxccc in https://github.com/ngxccc/alolite/pull/380
- refactor(core): prune dead pre-Tauri and superseded internal APIs by @ngxccc in https://github.com/ngxccc/alolite/pull/381
- refactor(core): prune dead protocol and call internal APIs by @ngxccc in https://github.com/ngxccc/alolite/pull/382
- refactor(core): deduplicate ws_ingest stale outcome, offline outbox enqueue, and thread summary sync by @ngxccc in https://github.com/ngxccc/alolite/pull/384
- refactor(arch): migrate TS/TSX guardrails and TS comment check to TypeScript AST by @ngxccc in https://github.com/ngxccc/alolite/pull/385
- refactor(arch): migrate Rust guardrails and Rust comment check to Tree-sitter AST by @ngxccc in https://github.com/ngxccc/alolite/pull/386
- refactor(ui): decompose user-profile-modal and shared/domain/threads into focused submodules by @ngxccc in https://github.com/ngxccc/alolite/pull/388
- refactor(core,desktop): split state/notifications and threads/mutations into focused submodules by @ngxccc in https://github.com/ngxccc/alolite/pull/389
- refactor(core): split call_media/engine and messaging/send into focused submodules by @ngxccc in https://github.com/ngxccc/alolite/pull/390
- refactor(core,ui,checks): deduplicate shared helpers and enforce AST anti-duplication guards by @ngxccc in https://github.com/ngxccc/alolite/pull/391
- refactor(core,checks): consolidate http url helpers, add AST rules, and remove legacy hidden PIN migration by @ngxccc in https://github.com/ngxccc/alolite/pull/392
- refactor(ui,checks): separate frontend types and constants into dedicated files with AST guard by @ngxccc in https://github.com/ngxccc/alolite/pull/396
- refactor(core): separate types and constants in heavy Rust modules by @ngxccc in https://github.com/ngxccc/alolite/pull/398

### Maintenance

- chore(harness): add QC Gates and drop area dropdown in issue templates by @ngxccc in https://github.com/ngxccc/alolite/pull/318
- ci(linux): upgrade CI container and GitHub Actions runners to Ubuntu 24.04 by @ngxccc in https://github.com/ngxccc/alolite/pull/387

### Documentation

- docs(re-notes): document ZaloCap helper IPC, annotation UX, and ZOCRPIP1 OCR protocol by @ngxccc in https://github.com/ngxccc/alolite/pull/261
- docs(re-notes): document multi-device call sync, screen-share signaling, and rich card schemas by @ngxccc in https://github.com/ngxccc/alolite/pull/263
- docs(re-notes): document animated sticker sprites, delete anchors, and priority/archived tabs by @ngxccc in https://github.com/ngxccc/alolite/pull/268
- docs(re-notes): document Zalo PC .zl.zip backup container format and key derivation by @ngxccc in https://github.com/ngxccc/alolite/pull/269
- docs(re-notes): add remaining RE specs for polls/board, business/scanURL, E2EE attachments, and labels/privacy by @ngxccc in https://github.com/ngxccc/alolite/pull/271

### Other Changes

- refactor(core): migrate protocol/messaging errors to CoreErrorReason (ratchet 87 -> 62) by @ngxccc in https://github.com/ngxccc/alolite/pull/363

**Full Changelog**: https://github.com/ngxccc/alolite/compare/v0.5.0...v0.6.0

## 0.5.0 - 2026-12-05

<!-- Release notes generated using configuration in .github/release.yml at b0719a3f0e74adc50946a544c492e7b21304d3ee -->

## What's Changed

### Features

- feat(core,mcp): implement OS-local IPC server/bridge and single-owner lock per data_dir by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/240
- feat(desktop): canonical host events, non-blocking projections, and bootstrap buffer by @ngxccc in https://github.com/ngxccc/alolite/pull/251
- feat(core): integrate OpenH264 encode/decode, camera capture, and ZRTC video pipeline by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/250
- feat(mcp,core): attach alolite-mcp to GUI CoreEngine or host headless sync loops by @ngxccc in https://github.com/ngxccc/alolite/pull/277

### Bug Fixes

- fix(harness): strip only #[cfg(test)] items in rust-boundaries scanner by @ngxccc in https://github.com/ngxccc/alolite/pull/241
- fix(store): unify StoreHandle pool, write_lock, and Sync V2 transaction by @ngxccc in https://github.com/ngxccc/alolite/pull/242
- fix(core): add narrow cursor gate, monotonic poll/thread merges, and EngineLifecycle by @ngxccc in https://github.com/ngxccc/alolite/pull/243
- fix(notifications): fix Linux notification icon, appname, empty action, and add avatar option by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/245
- fix(ipc): classify CoreErrorDto codes, fix dead .catch() wrappers, and guard DeepLinkAction contract by @ngxccc in https://github.com/ngxccc/alolite/pull/249
- fix(ci): deny dead_code and unused rustc lints across workspace by @ngxccc in https://github.com/ngxccc/alolite/pull/298
- fix(store): assert cache_path exists in thread_cache test on Windows by @ngxccc in https://github.com/ngxccc/alolite/pull/305

### Performance

- Perf(core): spawn blocking thumbnails by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/235
- perf(core): add Semaphore-bounded media download pipeline with CAS disk cache by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/238
- perf(ui,core): serve media and stickers via Tauri asset protocol by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/239
- perf(desktop): add atomic media URL selector, threadsById index, and coarse-selector guardrail by @ngxccc in https://github.com/ngxccc/alolite/pull/265
- perf(core,store): add FTS5 virtual table with Vietnamese diacritic-folding search by @ngxccc in https://github.com/ngxccc/alolite/pull/264
- perf(core,store): switch history pagination to cursor-based queries (#204) by @ngxccc in https://github.com/ngxccc/alolite/pull/270
- perf(store): cache SQLite hot paths, batch upserts, and stream thread cache by @ngxccc in https://github.com/ngxccc/alolite/pull/301
- perf(ui): optimize mention parsing, thread updates, and modal chunking by @ngxccc in https://github.com/ngxccc/alolite/pull/299
- perf(net): eliminate O(N^2) merges and hot-path allocations in protocol by @ngxccc in https://github.com/ngxccc/alolite/pull/302
- perf(core): elide redundant cache writes, thread clones, and media renders by @ngxccc in https://github.com/ngxccc/alolite/pull/303

### Refactors

- refactor(core): use sync Mutex for Session, offload disk I/O, isolate PrivacyPolicy, share links client by @ngxccc in https://github.com/ngxccc/alolite/pull/244
- refactor(desktop): evict tray/notification state from core and extract ThreadPolicyState by @ngxccc in https://github.com/ngxccc/alolite/pull/248
- refactor(desktop): enforce acyclic store DAG, extract host-sync, and promote shared domain utils by @ngxccc in https://github.com/ngxccc/alolite/pull/266
- refactor(desktop): split picker catalog store and modularize sticker picker tabs by @ngxccc in https://github.com/ngxccc/alolite/pull/274
- refactor(core): split engine call and threads modules into submodules by @ngxccc in https://github.com/ngxccc/alolite/pull/275
- refactor(core): deepen thread preferences, batched store patches, and sync effects by @ngxccc in https://github.com/ngxccc/alolite/pull/279
- refactor(store): deepen storage seams, transactions, and private temp files by @ngxccc in https://github.com/ngxccc/alolite/pull/280
- refactor(mcp): deepen backend, framing, HTTP, and local IPC seams by @ngxccc in https://github.com/ngxccc/alolite/pull/282
- refactor(net): extract Sans-I/O WsProtocolEngine from protocol/socket by @ngxccc in https://github.com/ngxccc/alolite/pull/281
- refactor(store): encapsulate conn, batch cache patches, and scope cache lock by @ngxccc in https://github.com/ngxccc/alolite/pull/283
- refactor(core): unify account teardown, idempotent expiry, and media seams by @ngxccc in https://github.com/ngxccc/alolite/pull/284
- refactor(ui): deepen desktop runtime, thread projection, and session lifecycle by @ngxccc in https://github.com/ngxccc/alolite/pull/285
- refactor(ui): unify hidden-chat PIN flow and thread visibility domain by @ngxccc in https://github.com/ngxccc/alolite/pull/286
- refactor(ui): unify message bubble classification and shared media extraction by @ngxccc in https://github.com/ngxccc/alolite/pull/287
- refactor(ui): extract sticker and GIF picker catalog projection and feed state machine by @ngxccc in https://github.com/ngxccc/alolite/pull/288

### Maintenance

- ci: optimize Docker image, Rust setup, caching, and job parallelism by @ngxccc in https://github.com/ngxccc/alolite/pull/246
- chore(benchmarks): add perf harness and v0.5.0 before/after report by @ngxccc in https://github.com/ngxccc/alolite/pull/306

### Documentation

- docs(re-notes): add clean-room ZaloCall architecture, local IPC, and media pipeline spec by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/247
- docs(adr): document single-owner CoreEngine local IPC and lock/election protocol by @ngxccc in https://github.com/ngxccc/alolite/pull/278

**Full Changelog**: https://github.com/ngxccc/alolite/compare/v0.4.1...v0.5.0

## 0.4.1 - 2026-12-04

<!-- Release notes generated using configuration in .github/release.yml at 68a9d57d258da8d17e7d42b45f8d1c7c518282f9 -->

## What's Changed

### Features

- feat(desktop): add system tray, unread badge, minimize-to-tray, and --start-hidden by @ngxccc in https://github.com/ngxccc/alolite/pull/225
- feat(desktop): register zalo:// deep-link handler with single-instance IPC by @ngxccc in https://github.com/ngxccc/alolite/pull/230
- feat(desktop): persist and restore window geometry with window-state by @ngxccc in https://github.com/ngxccc/alolite/pull/231
- feat(desktop): send native OS notifications for live WS messages and calls by @ngxccc in https://github.com/ngxccc/alolite/pull/234

### Bug Fixes

- fix(ui): disable default browser context menu on non-input areas by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/222
- fix(ui): parse and render multi: composite group avatars by @ngxccc in https://github.com/ngxccc/alolite/pull/226
- fix(chat,ui): sync, display, and edit contact alias names by @ngxccc in https://github.com/ngxccc/alolite/pull/224
- fix(chat): persist delete-for-me removal in thread cache and prevent resurrection by @ngxccc in https://github.com/ngxccc/alolite/pull/227

### Performance

- perf(store): enable SQLite WAL pragmas and separate read/write connection pool by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/229

### Maintenance

- ci(ci): add issue self-assign and maintainer triage workflows by @ngxccc in https://github.com/ngxccc/alolite/pull/232

**Full Changelog**: https://github.com/ngxccc/alolite/compare/v0.4.0...v0.4.1

## 0.4.0 - 2026-12-04

<!-- Release notes generated using configuration in .github/release.yml at 25692702e1fa143ad3107df4603a38ebdb35d2df -->

## What's Changed

### Features

- feat(core,ui): auto-sync phone messages after login and hydrate synced threads by @ngxccc in https://github.com/ngxccc/alolite/pull/133
- feat(social): fetch and display incoming, outgoing, and recommended friends by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/130
- feat(core): rename HTTP dump flags and add opt-in rotated --log-file by @ngxccc in https://github.com/ngxccc/alolite/pull/140
- feat(core,ui): enable default desktop log file, panic hook, and diagnostic export by @ngxccc in https://github.com/ngxccc/alolite/pull/176
- feat(core): support outbound group mentionInfo in send, quote, and link by @ngxccc in https://github.com/ngxccc/alolite/pull/180
- feat(ui): add @mention and @all suggestion popup in group chat composer by @ngxccc in https://github.com/ngxccc/alolite/pull/181
- feat(media): fetch owned sticker packs and V2 suggest keyword matching by @ngxccc in https://github.com/ngxccc/alolite/pull/209
- feat(core,auth): store local master key in OS Keyring and encrypt session secrets by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/213
- feat(core,store): encrypt local SQLite history DB with SQLCipher and migrate existing DBs by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/214
- feat(core,ui): support searching and sending GIFs in chat by @ngxccc in https://github.com/ngxccc/alolite/pull/218

### Bug Fixes

- fix(core): handle QR refresh and chatUid-only confirm response by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/126
- fix(auth,ui): auto-reload QR on rejection 18010 and fix login loading state by @ngxccc in https://github.com/ngxccc/alolite/pull/132
- fix(ui): constrain chat bubble width and wrap long unbreakable text by @ngxccc in https://github.com/ngxccc/alolite/pull/169
- fix(ui,sync,auth): dim phone-sync steps 2 and 3 and show friendly error by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/172
- fix(core): isolate multi-account storage, cookies, and background sync by @ngxccc in https://github.com/ngxccc/alolite/pull/175
- fix(ui): highlight @mention segments inside message bubbles by @ngxccc in https://github.com/ngxccc/alolite/pull/174
- fix(chat): delete conversation locally and propagate failure on CoreEngine::delete_thread by @ngxccc in https://github.com/ngxccc/alolite/pull/173
- fix(auth): stop premature QR regeneration loop on polling error_code 18012 by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/168
- fix(core): persist and hydrate message mentions in SQLite cache and BinNet sync by @ngxccc in https://github.com/ngxccc/alolite/pull/177
- fix(chat,ui): prompt for PIN when hiding and reveal hidden chats on PIN search by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/156
- fix(chat,protocol): fix unmute action/duration and add mute duration presets by @ngxccc in https://github.com/ngxccc/alolite/pull/217
- fix(chat): sync server pinned conversations on bootstrap, refresh, and realtime controls by @ngxccc in https://github.com/ngxccc/alolite/pull/219

### Refactors

- refactor(core,ui): add PhoneSyncStage, CoreErrorCode, AuthFailureReason, and i18n map by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/137
- refactor(core): unify tagged logging, decouple --dev, and migrate all call sites by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/135
- refactor(core,auth): derive ZeroizeOnDrop and redact Debug on session structs by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/212

### Maintenance

- chore(harness): expand oxfmt and pre-commit checks to config files by @ngxccc in https://github.com/ngxccc/alolite/pull/124
- chore(harness): align release notes, Makefile clean, and JS deps by @ngxccc in https://github.com/ngxccc/alolite/pull/125
- chore(harness): enforce minimal comment hygiene and modularize checks by @ngxccc in https://github.com/ngxccc/alolite/pull/128
- chore(harness): add cross-platform local data cleanup script by @ngxccc in https://github.com/ngxccc/alolite/pull/134
- chore(core): migrate chrono to jiff and configure audit.toml by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/136
- ci(ci): optimize workflow triggers and job execution with path filtering by @ngxccc in https://github.com/ngxccc/alolite/pull/138
- ci(ci): migrate dependency auditing from cargo-audit to cargo-deny by @ngxccc in https://github.com/ngxccc/alolite/pull/163
- chore(ci): enforce strict workspace clippy error-handling lints by @ngxccc in https://github.com/ngxccc/alolite/pull/216
- chore(docs,ci): remove mdbook setup and docs workflow by @ngxccc in https://github.com/ngxccc/alolite/pull/220

### Documentation

- docs(docs): fix README formatting and bump example to v0.3.0 by @ngxccc in https://github.com/ngxccc/alolite/pull/123
- docs(docs): unslop repository documentation and sync API standard by @ngxccc in https://github.com/ngxccc/alolite/pull/164
- docs(docs): document sticker owned packs and suggest keywords specs by @ngxccc in https://github.com/ngxccc/alolite/pull/210
- docs(re): document hiddenconvers PIN sync and WS 601/621 by @Ming2k8-Coder in https://github.com/ngxccc/alolite/pull/211

### Other Changes

- docs(harness): standardize status:needs-split label across guides by @ngxccc in https://github.com/ngxccc/alolite/pull/165

## New Contributors

- @Ming2k8-Coder made their first contribution in https://github.com/ngxccc/alolite/pull/126

**Full Changelog**: https://github.com/ngxccc/alolite/compare/v0.3.0...v0.4.0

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
