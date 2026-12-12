import { readFileSync } from "node:fs";
import path from "node:path";
import { extractRustCommentLines } from "./rust-ast.ts";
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

  let rustDocRunStart = -1;
  let rustDocRunPrefix: "///" | "//!" | "/**" | "/*!" | null = null;
  let rustDocRunCount = 0;
  let rustDocLastLine = -1;

  const flushRustDocRun = () => {
    if (rustDocRunCount > MAX_RUSTDOC_BLOCK_LINES) {
      violations.push({
        rule: "comment-hygiene",
        location: `${location}:${rustDocRunStart}`,
        message: `doc comment block has ${rustDocRunCount} lines (max ${MAX_RUSTDOC_BLOCK_LINES}); trim to non-obvious invariant or move schema to \`re-notes/\``,
      });
    }
    rustDocRunStart = -1;
    rustDocRunPrefix = null;
    rustDocRunCount = 0;
    rustDocLastLine = -1;
  };

  for (const comment of extractRustCommentLines(source)) {
    if (comment.docPrefix !== null) {
      if (
        rustDocRunCount > 0 &&
        comment.docPrefix === rustDocRunPrefix &&
        comment.line === rustDocLastLine + 1
      ) {
        rustDocRunCount += 1;
        rustDocLastLine = comment.line;
      } else {
        if (rustDocRunCount > 0) {
          flushRustDocRun();
        }
        rustDocRunStart = comment.line;
        rustDocRunPrefix = comment.docPrefix;
        rustDocRunCount = 1;
        rustDocLastLine = comment.line;
      }
    } else if (rustDocRunCount > 0) {
      flushRustDocRun();
    }

    checkCommonCommentLine(
      violations,
      location,
      comment.line,
      comment.raw,
      comment.body,
      "rust",
      comment.isRustDoc,
    );
  }

  if (rustDocRunCount > 0) {
    flushRustDocRun();
  }

  return violations;
}

export function checkCommentHygiene(repoRoot: string): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  const rustRoots = [
    path.join(repoRoot, "crates/alolite-common/src"),
    path.join(repoRoot, "crates/alolite-protocol/src"),
    path.join(repoRoot, "crates/alolite-services/src"),
    path.join(repoRoot, "crates/alolite-storage/src"),
    path.join(repoRoot, "crates/alolite-call-media/src"),
    path.join(repoRoot, "crates/alolite-core/src"),
    path.join(repoRoot, "crates/alolite-mcp/src"),
    path.join(repoRoot, "crates/alolite-common/tests"),
    path.join(repoRoot, "crates/alolite-protocol/tests"),
    path.join(repoRoot, "crates/alolite-services/tests"),
    path.join(repoRoot, "crates/alolite-storage/tests"),
    path.join(repoRoot, "crates/alolite-call-media/tests"),
    path.join(repoRoot, "crates/alolite-core/tests"),
    path.join(repoRoot, "crates/alolite-mcp/tests"),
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
