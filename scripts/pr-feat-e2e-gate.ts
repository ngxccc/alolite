#!/usr/bin/env bun
import { spawnSync } from "node:child_process";
import { appendFileSync } from "node:fs";
import path from "node:path";

const USAGE = [
  "Usage: bun scripts/pr-feat-e2e-gate.ts --base <sha> --title <pr-title> [--body <pr-body>] [--head <ref>]",
  "",
  "Enforces that every `feat` pull request touching Rust or Desktop production code",
  "includes matching Tier 1 (core_e2e) and/or Tier 2 (apps/desktop/test/e2e) tests,",
  "unless an explicit `E2E-Exempt: <reason>` justification (>= 10 chars) is declared in the PR body.",
].join("\n");

const FEAT_TITLE_RE = /^feat(\([^)]+\))?!?:/i;
const EXEMPT_LINE_RE = /^\s*E2E-Exempt:\s*(.+?)\s*$/im;
const MIN_EXEMPT_REASON_LEN = 10;

export interface FeatE2eGateInput {
  prTitle: string;
  prBody: string;
  changedFiles: readonly string[];
}

export interface FeatE2eGateResult {
  applicable: boolean;
  ok: boolean;
  exemptReason: string | null;
  requiresRustE2e: boolean;
  requiresDesktopE2e: boolean;
  hasRustE2e: boolean;
  hasDesktopE2e: boolean;
  missingTiers: string[];
}

function isRustProdFile(filePath: string): boolean {
  if (!/^crates\/[^/]+\/src\/.+\.rs$/.test(filePath)) {
    return false;
  }
  return !/(^|\/)(tests\.rs|.+_tests\.rs|tests\/)/.test(filePath);
}

function isDesktopProdFile(filePath: string): boolean {
  if (!/^apps\/desktop\/src\/.+\.(ts|tsx)$/.test(filePath)) {
    return false;
  }
  return !/\.(test|spec)\.(ts|tsx)$/.test(filePath);
}

function isRustE2eFile(filePath: string): boolean {
  return /^crates\/[^/]+\/tests\/(core_e2e\/.+\.rs|.+_e2e\.rs|.+_e2e\/.+\.rs)$/.test(filePath);
}

function isDesktopE2eFile(filePath: string): boolean {
  return /^apps\/desktop\/test\/e2e\/.+\.spec\.ts$/.test(filePath);
}

function stripHtmlComments(text: string): string {
  const chunks: string[] = [];
  let cursor = 0;
  while (cursor < text.length) {
    const start = text.indexOf("<!--", cursor);
    if (start === -1) {
      chunks.push(text.slice(cursor));
      break;
    }
    chunks.push(text.slice(cursor, start));
    const end = text.indexOf("-->", start + 4);
    if (end === -1) {
      break;
    }
    cursor = end + 3;
  }
  return chunks.join("");
}

export function extractExemptReason(prBody: string): string | null {
  const match = EXEMPT_LINE_RE.exec(stripHtmlComments(prBody));
  if (!match) {
    return null;
  }
  const reason = (match[1] ?? "").trim();
  return reason.length >= MIN_EXEMPT_REASON_LEN ? reason : null;
}

export function evaluateFeatE2eGate(input: FeatE2eGateInput): FeatE2eGateResult {
  const applicable = FEAT_TITLE_RE.test(input.prTitle.trim());
  if (!applicable) {
    return {
      applicable: false,
      ok: true,
      exemptReason: null,
      requiresRustE2e: false,
      requiresDesktopE2e: false,
      hasRustE2e: false,
      hasDesktopE2e: false,
      missingTiers: [],
    };
  }

  const requiresRustE2e = input.changedFiles.some(isRustProdFile);
  const requiresDesktopE2e = input.changedFiles.some(isDesktopProdFile);
  const hasRustE2e = input.changedFiles.some(isRustE2eFile);
  const hasDesktopE2e = input.changedFiles.some(isDesktopE2eFile);

  const missingTiers: string[] = [];
  if (requiresRustE2e && !hasRustE2e) {
    missingTiers.push("Tier 1 Rust E2E (`crates/alolite-core/tests/core_e2e/` or `*_e2e.rs`)");
  }
  if (requiresDesktopE2e && !hasDesktopE2e) {
    missingTiers.push("Tier 2 Desktop UI E2E (`apps/desktop/test/e2e/*.spec.ts`)");
  }

  const exemptReason = extractExemptReason(input.prBody);
  const ok = missingTiers.length === 0 || exemptReason !== null;

  return {
    applicable: true,
    ok,
    exemptReason,
    requiresRustE2e,
    requiresDesktopE2e,
    hasRustE2e,
    hasDesktopE2e,
    missingTiers,
  };
}

function parseCliArgs(argv: readonly string[]): {
  base: string;
  head: string;
  title: string;
  body: string;
} {
  let base = "";
  let head = "HEAD";
  let title = process.env.PR_TITLE ?? "";
  let body = process.env.PR_BODY ?? "";

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--base" && argv[i + 1]) {
      base = argv[i + 1] ?? "";
      i += 1;
    } else if (arg === "--head" && argv[i + 1]) {
      head = argv[i + 1] ?? "HEAD";
      i += 1;
    } else if (arg === "--title" && argv[i + 1]) {
      title = argv[i + 1] ?? "";
      i += 1;
    } else if (arg === "--body" && argv[i + 1]) {
      body = argv[i + 1] ?? "";
      i += 1;
    }
  }
  return { base: base.trim(), head: head.trim() || "HEAD", title, body };
}

export function getChangedFiles(baseRef: string, headRef: string, cwd: string): string[] {
  if (!baseRef) {
    throw new Error("Missing required --base <ref> argument for feature E2E gate.");
  }
  const res = spawnSync(
    "git",
    ["diff", "--name-only", "--diff-filter=ACMR", "-z", baseRef, headRef],
    { encoding: "utf8", cwd },
  );
  if (res.error) {
    throw new Error(`Failed to execute git diff: ${res.error.message}`);
  }
  if (res.status !== 0) {
    const stderr = (res.stderr ?? "").trim();
    throw new Error(
      `git diff failed while resolving changed files (${baseRef}..${headRef}, exit ${res.status ?? "unknown"})${stderr ? `: ${stderr}` : ""}`,
    );
  }
  if (!res.stdout) {
    return [];
  }
  return res.stdout.split("\0").filter((entry) => entry.length > 0);
}

export function formatFailureMessage(result: FeatE2eGateResult): string {
  return [
    "Feature PR is missing required E2E regression tests to lock behavior against future refactors:",
    ...result.missingTiers.map((tier) => `  - Missing ${tier}`),
    "",
    "Add E2E coverage per docs/standards/e2e-testing.md, or if this PR is genuinely non-E2E scaffolding,",
    "add an explicit `E2E-Exempt: <concrete reason (>= 10 chars)>` line to the PR description.",
  ].join("\n");
}

if (import.meta.main) {
  const rawArgs = process.argv.slice(2);
  if (rawArgs.includes("--help") || rawArgs.includes("-h")) {
    console.log(USAGE);
    process.exit(0);
  }

  const { base, head, title, body } = parseCliArgs(rawArgs);
  const repoRoot = path.resolve(import.meta.dir, "..");
  let changedFiles: string[];
  try {
    changedFiles = getChangedFiles(base, head, repoRoot);
  } catch (err) {
    const message = err instanceof Error ? err.message : String(err);
    console.error(`::error::${message}`);
    process.exit(1);
  }
  const result = evaluateFeatE2eGate({ prTitle: title, prBody: body, changedFiles });

  if (!result.applicable) {
    console.log("PR title is not a `feat:` PR — skipping mandatory feature E2E gate.");
    process.exit(0);
  }

  const summaryPath = process.env.GITHUB_STEP_SUMMARY;
  if (result.missingTiers.length === 0) {
    console.log("✓ Feature E2E gate passed.");
    process.exit(0);
  }

  if (result.exemptReason) {
    console.log(
      `::warning::Feature E2E gate exempted via PR body (E2E-Exempt: ${result.exemptReason}). Missing: ${result.missingTiers.join(", ")}`,
    );
    if (summaryPath) {
      appendFileSync(
        summaryPath,
        [
          "### Feature E2E Gate (Exempted)",
          "",
          `- **Reason**: ${result.exemptReason}`,
          `- **Skipped tiers**: ${result.missingTiers.join(", ")}`,
          "",
        ].join("\n"),
      );
    }
    process.exit(0);
  }

  const msg = formatFailureMessage(result);
  console.error(`::error::${msg}`);
  if (summaryPath) {
    appendFileSync(summaryPath, `### Feature E2E Gate Failed\n\n${msg}\n`);
  }
  process.exit(1);
}
