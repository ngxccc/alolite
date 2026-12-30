import type { SgNode } from "@ast-grep/napi";
import { readFileSync } from "node:fs";
import path from "node:path";
import {
  extractStringLiteralValue,
  findProdNodes,
  getPrecedingAttributes,
  lineOf,
  parseRustFile,
} from "./rust-ast.ts";
import { type ArchitectureViolation, walkFiles } from "./shared.ts";

const PRINT_MACROS = new Set(["println", "eprintln", "print", "eprint", "dbg"]);
const LOG_CALL_NAMES = new Set(["log_tag", "emit_tag", "log_error"]);
const SECRET_IDENT_RE = /^(?:zpw_sek|zpw_enk|session_key|companion_priv|secret_key)$/;
const SECRET_INTERPOLATION_RE =
  /\{[^}]*\b(?:zpw_sek|zpw_enk|session_key|companion_priv|secret_key)\b[^}]*\}/;
const SAFE_METADATA_METHODS = new Set(["len", "is_some", "is_none", "is_empty"]);
const LOGGING_PREFILTER_RE =
  /(?:println|eprintln|print|eprint|dbg|is_dev_mode|raw_for_dump|log_tag|emit_tag|log_error)/;

export interface LoggingHygieneOptions {
  readonly allowRawPrint?: boolean;
  readonly allowDevMode?: boolean;
  readonly allowRawForDump?: boolean;
}

function normalizePath(text: string): string {
  return text.replaceAll(/\s+/g, "").replace(/^::/, "");
}

function lastPathSegment(text: string): string {
  const compact = normalizePath(text);
  const idx = compact.lastIndexOf("::");
  return idx === -1 ? compact : compact.slice(idx + 2);
}

function unwrapCallee(fnNode: SgNode | null): SgNode | null {
  if (!fnNode) {
    return null;
  }
  return fnNode.kind() === "generic_function" ? (fnNode.field("function") ?? fnNode) : fnNode;
}

function hasExplicitPrintAllow(macroNode: SgNode, macroName: string): boolean {
  const requiredLint = macroName.startsWith("e") ? "clippy::print_stderr" : "clippy::print_stdout";
  let current: SgNode | null = macroNode;
  while (current) {
    for (const attrItem of getPrecedingAttributes(current)) {
      const attr = attrItem.children().find((c) => c.kind() === "attribute");
      if (!attr) {
        continue;
      }
      const attrName = attr
        .children()
        .find((c) => c.isNamed())
        ?.text();
      if (attrName !== "allow" && attrName !== "expect") {
        continue;
      }
      const tokenTree =
        attr
          .children()
          .find((c) => c.kind() === "token_tree")
          ?.text() ?? "";
      if (tokenTree.includes(requiredLint) && /\breason\s*=/.test(tokenTree)) {
        return true;
      }
    }
    current = current.parent();
  }
  return false;
}

function isInsideRedactSecret(node: SgNode, stopAt: SgNode): boolean {
  let cur: SgNode | null = node.parent();
  while (cur && cur.range().start.index >= stopAt.range().start.index) {
    if (cur.kind() === "call_expression") {
      const fnNode = unwrapCallee(cur.field("function"));
      if (fnNode && lastPathSegment(fnNode.text()) === "redact_secret") {
        return true;
      }
    }
    if (cur.kind() === "token_tree") {
      const prev = cur.prev();
      if (prev && prev.text() === "redact_secret") {
        return true;
      }
    }
    if (cur.range().start.index === stopAt.range().start.index) {
      break;
    }
    cur = cur.parent();
  }
  return false;
}

/**
 * Inspects only the contiguous postfix `.method(...)` chain immediately
 * attached to `identNode` (never sibling arguments inside a `format!`
 * `token_tree`). Allows metadata-only queries (`.len()`, `.is_some()`,
 * `.is_none()`, `.is_empty()`, or `.as_ref().map_or(..., |v| v.len())`).
 */
function isSafeSecretMetadataAccess(identNode: SgNode): boolean {
  // Case 1: Inside a macro `token_tree`, tokens are flat siblings: `ident`, `.`, `method`, `(...)`, ...
  const nextTok = identNode.next();
  if (nextTok?.text() === ".") {
    const chainParts: string[] = [];
    let cur: SgNode | null = nextTok;
    while (cur) {
      const t = cur.text();
      if (t === "," || t === ";" || t === ")" || t === "]" || t === "}") {
        break;
      }
      chainParts.push(t);
      if (t === ".") {
        const methodTok = cur.next();
        if (!methodTok) {
          break;
        }
        chainParts.push(methodTok.text());
        cur = methodTok.next();
        if (cur?.kind() === "token_tree") {
          chainParts.push(cur.text());
          cur = cur.next();
        }
        continue;
      }
      break;
    }
    const chain = chainParts.join("");
    if (/^\.(?:len|is_some|is_none|is_empty)\s*\(\s*\)$/.test(chain)) {
      return true;
    }
    if (
      /^\.as_ref\s*\(\s*\)\.(?:map_or|map_or_else|map)\s*\([^)]*\.(?:len|is_some|is_none|is_empty)\s*\(\s*\)\s*\)$/.test(
        chain,
      )
    ) {
      return true;
    }
    return false;
  }

  // Case 2: Standard parsed AST expression (`field_expression` / `call_expression` chain).
  let expr: SgNode = identNode;
  if (
    expr.parent()?.kind() === "field_expression" &&
    expr.parent()?.field("field")?.range().start.index === expr.range().start.index
  ) {
    expr = expr.parent()!;
  }
  const parentField = expr.parent();
  if (parentField?.kind() === "field_expression") {
    const method = parentField.field("field")?.text() ?? "";
    if (SAFE_METADATA_METHODS.has(method)) {
      return true;
    }
    if (method === "as_ref") {
      const asRefCall = parentField.parent();
      const mapField = asRefCall?.kind() === "call_expression" ? asRefCall.parent() : null;
      const mapMethod =
        mapField?.kind() === "field_expression" ? (mapField.field("field")?.text() ?? "") : "";
      if (mapMethod === "map_or" || mapMethod === "map_or_else" || mapMethod === "map") {
        const mapCall = mapField?.parent();
        const mapText = mapCall?.kind() === "call_expression" ? mapCall.text() : "";
        if (/\.(?:len|is_some|is_none|is_empty)\s*\(\s*\)/.test(mapText)) {
          return true;
        }
      }
    }
  }
  return false;
}

function hasUnredactedSecretInArgs(argsNode: SgNode): boolean {
  const candidates = argsNode.findAll({
    rule: {
      any: [
        { kind: "identifier" },
        { kind: "field_identifier" },
        { kind: "string_literal" },
        { kind: "raw_string_literal" },
      ],
    },
  });

  for (const node of candidates) {
    const kind = node.kind();
    if (kind === "string_literal" || kind === "raw_string_literal") {
      const value = extractStringLiteralValue(node) ?? "";
      if (SECRET_INTERPOLATION_RE.test(value)) {
        return true;
      }
      continue;
    }

    if (SECRET_IDENT_RE.test(node.text())) {
      if (isInsideRedactSecret(node, argsNode) || isSafeSecretMetadataAccess(node)) {
        continue;
      }
      return true;
    }
  }

  return false;
}

export function evaluateLoggingHygiene(
  relPath: string,
  source: string,
  options?: LoggingHygieneOptions,
): ArchitectureViolation[] {
  if (!LOGGING_PREFILTER_RE.test(source)) {
    return [];
  }
  const normalizedPath = relPath.replaceAll("\\", "/");
  const violations: ArchitectureViolation[] = [];
  const parsed = parseRustFile(source);

  const nodes = findProdNodes(parsed, ["macro_invocation", "call_expression"]);
  for (const node of nodes) {
    const kind = node.kind();

    if (kind === "macro_invocation" && !options?.allowRawPrint) {
      const macroNode = node.field("macro");
      const macroName = macroNode ? lastPathSegment(macroNode.text()) : "";
      if (PRINT_MACROS.has(macroName)) {
        const line = lineOf(node);
        if (macroName === "dbg") {
          violations.push({
            rule: "logging-hygiene",
            location: `${normalizedPath}:${line}`,
            message: "`dbg!` macro is forbidden in production Rust code; use `logger::log_tag`",
          });
        } else if (!hasExplicitPrintAllow(node, macroName)) {
          const expectedLint = macroName.startsWith("e")
            ? "clippy::print_stderr"
            : "clippy::print_stdout";
          violations.push({
            rule: "logging-hygiene",
            location: `${normalizedPath}:${line}`,
            message: `raw \`${macroName}!\` bypasses \`logger::log_tag\`; route through \`logger\` or guard explicit CLI/terminal output with \`#[allow(${expectedLint}, reason = "...")]\``,
          });
        }
      }
      continue;
    }

    if (kind === "call_expression") {
      const fnNode = unwrapCallee(node.field("function"));
      if (!fnNode) {
        continue;
      }
      const compactFn = normalizePath(fnNode.text());
      const callName =
        fnNode.kind() === "field_expression"
          ? (fnNode.field("field")?.text() ?? "")
          : lastPathSegment(compactFn);
      const line = lineOf(node);

      if (
        !options?.allowDevMode &&
        (compactFn === "is_dev_mode" || compactFn.endsWith("::is_dev_mode"))
      ) {
        violations.push({
          rule: "logging-hygiene",
          location: `${normalizedPath}:${line}`,
          message:
            "`is_dev_mode()` is reserved for DevTools UI state (`logger.rs` / `maintenance.rs`); gate diagnostic logs via `logger::log_tag` or `logger::log_enabled`",
        });
      }

      if (
        !options?.allowRawForDump &&
        (compactFn === "RedactedUrl::raw_for_dump" ||
          compactFn.endsWith("::RedactedUrl::raw_for_dump"))
      ) {
        violations.push({
          rule: "logging-hygiene",
          location: `${normalizedPath}:${line}`,
          message:
            "`RedactedUrl::raw_for_dump` is restricted to `transport.rs` / `logger.rs`; use `RedactedUrl::redact`",
        });
      }

      if (LOG_CALL_NAMES.has(callName)) {
        const argsNode = node.field("arguments");
        if (argsNode && hasUnredactedSecretInArgs(argsNode)) {
          violations.push({
            rule: "logging-hygiene",
            location: `${normalizedPath}:${line}`,
            message:
              "sensitive secret identifier logged directly; redact via `redact_secret(...)` or omit from log lines",
          });
        }
      }
    }
  }

  return violations;
}

export function checkLoggingHygiene(repoRoot: string): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  const srcRoots = [
    path.join(repoRoot, "crates/alolite-common/src"),
    path.join(repoRoot, "crates/alolite-protocol/src"),
    path.join(repoRoot, "crates/alolite-services/src"),
    path.join(repoRoot, "crates/alolite-storage/src"),
    path.join(repoRoot, "crates/alolite-call-media/src"),
    path.join(repoRoot, "crates/alolite-core/src"),
    path.join(repoRoot, "crates/alolite-mcp/src"),
    path.join(repoRoot, "crates/alolite-desktop/src"),
  ];
  for (const srcRoot of srcRoots) {
    for (const filePath of walkFiles(srcRoot, (p) => p.endsWith(".rs"))) {
      if (path.basename(filePath) === "tests.rs") {
        continue;
      }
      const rel = path.relative(repoRoot, filePath).replaceAll("\\", "/");
      const isLogger =
        rel === "crates/alolite-common/src/logger.rs" ||
        rel.startsWith("crates/alolite-common/src/logger/") ||
        rel === "crates/alolite-core/src/common/logger.rs";
      const allowRawPrint = isLogger;
      const allowDevMode =
        isLogger ||
        rel === "crates/alolite-core/src/core/engine/maintenance.rs" ||
        rel.startsWith("crates/alolite-core/src/core/engine/maintenance/");
      const allowRawForDump =
        isLogger ||
        rel === "crates/alolite-protocol/src/session/transport.rs" ||
        rel === "crates/alolite-core/src/protocol/session/transport.rs";
      violations.push(
        ...evaluateLoggingHygiene(rel, readFileSync(filePath, "utf8"), {
          allowRawPrint,
          allowDevMode,
          allowRawForDump,
        }),
      );
    }
  }
  return violations;
}
