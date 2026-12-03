import { readFileSync } from "node:fs";
import path from "node:path";
import { type ArchitectureViolation, walkFiles } from "./shared.ts";

const RAW_PRINT_MACRO_RE = /\b(e?println|e?print|dbg)!\s*[([{]/;
const IS_DEV_MODE_CALL_RE = /\bis_dev_mode\s*\(/;
const RAW_FOR_DUMP_CALL_RE = /\bRedactedUrl::raw_for_dump\s*\(/;
const LOG_CALL_RE = /\b(?:log_tag|emit_tag|log_error)\s*\(/;
const SECRET_IDENT_RE = /\b(?:zpw_sek|zpw_enk|session_key|companion_priv|secret_key)\b/;
const ALLOW_ATTR_RE = /#\[allow\(([\s\S]*?)\)\]/g;
const ALLOW_WINDOW_LINES = 6;

export interface LoggingHygieneOptions {
  readonly allowRawPrint?: boolean;
  readonly allowDevMode?: boolean;
  readonly allowRawForDump?: boolean;
}

function stripStringsAndLineComments(line: string): string {
  let out = "";
  let inString = false;
  let escaped = false;
  for (let i = 0; i < line.length; i += 1) {
    const ch = line[i] ?? "";
    if (inString) {
      if (escaped) {
        escaped = false;
      } else if (ch === "\\") {
        escaped = true;
      } else if (ch === '"') {
        inString = false;
        out += '"';
      }
      continue;
    }
    if (ch === "/" && line[i + 1] === "/") {
      break;
    }
    if (ch === '"') {
      inString = true;
      out += '"';
      continue;
    }
    out += ch;
  }
  return out;
}

function hasExplicitPrintAllow(
  lines: readonly string[],
  lineIndex: number,
  macroName: string,
): boolean {
  const requiredLint = macroName.startsWith("e") ? "clippy::print_stderr" : "clippy::print_stdout";
  const windowLines: string[] = [];
  const start = Math.max(0, lineIndex - ALLOW_WINDOW_LINES);
  for (let j = lineIndex - 1; j >= start; j -= 1) {
    const raw = lines[j] ?? "";
    const stripped = stripStringsAndLineComments(raw);
    if (stripped.includes("}") || stripped.includes(";")) {
      break;
    }
    windowLines.unshift(raw);
  }
  const windowText = windowLines.join("\n");
  for (const match of windowText.matchAll(ALLOW_ATTR_RE)) {
    const inner = match[1] ?? "";
    if (inner.includes(requiredLint) && /\breason\s*=/.test(inner)) {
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
  const normalizedPath = relPath.replaceAll("\\", "/");
  const violations: ArchitectureViolation[] = [];
  const lines = source.split(/\r?\n/);

  for (let i = 0; i < lines.length; i += 1) {
    const rawLine = lines[i] ?? "";
    const trimmed = rawLine.trim();
    if (trimmed.startsWith("//")) {
      continue;
    }
    if (trimmed.startsWith("#[cfg(test)]")) {
      break;
    }

    const codeLine = stripStringsAndLineComments(rawLine);

    if (!options?.allowRawPrint) {
      const printMatch = RAW_PRINT_MACRO_RE.exec(codeLine);
      if (printMatch) {
        const macroName = printMatch[1] ?? "";
        if (macroName === "dbg") {
          violations.push({
            rule: "logging-hygiene",
            location: `${normalizedPath}:${i + 1}`,
            message: "`dbg!` macro is forbidden in production Rust code; use `logger::log_tag`",
          });
        } else if (!hasExplicitPrintAllow(lines, i, macroName)) {
          const expectedLint = macroName.startsWith("e")
            ? "clippy::print_stderr"
            : "clippy::print_stdout";
          violations.push({
            rule: "logging-hygiene",
            location: `${normalizedPath}:${i + 1}`,
            message: `raw \`${macroName}!\` bypasses \`logger::log_tag\`; route through \`logger\` or guard explicit CLI/terminal output with \`#[allow(${expectedLint}, reason = "...")]\``,
          });
        }
      }
    }

    if (!options?.allowDevMode && IS_DEV_MODE_CALL_RE.test(codeLine)) {
      violations.push({
        rule: "logging-hygiene",
        location: `${normalizedPath}:${i + 1}`,
        message:
          "`is_dev_mode()` is reserved for DevTools UI state (`logger.rs` / `maintenance.rs`); gate diagnostic logs via `logger::log_tag` or `logger::log_enabled`",
      });
    }

    if (!options?.allowRawForDump && RAW_FOR_DUMP_CALL_RE.test(codeLine)) {
      violations.push({
        rule: "logging-hygiene",
        location: `${normalizedPath}:${i + 1}`,
        message:
          "`RedactedUrl::raw_for_dump` is restricted to `transport.rs` / `logger.rs`; use `RedactedUrl::redact`",
      });
    }

    if (
      LOG_CALL_RE.test(codeLine) &&
      SECRET_IDENT_RE.test(rawLine) &&
      !codeLine.includes("redact_secret(")
    ) {
      violations.push({
        rule: "logging-hygiene",
        location: `${normalizedPath}:${i + 1}`,
        message:
          "sensitive secret identifier logged directly; redact via `redact_secret(...)` or omit from log lines",
      });
    }
  }

  return violations;
}

export function checkLoggingHygiene(repoRoot: string): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  const srcRoots = [
    path.join(repoRoot, "crates/alolite-core/src"),
    path.join(repoRoot, "crates/alolite-desktop/src"),
  ];
  for (const srcRoot of srcRoots) {
    for (const filePath of walkFiles(srcRoot, (p) => p.endsWith(".rs"))) {
      if (path.basename(filePath) === "tests.rs") {
        continue;
      }
      const rel = path.relative(repoRoot, filePath).replaceAll("\\", "/");
      const allowRawPrint = rel === "crates/alolite-core/src/common/logger.rs";
      const allowDevMode =
        rel === "crates/alolite-core/src/common/logger.rs" ||
        rel === "crates/alolite-core/src/core/engine/maintenance.rs";
      const allowRawForDump =
        rel === "crates/alolite-core/src/common/logger.rs" ||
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
