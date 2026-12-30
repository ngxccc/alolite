import { existsSync, readFileSync } from "node:fs";
import path from "node:path";
import { parseRustFile, type TextRange } from "./rust-ast.ts";
import { type ArchitectureViolation, walkFiles } from "./shared.ts";

export const WARN_PRODUCTION_LINES = 850;
export const MAX_PRODUCTION_LINES = 1000;

export interface ApproachingFileSizeLimit {
  readonly path: string;
  readonly lines: number;
  readonly headroom: number;
  readonly kind: "rust" | "desktop-ts";
}

const RUST_SKIP_DIRS = new Set(["target", "tests"]);
const TS_SKIP_DIRS = new Set(["node_modules", "dist"]);

function countLines(text: string): number {
  if (text.length === 0) {
    return 0;
  }
  const parts = text.split("\n");
  return text.endsWith("\n") ? parts.length - 1 : parts.length;
}

function mergeRanges(ranges: readonly TextRange[]): TextRange[] {
  if (ranges.length <= 1) {
    return [...ranges];
  }
  const sorted = [...ranges].toSorted((a, b) => a.start - b.start);
  const merged: TextRange[] = [sorted[0]!];
  for (let i = 1; i < sorted.length; i += 1) {
    const cur = sorted[i]!;
    const prev = merged[merged.length - 1]!;
    if (cur.start <= prev.end) {
      merged[merged.length - 1] = { start: prev.start, end: Math.max(prev.end, cur.end) };
    } else {
      merged.push(cur);
    }
  }
  return merged;
}

/**
 * Counts production lines in a Rust source file by excluding `#[cfg(test)]`
 * item ranges parsed via Tree-sitter (`rust-ast.ts`).
 */
export function countRustProductionLines(source: string): number {
  const totalLines = countLines(source);
  if (totalLines === 0) {
    return 0;
  }
  const parsed = parseRustFile(source);
  if (parsed.cfgTestRanges.length === 0) {
    return totalLines;
  }
  let testLines = 0;
  for (const range of mergeRanges(parsed.cfgTestRanges)) {
    testLines += countLines(source.slice(range.start, range.end));
  }
  return Math.max(0, totalLines - testLines);
}

function isProductionRustFile(filePath: string): boolean {
  if (!filePath.endsWith(".rs")) {
    return false;
  }
  const normalized = filePath.replaceAll("\\", "/");
  if (!normalized.includes("/src/")) {
    return false;
  }
  const base = path.basename(filePath);
  if (base === "tests.rs" || base.endsWith("_tests.rs") || base.endsWith(".generated.rs")) {
    return false;
  }
  return true;
}

function isProductionDesktopTsFile(filePath: string): boolean {
  if (!filePath.endsWith(".ts") && !filePath.endsWith(".tsx")) {
    return false;
  }
  const base = path.basename(filePath);
  if (
    base.includes(".test.") ||
    base.includes(".spec.") ||
    base.endsWith(".generated.ts") ||
    base.endsWith(".d.ts")
  ) {
    return false;
  }
  return true;
}

export function checkFileSize(repoRoot: string): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];

  const rustFiles = walkFiles(path.join(repoRoot, "crates"), isProductionRustFile, RUST_SKIP_DIRS);
  for (const absPath of rustFiles) {
    const source = readFileSync(absPath, "utf8");
    const prodLines = countRustProductionLines(source);
    if (prodLines > MAX_PRODUCTION_LINES) {
      const relPath = path.relative(repoRoot, absPath).replaceAll("\\", "/");
      violations.push({
        rule: "file-size-limit",
        location: relPath,
        message: `Rust file has ${prodLines} production lines (limit: ${MAX_PRODUCTION_LINES}). Split into cohesive submodules.`,
      });
    }
  }

  const tsFiles = walkFiles(
    path.join(repoRoot, "apps/desktop/src"),
    isProductionDesktopTsFile,
    TS_SKIP_DIRS,
  );
  for (const absPath of tsFiles) {
    const source = readFileSync(absPath, "utf8");
    const lines = countLines(source);
    if (lines > MAX_PRODUCTION_LINES) {
      const relPath = path.relative(repoRoot, absPath).replaceAll("\\", "/");
      violations.push({
        rule: "file-size-limit",
        location: relPath,
        message: `Desktop source file has ${lines} lines (limit: ${MAX_PRODUCTION_LINES}). Split into focused co-located modules.`,
      });
    }
  }

  return violations;
}

export function findApproachingLimitFiles(
  repoRoot: string,
  relativePaths: readonly string[],
): ApproachingFileSizeLimit[] {
  const results: ApproachingFileSizeLimit[] = [];
  const seen = new Set<string>();

  for (const rawPath of relativePaths) {
    const relPath = rawPath.replaceAll("\\", "/").replace(/^\.\//, "");
    if (!relPath || seen.has(relPath)) {
      continue;
    }
    seen.add(relPath);

    const absPath = path.join(repoRoot, relPath);
    if (!existsSync(absPath)) {
      continue;
    }

    let kind: "rust" | "desktop-ts" | null = null;
    let lines = 0;

    if (relPath.startsWith("crates/") && isProductionRustFile(absPath)) {
      kind = "rust";
      lines = countRustProductionLines(readFileSync(absPath, "utf8"));
    } else if (relPath.startsWith("apps/desktop/src/") && isProductionDesktopTsFile(absPath)) {
      kind = "desktop-ts";
      lines = countLines(readFileSync(absPath, "utf8"));
    }

    if (kind && lines >= WARN_PRODUCTION_LINES && lines <= MAX_PRODUCTION_LINES) {
      results.push({
        path: relPath,
        lines,
        headroom: MAX_PRODUCTION_LINES - lines,
        kind,
      });
    }
  }

  return results.toSorted((a, b) => b.lines - a.lines || a.path.localeCompare(b.path));
}
