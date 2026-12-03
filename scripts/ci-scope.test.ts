import { describe, expect, test } from "bun:test";
import {
  ALL_TRUE_CI_SCOPE,
  classifyChangedPaths,
  detectScopeFromGit,
  formatGithubOutput,
  parseNullDelimitedDiffPaths,
} from "./ci-scope.ts";

describe("parseNullDelimitedDiffPaths", () => {
  test("splits null-delimited paths and normalizes separators", () => {
    expect(parseNullDelimitedDiffPaths("crates\\alolite-core\\src\\lib.rs\0README.md\0")).toEqual([
      "crates/alolite-core/src/lib.rs",
      "README.md",
    ]);
  });

  test("returns empty array for empty diff", () => {
    expect(parseNullDelimitedDiffPaths("")).toEqual([]);
  });
});

describe("classifyChangedPaths", () => {
  test("fails closed to ALL_TRUE_CI_SCOPE on empty path list", () => {
    expect(classifyChangedPaths([])).toEqual(ALL_TRUE_CI_SCOPE);
  });

  test("triggers full CI on root manifests, lockfiles, CI workflow, or ci-scope self-change", () => {
    for (const file of [
      "Cargo.toml",
      "Cargo.lock",
      "package.json",
      "bun.lock",
      "bunfig.toml",
      ".oxfmtrc.json",
      ".cargo/config.toml",
      ".github/workflows/ci.yml",
      ".github/actions/setup-rust/action.yml",
      "scripts/ci-scope.ts",
      "scripts/ci-scope.test.ts",
    ]) {
      expect(classifyChangedPaths([file])).toEqual(ALL_TRUE_CI_SCOPE);
    }
  });

  test("core-only change skips frontend and runs core_mcp + desktop/windows + arch_check", () => {
    expect(
      classifyChangedPaths(["crates/alolite-core/src/protocol/social/friends.rs"]),
    ).toEqual({
      run_all: false,
      repo_checks: true,
      version_check: false,
      arch_check: true,
      scripts_check: false,
      format_check: false,
      core_mcp: true,
      frontend: false,
      desktop_check: true,
      windows_check: true,
    });
  });

  test("frontend-only change skips all Rust jobs", () => {
    expect(
      classifyChangedPaths(["apps/desktop/src/features/contacts/ContactsView.svelte"]),
    ).toEqual({
      run_all: false,
      repo_checks: true,
      version_check: false,
      arch_check: true,
      scripts_check: false,
      format_check: false,
      core_mcp: false,
      frontend: true,
      desktop_check: false,
      windows_check: false,
    });
  });

  test("desktop manifest change runs version_check, arch_check, desktop_check, and windows_check", () => {
    expect(classifyChangedPaths(["crates/alolite-desktop/tauri.conf.json"])).toEqual({
      run_all: false,
      repo_checks: true,
      version_check: true,
      arch_check: true,
      scripts_check: false,
      format_check: true,
      core_mcp: false,
      frontend: false,
      desktop_check: true,
      windows_check: true,
    });
  });

  test("docs-only change runs format_check and arch_check, skipping all build jobs", () => {
    expect(classifyChangedPaths(["docs/architecture.md"])).toEqual({
      run_all: false,
      repo_checks: true,
      version_check: false,
      arch_check: true,
      scripts_check: false,
      format_check: true,
      core_mcp: false,
      frontend: false,
      desktop_check: false,
      windows_check: false,
    });
  });

  test("assets-only change skips every job except changes and quality-gate", () => {
    expect(classifyChangedPaths(["assets/icon.png"])).toEqual({
      run_all: false,
      repo_checks: false,
      version_check: false,
      arch_check: false,
      scripts_check: false,
      format_check: false,
      core_mcp: false,
      frontend: false,
      desktop_check: false,
      windows_check: false,
    });
  });

  test("scripts change runs scripts_check, arch_check, and format_check", () => {
    expect(classifyChangedPaths(["scripts/clear-data.ts"])).toEqual({
      run_all: false,
      repo_checks: true,
      version_check: false,
      arch_check: true,
      scripts_check: true,
      format_check: true,
      core_mcp: false,
      frontend: false,
      desktop_check: false,
      windows_check: false,
    });
  });
});

describe("detectScopeFromGit", () => {
  test("fails closed when baseRef is empty or invalid", () => {
    expect(detectScopeFromGit("")).toEqual(ALL_TRUE_CI_SCOPE);
    expect(detectScopeFromGit("0000000000000000000000000000000000000000")).toEqual(
      ALL_TRUE_CI_SCOPE,
    );
  });
});

describe("formatGithubOutput", () => {
  test("formats key=value lines with trailing newline", () => {
    const out = formatGithubOutput(ALL_TRUE_CI_SCOPE);
    expect(out).toContain("run_all=true\n");
    expect(out).toContain("core_mcp=true\n");
    expect(out).toContain("windows_check=true\n");
    expect(out.endsWith("\n")).toBe(true);
  });
});