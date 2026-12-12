#!/usr/bin/env bun
import { spawnSync } from "node:child_process";
import { MANIFESTS } from "./version.ts";

const USAGE = [
  "Usage: bun scripts/ci-scope.ts --base <sha> [--head <ref>] | --all",
  "",
  "Computes GITHUB_OUTPUT job and step execution flags for ci.yml",
  "from changed paths, failing closed on empty diffs or git errors.",
  "",
  "Options:",
  "  --base <sha>   Base commit SHA or branch reference",
  "  --head <ref>   Head commit reference (defaults to HEAD)",
  "  --all          Enable every CI job and guardrail step",
  "  -h, --help     Show this help message",
].join("\n");

export interface CiScope {
  readonly run_all: boolean;
  readonly repo_checks: boolean;
  readonly version_check: boolean;
  readonly arch_check: boolean;
  readonly scripts_check: boolean;
  readonly format_check: boolean;
  readonly core_mcp: boolean;
  readonly frontend: boolean;
  readonly desktop_check: boolean;
  readonly windows_check: boolean;
}

export const ALL_TRUE_CI_SCOPE: CiScope = {
  run_all: true,
  repo_checks: true,
  version_check: true,
  arch_check: true,
  scripts_check: true,
  format_check: true,
  core_mcp: true,
  frontend: true,
  desktop_check: true,
  windows_check: true,
};

const VERSION_MANIFESTS = new Set<string>(MANIFESTS);

const FULL_CI_EXACT_FILES = new Set([
  "Cargo.toml",
  "Cargo.lock",
  "package.json",
  "bun.lock",
  "bunfig.toml",
  ".oxfmtrc.json",
  ".github/workflows/ci.yml",
]);

const FULL_CI_PREFIXES = [".cargo/", ".github/actions/"];
const CI_SCOPE_SCRIPT_PATTERN = /^scripts\/ci-scope\.(?:ts|test\.ts)$/;
const OXFMT_EXT_PATTERN = /\.(?:md|json|toml|ya?ml)$/;

// Matches .oxfmtrc.json ignorePatterns.
const IGNORED_OXFMT_PATTERNS = [
  /(?:^|\/)(?:node_modules|dist|build|target)\//,
  /^apps\/desktop\//,
  /^re-notes\/local\//,
  /^graphify-out\//,
  /^temp\//,
  /^accounts\//,
  /^\.[^/]+\//,
  /\.generated\.ts$/,
];

function isFullCiTrigger(filePath: string): boolean {
  if (FULL_CI_EXACT_FILES.has(filePath)) return true;
  if (CI_SCOPE_SCRIPT_PATTERN.test(filePath)) return true;
  return FULL_CI_PREFIXES.some((prefix) => filePath.startsWith(prefix));
}

function isOxfmtTarget(filePath: string): boolean {
  if (IGNORED_OXFMT_PATTERNS.some((pattern) => pattern.test(filePath))) {
    return false;
  }
  return filePath.startsWith("scripts/") || OXFMT_EXT_PATTERN.test(filePath);
}

export function parseNullDelimitedDiffPaths(rawDiff: string): string[] {
  return rawDiff
    .split("\0")
    .map((entry) => entry.trim().replace(/\\/g, "/"))
    .filter((entry) => entry.length > 0);
}

export function classifyChangedPaths(paths: readonly string[]): CiScope {
  if (paths.length === 0) {
    return ALL_TRUE_CI_SCOPE;
  }

  for (const filePath of paths) {
    if (isFullCiTrigger(filePath)) {
      return ALL_TRUE_CI_SCOPE;
    }
  }

  let versionCheck = false;
  let archCheck = false;
  let scriptsCheck = false;
  let formatCheck = false;
  let coreMcp = false;
  let frontend = false;
  let desktopCheck = false;
  let windowsCheck = false;

  for (const filePath of paths) {
    if (isOxfmtTarget(filePath)) {
      formatCheck = true;
    }

    if (VERSION_MANIFESTS.has(filePath) || filePath.startsWith("scripts/version.")) {
      versionCheck = true;
    }

    if (filePath.startsWith("scripts/")) {
      scriptsCheck = true;
      archCheck = true;
    }

    if (
      filePath.startsWith("crates/") ||
      filePath.startsWith("apps/desktop/") ||
      filePath.startsWith(".github/") ||
      filePath.startsWith("docs/") ||
      filePath.startsWith("re-notes/") ||
      filePath === "AGENTS.md"
    ) {
      archCheck = true;
    }

    if (
      filePath.startsWith("crates/alolite-common/") ||
      filePath.startsWith("crates/alolite-protocol/") ||
      filePath.startsWith("crates/alolite-services/") ||
      filePath.startsWith("crates/alolite-storage/") ||
      filePath.startsWith("crates/alolite-call-media/") ||
      filePath.startsWith("crates/alolite-core/") ||
      filePath.startsWith("crates/alolite-mcp/") ||
      filePath.startsWith("crates/alolite-deepfilternet/")
    ) {
      coreMcp = true;
      desktopCheck = true;
      windowsCheck = true;
    }

    if (filePath.startsWith("crates/xtask/")) {
      coreMcp = true;
    }

    if (filePath.startsWith("crates/alolite-desktop/")) {
      desktopCheck = true;
      windowsCheck = true;
    }

    if (filePath.startsWith("apps/desktop/")) {
      frontend = true;
    }
  }

  const repoChecks = versionCheck || archCheck || scriptsCheck || formatCheck;

  return {
    run_all: false,
    repo_checks: repoChecks,
    version_check: versionCheck,
    arch_check: archCheck,
    scripts_check: scriptsCheck,
    format_check: formatCheck,
    core_mcp: coreMcp,
    frontend,
    desktop_check: desktopCheck,
    windows_check: windowsCheck,
  };
}

export function formatGithubOutput(scope: CiScope): string {
  const entries = Object.entries(scope) as Array<[keyof CiScope, boolean]>;
  return `${entries.map(([key, enabled]) => `${key}=${enabled}`).join("\n")}\n`;
}

export function detectScopeFromGit(
  baseRef: string,
  headRef: string = "HEAD",
  cwd?: string,
): CiScope {
  if (!baseRef.trim()) {
    return ALL_TRUE_CI_SCOPE;
  }

  // Pass --no-renames so files moved out of a crate/app emit both old and new paths.
  const res = spawnSync(
    "git",
    ["diff", "--name-only", "--no-renames", "-z", baseRef.trim(), headRef.trim()],
    { encoding: "utf8", cwd },
  );
  if (res.status !== 0) {
    return ALL_TRUE_CI_SCOPE;
  }

  const changedPaths = parseNullDelimitedDiffPaths(res.stdout ?? "");
  return classifyChangedPaths(changedPaths);
}

function parseCliArgs(argv: readonly string[]): {
  all: boolean;
  base: string;
  head: string;
} {
  let all = false;
  let base = "";
  let head = "HEAD";

  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--all") {
      all = true;
    } else if (arg === "--base" && argv[i + 1]) {
      base = argv[i + 1] ?? "";
      i++;
    } else if (arg === "--head" && argv[i + 1]) {
      head = argv[i + 1] ?? "HEAD";
      i++;
    }
  }

  return { all, base, head };
}

if (import.meta.main) {
  const rawArgs = process.argv.slice(2);
  if (rawArgs.includes("--help") || rawArgs.includes("-h")) {
    console.log(USAGE);
    process.exit(0);
  }
  const args = parseCliArgs(rawArgs);
  const scope = args.all ? ALL_TRUE_CI_SCOPE : detectScopeFromGit(args.base, args.head);
  process.stdout.write(formatGithubOutput(scope));
}
