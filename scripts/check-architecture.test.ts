import { describe, expect, it } from "bun:test";
import path from "node:path";
import {
  evaluateAgentsDocPointers,
  evaluateCrossFeatureImports,
  evaluateCrossPlatformPackageScripts,
  evaluateGithubYamlHygiene,
  evaluateIpcStrictDispatch,
  evaluateRustLineRules,
  evaluateWorkspaceManifests,
  runAllArchitectureChecks,
} from "./check-architecture.ts";

const REPO_ROOT = path.resolve(import.meta.dir, "..");

describe("check-architecture guardrails", () => {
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

  it("catches blocking autoreply/file reads on Tauri command thread", () => {
    const hits = evaluateRustLineRules(
      "tauri-command-blocking-read",
      "commands.rs",
      "pub fn get_autoreply_rules() -> Result<Vec<AutoReplyRule>, String> { Ok(load_autoreply_rules()) }",
      [{ pattern: "load_autoreply_rules", message: "use CoreEngine cache" }],
    );
    expect(hits.length).toBe(1);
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

  it("rejects nonexistent backticked docs/*.md pointers in AGENTS.md and accepts real paths", () => {
    const redHits = evaluateAgentsDocPointers(
      REPO_ROOT,
      "AGENTS.md",
      "Read `docs/ROADMAP.md` and `docs/standards/*.md` before coding.",
    );
    expect(redHits.length).toBe(1);
    expect(redHits[0]?.rule).toBe("agents-doc-pointers");
    expect(redHits[0]?.message).toContain("docs/ROADMAP.md");

    const greenHits = evaluateAgentsDocPointers(
      REPO_ROOT,
      "AGENTS.md",
      "Read `docs/standards/code-review.md` and `docs/standards/*.md` before coding.",
    );
    expect(greenHits).toEqual([]);
  });

  it("passes cleanly on the live repository", () => {
    expect(runAllArchitectureChecks(REPO_ROOT)).toEqual([]);
  });
});
