import { readFileSync } from "node:fs";
import path from "node:path";
import { type ArchitectureViolation, VN_DIACRITIC_RE, walkFiles } from "./shared.ts";
import { extractTsCommentLines } from "./ts-ast.ts";

const COMMENT_BANNER_RE = /^[-=*#~_]{4,}/;
const COMMENT_DEBT_TOKEN_RE = /\b(TODO|FIXME|HACK|XXX)\b/;
const COMMENT_TRACKED_TODO_RE = /\bTODO\((?:#\d+|[a-z][a-z0-9_-]*)\):\s+\S/;
const SOURCE_RE_LEAK_RULES: readonly { readonly regex: RegExp; readonly message: string }[] = [
  {
    regex: /pc-dist\//i,
    message: "proprietary `pc-dist/` path is forbidden in source comments",
  },
  {
    regex:
      /\b(?:compact-app-pc|shared-worker(?:-original)?|login-startup|default-login[^\s`]*|trust-worker|sync-v2-sub-worker|zd-worker|main-startup)(?:[.-][0-9a-f]{8,})?\.js\b/i,
    message: "proprietary JS bundle filename/hash is forbidden in source comments",
  },
  {
    regex: /@\s*(?:0x[0-9a-f]{5,}|\d{6,})\b|\$zelectron|\bev_[0-9a-f]{8,}\b/i,
    message: "proprietary binary offset or internal REA symbol is forbidden in source comments",
  },
];
const RUSTDOC_BLOAT_HEADING_RE =
  /^#+\s+(?:Wire Response Examples?|Core Transformation|Core Normalization|Key Derivation Algorithm|Algorithm|Arguments|Returns|Outbound Request|Wire Response Schema|Raw JSON Envelope|Zalo HTTP Wire Request|Raw Upstream Response|Flow|Extracted Credentials)\b/i;
const TS_SUPPRESSION_RE =
  /\b(?:eslint-disable|oxlint-disable|@ts-ignore|@ts-nocheck)\b|@ts-ignore|@ts-nocheck/;
const MAX_RUSTDOC_BLOCK_LINES = 6;

function extractRustCommentBody(trimmed: string): { body: string; isRustDoc: boolean } | null {
  if (trimmed.startsWith("///")) {
    return { body: trimmed.slice(3).trim(), isRustDoc: true };
  }
  if (trimmed.startsWith("//!")) {
    return { body: trimmed.slice(3).trim(), isRustDoc: true };
  }
  if (trimmed.startsWith("//")) {
    return { body: trimmed.slice(2).trim(), isRustDoc: false };
  }
  if (trimmed.startsWith("/*")) {
    const inner = trimmed.slice(2).replace(/\*\/$/, "").trim();
    return { body: inner, isRustDoc: false };
  }
  if (trimmed.startsWith("* ") || trimmed === "*") {
    const inner = trimmed.slice(1).replace(/\*\/$/, "").trim();
    return { body: inner, isRustDoc: false };
  }
  return null;
}

function checkCommonCommentLine(
  violations: ArchitectureViolation[],
  location: string,
  lineNum: number,
  raw: string,
  body: string,
  lang: "rust" | "ts",
  isRustDoc: boolean,
): void {
  if (COMMENT_BANNER_RE.test(body)) {
    violations.push({
      rule: "comment-hygiene",
      location: `${location}:${lineNum}`,
      message: "decorative banner comment is forbidden",
    });
  }

  if (COMMENT_DEBT_TOKEN_RE.test(body) && !COMMENT_TRACKED_TODO_RE.test(body)) {
    violations.push({
      rule: "comment-hygiene",
      location: `${location}:${lineNum}`,
      message:
        "untracked `TODO`/`FIXME`/`HACK`/`XXX`; use `TODO(#id): <context>` or `TODO(<scope>): <context>`",
    });
  }

  const bodyWithoutLiterals = body.replace(/"[^"]*"/g, "").replace(/`[^`]*`/g, "");
  if (VN_DIACRITIC_RE.test(bodyWithoutLiterals)) {
    violations.push({
      rule: "comment-hygiene",
      location: `${location}:${lineNum}`,
      message: "non-English Vietnamese prose in source comment; keep source comments in English",
    });
  }

  for (const rule of SOURCE_RE_LEAK_RULES) {
    if (rule.regex.test(body)) {
      violations.push({
        rule: "comment-hygiene",
        location: `${location}:${lineNum}`,
        message: rule.message,
      });
    }
  }

  if (lang === "rust" && isRustDoc) {
    if (body.startsWith("```")) {
      violations.push({
        rule: "comment-hygiene",
        location: `${location}:${lineNum}`,
        message:
          "fenced code/JSON block is forbidden in rustdoc; document wire schemas in `re-notes/specs/*.md`",
      });
    }
    if (RUSTDOC_BLOAT_HEADING_RE.test(body)) {
      violations.push({
        rule: "comment-hygiene",
        location: `${location}:${lineNum}`,
        message:
          "bloated rustdoc section heading is forbidden; keep only concise contract invariants",
      });
    }
  }

  if (lang === "ts" && TS_SUPPRESSION_RE.test(raw)) {
    violations.push({
      rule: "comment-hygiene",
      location: `${location}:${lineNum}`,
      message:
        "lint/type suppression comment (`eslint-disable`, `oxlint-disable`, `@ts-ignore`, `@ts-nocheck`) is forbidden",
    });
  }
}

export function evaluateCommentHygiene(
  location: string,
  source: string,
  lang: "rust" | "ts",
): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];

  if (lang === "ts") {
    for (const comment of extractTsCommentLines(location, source)) {
      if (comment.raw.startsWith("/// <reference")) {
        continue;
      }
      checkCommonCommentLine(
        violations,
        location,
        comment.line,
        comment.raw,
        comment.body,
        "ts",
        false,
      );
    }
    return violations;
  }

  const lines = source.split(/\r?\n/);
  let rustDocRunStart = -1;
  let rustDocRunPrefix = "";
  let rustDocRunCount = 0;

  const flushRustDocRun = () => {
    if (rustDocRunCount > MAX_RUSTDOC_BLOCK_LINES) {
      violations.push({
        rule: "comment-hygiene",
        location: `${location}:${rustDocRunStart}`,
        message: `doc comment block has ${rustDocRunCount} lines (max ${MAX_RUSTDOC_BLOCK_LINES}); trim to non-obvious invariant or move schema to \`re-notes/\``,
      });
    }
    rustDocRunStart = -1;
    rustDocRunPrefix = "";
    rustDocRunCount = 0;
  };

  for (let i = 0; i < lines.length; i += 1) {
    const lineNum = i + 1;
    const trimmed = (lines[i] ?? "").trim();

    const parsed = extractRustCommentBody(trimmed);
    if (!parsed) {
      if (rustDocRunCount > 0) {
        flushRustDocRun();
      }
      continue;
    }

    const { body, isRustDoc } = parsed;

    if (isRustDoc) {
      const prefix = trimmed.slice(0, 3);
      if (rustDocRunCount > 0 && prefix === rustDocRunPrefix) {
        rustDocRunCount += 1;
      } else {
        if (rustDocRunCount > 0) {
          flushRustDocRun();
        }
        rustDocRunStart = lineNum;
        rustDocRunPrefix = prefix;
        rustDocRunCount = 1;
      }
    } else if (rustDocRunCount > 0) {
      flushRustDocRun();
    }

    checkCommonCommentLine(violations, location, lineNum, trimmed, body, "rust", isRustDoc);
  }

  if (rustDocRunCount > 0) {
    flushRustDocRun();
  }

  return violations;
}

export function checkCommentHygiene(repoRoot: string): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  const rustRoots = [
    path.join(repoRoot, "crates/alolite-core/src"),
    path.join(repoRoot, "crates/alolite-core/tests"),
    path.join(repoRoot, "crates/alolite-desktop/src"),
  ];
  for (const root of rustRoots) {
    for (const filePath of walkFiles(root, (p) => p.endsWith(".rs"))) {
      const rel = path.relative(repoRoot, filePath).replaceAll("\\", "/");
      violations.push(...evaluateCommentHygiene(rel, readFileSync(filePath, "utf8"), "rust"));
    }
  }

  const desktopSrcDir = path.join(repoRoot, "apps/desktop/src");
  const sharedUiDir = path.join(desktopSrcDir, "shared/ui");
  for (const filePath of walkFiles(
    desktopSrcDir,
    (p) => (p.endsWith(".ts") || p.endsWith(".tsx")) && !p.endsWith(".generated.ts"),
  )) {
    const normalized = filePath.replaceAll("\\", "/");
    if (normalized.startsWith(`${sharedUiDir.replaceAll("\\", "/")}/`)) {
      continue;
    }
    const rel = path.relative(repoRoot, filePath).replaceAll("\\", "/");
    violations.push(...evaluateCommentHygiene(rel, readFileSync(filePath, "utf8"), "ts"));
  }

  const scriptsDir = path.join(repoRoot, "scripts");
  for (const filePath of walkFiles(scriptsDir, (p) => p.endsWith(".ts"))) {
    const rel = path.relative(repoRoot, filePath).replaceAll("\\", "/");
    violations.push(...evaluateCommentHygiene(rel, readFileSync(filePath, "utf8"), "ts"));
  }

  return violations;
}
