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
    const raw = "crates\\alolite-core\\src\\lib.rs\0README.md\0";
    expect(parseNullDelimitedDiffPaths(raw)).toEqual([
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

  test("triggers full CI on root manifests, lockfiles, CI, or ci-scope changes", () => {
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

  test("deepfilternet-only change skips frontend and runs Rust + desktop + arch checks", () => {
    const scope = classifyChangedPaths(["crates/alolite-deepfilternet/src/resample.rs"]);
    expect(scope).toEqual({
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

  test("core-only change skips frontend and runs Rust + arch checks", () => {
    const scope = classifyChangedPaths(["crates/alolite-core/src/protocol/social/friends.rs"]);
    expect(scope).toEqual({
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

  test("xtask-only change runs core_mcp and arch checks without frontend or desktop", () => {
    const scope = classifyChangedPaths(["crates/xtask/src/linux.rs"]);
    expect(scope).toEqual({
      run_all: false,
      repo_checks: true,
      version_check: false,
      arch_check: true,
      scripts_check: false,
      format_check: false,
      core_mcp: true,
      frontend: false,
      desktop_check: false,
      windows_check: false,
    });
  });

  test("frontend-only change skips all Rust jobs", () => {
    const scope = classifyChangedPaths(["apps/desktop/src/features/contacts/ContactsView.svelte"]);
    expect(scope).toEqual({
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

  test("desktop manifest change runs version, arch, desktop, and windows checks", () => {
    const scope = classifyChangedPaths(["crates/alolite-desktop/tauri.conf.json"]);
    expect(scope).toEqual({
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

  test("docs-only change runs format and arch checks, skipping build jobs", () => {
    const scope = classifyChangedPaths(["docs/architecture.md"]);
    expect(scope).toEqual({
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
    const scope = classifyChangedPaths(["assets/icon.png"]);
    expect(scope).toEqual({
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

  test("scripts change runs scripts, arch, and format checks", () => {
    const scope = classifyChangedPaths(["scripts/clear-data.ts"]);
    expect(scope).toEqual({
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
    expect(detectScopeFromGit("0".repeat(40))).toEqual(ALL_TRUE_CI_SCOPE);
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
