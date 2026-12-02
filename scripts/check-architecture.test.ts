import { afterEach, describe, expect, it } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import {
  checkAppPathsBoundary,
  checkStoreHandleBoundary,
  checkTauriCommandBlockingReads,
  evaluateAgentsDocPointers,
  evaluateCrossFeatureImports,
  evaluateCrossPlatformPackageScripts,
  evaluateGithubYamlHygiene,
  evaluateIpcStrictDispatch,
  evaluateReNotesCleanRoom,
  evaluateReNotesIndexCoverage,
  evaluateRustLineRules,
  evaluateWorkspaceManifests,
  runAllArchitectureChecks,
} from "./check-architecture.ts";

const REPO_ROOT = path.resolve(import.meta.dir, "..");
const tempRepos: string[] = [];

afterEach(() => {
  while (tempRepos.length > 0) {
    const dir = tempRepos.pop();
    if (dir) rmSync(dir, { recursive: true, force: true });
  }
});

describe("check-architecture guardrails", () => {
  it("checks StoreHandle boundaries in core/engine, bin/alolite-mcp.rs, and alolite-desktop/src while exempting store_handle.rs and tests.rs", () => {
    const fakeRepo = mkdtempSync(path.join(tmpdir(), "alolite-arch-"));
    tempRepos.push(fakeRepo);
    mkdirSync(path.join(fakeRepo, "crates/alolite-core/src/core/engine"), { recursive: true });
    mkdirSync(path.join(fakeRepo, "crates/alolite-core/src/bin"), { recursive: true });
    mkdirSync(path.join(fakeRepo, "crates/alolite-desktop/src"), { recursive: true });

    writeFileSync(
      path.join(fakeRepo, "crates/alolite-core/src/core/engine/threads.rs"),
      "let _ = MessageStore::open(&db);\n",
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-core/src/core/engine/store_handle.rs"),
      "let _ = MessageStore::open(&db);\n",
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-core/src/core/engine/tests.rs"),
      "let _ = MessageStore::open(&db);\n",
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-core/src/bin/alolite-mcp.rs"),
      "let _ = alolite_core::storage::db_path_for_account(&uin);\n",
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-desktop/src/commands.rs"),
      "let _ = MessageStore::open(&db);\n",
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-desktop/src/main.rs"),
      [
        "use alolite_core::{data_dir, logger, storage, CoreEngine};",
        "let _ = storage::load_threads_cache(&paths, uin);",
        "storage::load_history_into_threads(&db, &mut threads, 50);",
      ].join("\n"),
    );

    const hits = checkStoreHandleBoundary(fakeRepo);
    expect(hits.map((h) => h.location)).toEqual([
      "crates/alolite-core/src/core/engine/threads.rs:1",
      "crates/alolite-core/src/bin/alolite-mcp.rs:1",
      "crates/alolite-core/src/bin/alolite-mcp.rs:1",
      "crates/alolite-desktop/src/commands.rs:1",
      "crates/alolite-desktop/src/main.rs:1",
      "crates/alolite-desktop/src/main.rs:2",
      "crates/alolite-desktop/src/main.rs:3",
    ]);
  });

  it("catches historical StoreHandle bypasses while ignoring comments and #[cfg(test)]", () => {
    const sample = [
      "// db_path_for_account in comment is fine",
      "let db = db_path_for_account(&uin);",
      "let _ = MessageStore::open(&db);",
      "#[cfg(test)]",
      "mod tests {",
      '  let _ = MessageStore::open(":memory:");',
      "}",
    ].join("\n");

    const hits = evaluateRustLineRules("store-handle-boundary", "threads.rs", sample, [
      { pattern: "db_path_for_account", message: "use StoreHandle" },
      { pattern: "MessageStore::open", message: "use StoreHandle" },
    ]);

    expect(hits.length).toBe(2);
    expect(hits[0]?.location).toBe("threads.rs:2");
    expect(hits[1]?.location).toBe("threads.rs:3");
  });

  it("catches protocol/storage boundary leaks and ignores doc comments", () => {
    const protoSample = [
      "//! Keeps protocol/ free of rusqlite",
      "use rusqlite::Connection;",
      "use crate::storage::MessageStore;",
    ].join("\n");

    const protoHits = evaluateRustLineRules(
      "protocol-storage-purity",
      "protocol/sync/mod.rs",
      protoSample,
      [
        { pattern: "rusqlite", message: "no rusqlite" },
        { pattern: "crate::storage", message: "no storage" },
      ],
    );
    expect(protoHits.length).toBe(2);

    const storageHits = evaluateRustLineRules(
      "protocol-storage-purity",
      "storage/sync_ingest.rs",
      "use crate::protocol::session::Session;",
      [{ pattern: "crate::protocol::session", message: "no session" }],
    );
    expect(storageHits.length).toBe(1);
  });

  it("catches blocking autoreply/file reads and writes across all alolite-desktop/src files", () => {
    const hits = evaluateRustLineRules(
      "tauri-command-blocking-read",
      "commands.rs",
      "pub fn get_autoreply_rules() -> Result<Vec<AutoReplyRule>, String> { Ok(load_autoreply_rules()) }",
      [{ pattern: "load_autoreply_rules", message: "use CoreEngine cache" }],
    );
    expect(hits.length).toBe(1);

    const fakeRepo = mkdtempSync(path.join(tmpdir(), "alolite-desktop-io-"));
    tempRepos.push(fakeRepo);
    mkdirSync(path.join(fakeRepo, "crates/alolite-desktop/src"), { recursive: true });
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-desktop/src/main.rs"),
      [
        "session.load_or_init_device_identity(paths.device_file());",
        "let _ = session.load_from_file(paths.session_file());",
        "let _ = AppSettings::load(paths.settings_file());",
      ].join("\n"),
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-desktop/src/commands.rs"),
      [
        "let _ = alolite_core::core::stickers::export_custom_stickers_template(&dest);",
        "let _ = std::fs::create_dir_all(&p);",
        'let _ = std::fs::write(&p, b"x");',
        "let _ = state.engine.export_custom_stickers_template().await;",
      ].join("\n"),
    );

    const desktopHits = checkTauriCommandBlockingReads(fakeRepo);
    expect(desktopHits.map((h) => h.location)).toEqual([
      "crates/alolite-desktop/src/commands.rs:1",
      "crates/alolite-desktop/src/commands.rs:2",
      "crates/alolite-desktop/src/commands.rs:3",
      "crates/alolite-desktop/src/main.rs:1",
      "crates/alolite-desktop/src/main.rs:2",
      "crates/alolite-desktop/src/main.rs:3",
    ]);
  });

  it("catches cross-feature component imports while allowing same-feature imports", () => {
    const bad =
      'import { startIncomingRingtone } from "@/features/call/components/incoming-call-modal";';
    const good = 'import { startIncomingRingtone } from "@/shared/lib/ringtone";';
    const same = 'import { SettingCard } from "@/features/settings/components/primitives";';

    expect(evaluateCrossFeatureImports("call-tab.tsx", bad, "settings").length).toBe(1);
    expect(evaluateCrossFeatureImports("call-tab.tsx", good, "settings").length).toBe(0);
    expect(evaluateCrossFeatureImports("call-tab.tsx", same, "settings").length).toBe(0);
  });

  it("catches duplicate devDependencies and stale desktop lockfiles", () => {
    const rootPkg = JSON.stringify({ devDependencies: { oxlint: "^1.93.0", oxfmt: "^0.78.0" } });
    const desktopPkg = JSON.stringify({ devDependencies: { oxlint: "^1.93.0", vite: "^8.3.7" } });

    const hits = evaluateWorkspaceManifests(rootPkg, desktopPkg, true);
    expect(hits.length).toBe(2);
    expect(hits.some((h) => h.location === "apps/desktop/bun.lock")).toBe(true);
    expect(hits.some((h) => h.message.includes("oxlint"))).toBe(true);
  });

  it("catches swallowed dispatch() on strict CoreCommand wrappers", () => {
    const brokenIpc = `
      pinThread: (id: string, g: boolean, pin: boolean) => dispatch({ type: "PinThread" }),
      muteThread: () => dispatchStrict({ type: "MuteThread" }),
      hideThread: () => dispatchStrict({ type: "HideThread" }),
      saveAutoreplyRules: () => dispatchStrict({ type: "SaveAutoreplyRules" }),
      startCall: () => dispatchStrict({ type: "StartCall" }),
      startCallMicTest: () => dispatchStrict({ type: "StartCallMicTest" }),
    `;
    const hits = evaluateIpcStrictDispatch("ipc.ts", brokenIpc);
    expect(hits.length).toBe(1);
    expect(hits[0]?.message).toContain("pinThread");
  });

  it("rejects negated globs inside any-glob-to-any-file in labeler.yml and accepts all-globs-to-any-file", () => {
    const brokenLabeler = `
area:core:
  - changed-files:
      - any-glob-to-any-file:
          - "crates/**"
          - "!crates/**/docs/**"
`;
    const redHits = evaluateGithubYamlHygiene(".github/labeler.yml", brokenLabeler);
    expect(redHits.length).toBe(1);
    expect(redHits[0]?.rule).toBe("github-yaml-hygiene");
    expect(redHits[0]?.message).toContain("all-globs-to-any-file");

    const fixedLabeler = `
area:core:
  - changed-files:
      - all-globs-to-any-file:
          - "crates/**"
          - "!crates/**/docs/**"
`;
    expect(evaluateGithubYamlHygiene(".github/labeler.yml", fixedLabeler)).toEqual([]);
  });

  it("rejects unguarded $(command -v ...) written to GITHUB_ENV in actions and accepts RUNNER_OS guards", () => {
    const brokenAction = `
runs:
  using: "composite"
  steps:
    - name: Configure sccache
      shell: bash
      run: |
        if command -v sccache >/dev/null 2>&1; then
          echo "SCCACHE_PATH=$(command -v sccache)" >> "$GITHUB_ENV"
        fi
`;
    const redHits = evaluateGithubYamlHygiene(
      ".github/actions/setup-rust/action.yml",
      brokenAction,
    );
    expect(redHits.length).toBe(1);
    expect(redHits[0]?.rule).toBe("github-yaml-hygiene");
    expect(redHits[0]?.message).toContain("RUNNER_OS");

    const fixedAction = `
runs:
  using: "composite"
  steps:
    - name: Configure sccache
      shell: bash
      run: |
        if [ "\${RUNNER_OS:-}" != "Windows" ] && command -v sccache >/dev/null 2>&1; then
          echo "SCCACHE_PATH=$(command -v sccache)" >> "$GITHUB_ENV"
        fi
`;
    expect(evaluateGithubYamlHygiene(".github/actions/setup-rust/action.yml", fixedAction)).toEqual(
      [],
    );
  });

  it("rejects POSIX ./*.sh lifecycle hooks in package.json and accepts bun TS hooks", () => {
    const brokenPkg = JSON.stringify({
      scripts: { prepare: "./scripts/setup-git-hooks.sh" },
    });
    const redHits = evaluateCrossPlatformPackageScripts("package.json", brokenPkg);
    expect(redHits.length).toBe(1);
    expect(redHits[0]?.rule).toBe("cross-platform-package-scripts");
    expect(redHits[0]?.message).toContain("scripts.prepare");

    const fixedPkg = JSON.stringify({
      scripts: { prepare: "bun scripts/setup-git-hooks.ts" },
    });
    expect(evaluateCrossPlatformPackageScripts("package.json", fixedPkg)).toEqual([]);
  });

  it("rejects nonexistent backticked docs/*.md and re-notes/*.md pointers in AGENTS.md and accepts real paths", () => {
    const redHits = evaluateAgentsDocPointers(
      REPO_ROOT,
      "AGENTS.md",
      "Read `docs/ROADMAP.md`, `re-notes/01-login.md`, and `docs/standards/*.md` before coding.",
    );
    expect(redHits.length).toBe(2);
    expect(redHits[0]?.rule).toBe("agents-doc-pointers");
    expect(redHits[0]?.message).toContain("docs/ROADMAP.md");
    expect(redHits[1]?.message).toContain("re-notes/01-login.md");

    const greenHits = evaluateAgentsDocPointers(
      REPO_ROOT,
      "AGENTS.md",
      "Read `docs/standards/code-review.md`, `re-notes/README.md`, and `re-notes/specs/*.md` before coding.",
    );
    expect(greenHits).toEqual([]);
  });

  it("enforces clean-room IP, secret, language, placement, and path rules on re-notes/", () => {
    expect(evaluateReNotesCleanRoom(REPO_ROOT, "re-notes/03-diary.md", "# Old Diary").length).toBe(
      1,
    );

    const dirtySpec = [
      "Bad First Line",
      "```js",
      "setAppCookie(zpw_sek);",
      "```",
      "See compact-app-pc.cfeba43a9a8e4e40dda3.js @15107307 and ev_11f283c23d.",
      "zpw_sek=abcdefghijklmnopqrstuvwx",
      "Contact +84987654321 and read `crates/alolite-core/src/missing.rs`.",
      "Ghi chú tiếng Việt chưa dịch.",
    ].join("\n");

    const redHits = evaluateReNotesCleanRoom(REPO_ROOT, "re-notes/specs/sample-spec.md", dirtySpec);
    expect(redHits.some((h) => h.message.includes("level-1 Markdown"))).toBe(true);
    expect(redHits.some((h) => h.message.includes("Clean-Room Compliance Notice"))).toBe(true);
    expect(redHits.some((h) => h.message.includes("forbidden code fence language `js`"))).toBe(
      true,
    );
    expect(redHits.some((h) => h.message.includes("bundle chunk hash"))).toBe(true);
    expect(redHits.some((h) => h.message.includes("offset"))).toBe(true);
    expect(redHits.some((h) => h.message.includes("evidence ID"))).toBe(true);
    expect(redHits.some((h) => h.message.includes("zpw_sek"))).toBe(true);
    expect(redHits.some((h) => h.message.includes("phone number"))).toBe(true);
    expect(redHits.some((h) => h.message.includes("Vietnamese prose"))).toBe(true);
    expect(redHits.some((h) => h.message.includes("does not exist on disk"))).toBe(true);

    const cleanSpec = [
      "# Sample Clean-Room Spec",
      "",
      "Domain: `sample-spec`",
      "Last verified: 2026-12-02",
      "Status: Ground-Truth Verified",
      "Evidence tags: **[O]** Observed in wire traffic.",
      "",
      "> **Clean-Room Compliance Notice (`docs/standards/compliance-and-ip.md`):** Wire schemas only.",
      "",
      'Placeholder phone `+84901234567`, quoted server string `"zpw_sek bị thiếu hoặc không đúng"`.',
      "Implemented in `crates/alolite-core/src/protocol/wire.rs`.",
    ].join("\n");

    expect(evaluateReNotesCleanRoom(REPO_ROOT, "re-notes/specs/sample-spec.md", cleanSpec)).toEqual(
      [],
    );
  });

  it("catches unindexed re-notes/specs/*.md files in re-notes/README.md", () => {
    const missingHits = evaluateReNotesIndexCoverage(
      "# Index\n- [Auth](specs/auth-and-session.md)\n",
      ["specs/auth-and-session.md", "specs/orphan.md"],
    );
    expect(missingHits.length).toBe(1);
    expect(missingHits[0]?.message).toContain("specs/orphan.md");
  });

  it("bans set_current_dir everywhere and raw relative storage literals outside data_dir.rs and test modules", () => {
    const fakeRepo = mkdtempSync(path.join(tmpdir(), "alolite-app-paths-"));
    tempRepos.push(fakeRepo);
    mkdirSync(path.join(fakeRepo, "crates/alolite-core/src/common"), { recursive: true });
    mkdirSync(path.join(fakeRepo, "crates/alolite-core/src/core/engine"), { recursive: true });
    mkdirSync(path.join(fakeRepo, "crates/alolite-core/src/storage"), { recursive: true });
    mkdirSync(path.join(fakeRepo, "crates/alolite-core/src/protocol/session"), { recursive: true });
    mkdirSync(path.join(fakeRepo, "crates/alolite-desktop/src"), { recursive: true });

    writeFileSync(
      path.join(fakeRepo, "crates/alolite-core/src/common/data_dir.rs"),
      [
        'pub const SESSION_FILE: &str = "session.json";',
        'pub fn bad() { let _ = std::env::set_current_dir("/tmp"); }',
        "#[cfg(test)]",
        "mod tests {",
        '  fn ok_test() { let _ = std::env::set_current_dir("/tmp"); }',
        "}",
      ].join("\n"),
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-core/src/storage/thread_cache.rs"),
      [
        '// "session.json" in comment is ignored',
        'let _ = std::fs::read_to_string("session.json");',
        'let _ = std::fs::read_to_string("threads_cache.json");',
        'let _ = std::fs::create_dir_all("accounts");',
      ].join("\n"),
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-core/src/protocol/session/transport.rs"),
      [
        'let _ = std::path::Path::new("dump");',
        'let _ = std::fs::create_dir_all("stickers_cache");',
        'let _ = std::fs::write("stickers_cache/k.png", b"");',
      ].join("\n"),
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-desktop/src/commands.rs"),
      [
        'let _ = std::fs::write("custom_stickers.json", "{}");',
        'eprintln!("! nạp session.json thất bại");',
      ].join("\n"),
    );
    writeFileSync(
      path.join(fakeRepo, "crates/alolite-core/src/core/engine/tests.rs"),
      'let _ = std::fs::read_to_string("zalo_history.db");\n',
    );

    const hits = checkAppPathsBoundary(fakeRepo);
    expect(hits.map((h) => h.location)).toEqual([
      "crates/alolite-core/src/common/data_dir.rs:2",
      "crates/alolite-core/src/protocol/session/transport.rs:1",
      "crates/alolite-core/src/protocol/session/transport.rs:2",
      "crates/alolite-core/src/protocol/session/transport.rs:3",
      "crates/alolite-core/src/storage/thread_cache.rs:2",
      "crates/alolite-core/src/storage/thread_cache.rs:3",
      "crates/alolite-core/src/storage/thread_cache.rs:4",
      "crates/alolite-desktop/src/commands.rs:1",
    ]);
  });

  it("passes cleanly on the live repository", () => {
    expect(runAllArchitectureChecks(REPO_ROOT)).toEqual([]);
  });
});
