#!/usr/bin/env bun
import { spawnSync } from "node:child_process";
import { appendFileSync } from "node:fs";
import path from "node:path";
import {
  findApproachingLimitFiles,
  MAX_PRODUCTION_LINES,
  WARN_PRODUCTION_LINES,
  type ApproachingFileSizeLimit,
} from "./checks/file-size.ts";

const USAGE = [
  "Usage: bun scripts/pr-file-size-notice.ts --base <sha> [--head <ref>]",
  "",
  "Emits non-blocking GitHub Actions notices (and GITHUB_STEP_SUMMARY table)",
  `for PR-modified production files between ${WARN_PRODUCTION_LINES} and ${MAX_PRODUCTION_LINES} lines.`,
].join("\n");

function parseCliArgs(argv: readonly string[]): { base: string; head: string } {
  let base = "";
  let head = "HEAD";
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--base" && argv[i + 1]) {
      base = argv[i + 1] ?? "";
      i += 1;
    } else if (arg === "--head" && argv[i + 1]) {
      head = argv[i + 1] ?? "HEAD";
      i += 1;
    }
  }
  return { base: base.trim(), head: head.trim() || "HEAD" };
}

function getChangedFiles(baseRef: string, headRef: string, cwd: string): string[] {
  if (!baseRef) {
    return [];
  }
  const res = spawnSync(
    "git",
    ["diff", "--name-only", "--diff-filter=ACMR", "-z", baseRef, headRef],
    { encoding: "utf8", cwd },
  );
  if (res.status !== 0 || !res.stdout) {
    return [];
  }
  return res.stdout.split("\0").filter((entry) => entry.length > 0);
}

export function formatStepSummary(files: readonly ApproachingFileSizeLimit[]): string {
  const rows = files.map((entry) => `| \`${entry.path}\` | ${entry.lines} | ${entry.headroom} |`);
  return [
    `### File Size Early Warning (${WARN_PRODUCTION_LINES}–${MAX_PRODUCTION_LINES} production lines)`,
    "",
    "Touched files approaching the 1,000-line hard limit. Prefer a small behavior-preserving preparatory `refactor:` PR beneath your feature PR before crossing the ceiling.",
    "",
    "| File | Production lines | Headroom |",
    "| --- | ---: | ---: |",
    ...rows,
    "",
  ].join("\n");
}

if (import.meta.main) {
  const rawArgs = process.argv.slice(2);
  if (rawArgs.includes("--help") || rawArgs.includes("-h")) {
    console.log(USAGE);
    process.exit(0);
  }

  const { base, head } = parseCliArgs(rawArgs);
  const repoRoot = path.resolve(import.meta.dir, "..");
  const changedFiles = getChangedFiles(base, head, repoRoot);
  const approaching = findApproachingLimitFiles(repoRoot, changedFiles);

  for (const entry of approaching) {
    console.log(
      `::notice file=${entry.path}::${entry.path} has ${entry.lines} production lines (${entry.headroom} below the ${MAX_PRODUCTION_LINES}-line hard limit). Consider a preparatory refactor PR before adding more features.`,
    );
  }

  const summaryPath = process.env.GITHUB_STEP_SUMMARY;
  if (approaching.length > 0 && summaryPath) {
    appendFileSync(summaryPath, formatStepSummary(approaching), "utf8");
  }
}
