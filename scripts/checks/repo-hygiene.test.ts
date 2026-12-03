import { describe, expect, it } from "bun:test";
import path from "node:path";
import {
  evaluateAgentsDocPointers,
  evaluateCrossPlatformPackageScripts,
  evaluateGithubYamlHygiene,
} from "./repo-hygiene.ts";

const REPO_ROOT = path.resolve(import.meta.dir, "../..");

describe("repo hygiene guardrails", () => {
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
});
