import { type SgNode, parse, registerDynamicLanguage } from "@ast-grep/napi";
import rust from "@ast-grep/lang-rust";

let rustRegistered = false;

function ensureRustLanguage(): void {
  if (!rustRegistered) {
    registerDynamicLanguage({ rust });
    rustRegistered = true;
  }
}

export interface TextRange {
  readonly start: number;
  readonly end: number;
}

export interface ParsedRustFile {
  readonly root: SgNode;
  readonly cfgTestRanges: readonly TextRange[];
}

const MAX_CACHE_ENTRIES = 512;
const PARSE_CACHE = new Map<string, ParsedRustFile>();

export function lineOf(node: SgNode): number {
  return node.range().start.line + 1;
}

export function isCommentNode(node: SgNode): boolean {
  const kind = node.kind();
  return kind === "line_comment" || kind === "block_comment";
}

export function isCfgTestAttribute(node: SgNode): boolean {
  const kind = node.kind();
  if (kind !== "attribute_item" && kind !== "inner_attribute_item") {
    return false;
  }
  const attr = node.children().find((c) => c.kind() === "attribute");
  if (!attr) {
    return false;
  }
  const name = attr.children().find((c) => c.isNamed());
  if (!name || name.text() !== "cfg") {
    return false;
  }
  const args = attr.children().find((c) => c.kind() === "token_tree");
  if (!args) {
    return false;
  }
  return /^\(\s*test\s*\)$/.test(args.text());
}

function computeCfgTestRanges(root: SgNode, source: string): readonly TextRange[] {
  if (!source.includes("cfg")) {
    return [];
  }
  const ranges: TextRange[] = [];
  const attrs = root.findAll({
    rule: { any: [{ kind: "attribute_item" }, { kind: "inner_attribute_item" }] },
  });
  for (const attr of attrs) {
    if (!isCfgTestAttribute(attr)) {
      continue;
    }
    const start = attr.range().start.index;
    if (attr.kind() === "inner_attribute_item") {
      const enclosing = attr.parent();
      const end = enclosing ? enclosing.range().end.index : attr.range().end.index;
      ranges.push({ start, end });
      continue;
    }
    const parent = attr.parent();
    if (parent?.kind() === "match_arm") {
      ranges.push({ start, end: parent.range().end.index });
      continue;
    }
    let next = attr.next();
    while (next && (next.kind() === "attribute_item" || isCommentNode(next) || !next.isNamed())) {
      next = next.next();
    }
    const end = next
      ? next.range().end.index
      : (parent?.range().end.index ?? attr.range().end.index);
    ranges.push({ start, end });
  }
  if (ranges.length <= 1) {
    return ranges;
  }
  ranges.sort((a, b) => a.start - b.start);
  const merged: TextRange[] = [];
  for (const r of ranges) {
    const prev = merged.at(-1);
    if (prev && r.start <= prev.end) {
      merged[merged.length - 1] = { start: prev.start, end: Math.max(prev.end, r.end) };
    } else {
      merged.push(r);
    }
  }
  return merged;
}

export function parseRustFile(source: string): ParsedRustFile {
  const cached = PARSE_CACHE.get(source);
  if (cached) {
    return cached;
  }
  ensureRustLanguage();
  const root = parse("rust", source).root();
  const parsed: ParsedRustFile = {
    root,
    cfgTestRanges: computeCfgTestRanges(root, source),
  };
  if (PARSE_CACHE.size >= MAX_CACHE_ENTRIES) {
    PARSE_CACHE.clear();
  }
  PARSE_CACHE.set(source, parsed);
  return parsed;
}

export function isInCfgTestRange(node: SgNode, cfgTestRanges: readonly TextRange[]): boolean {
  if (cfgTestRanges.length === 0) {
    return false;
  }
  const idx = node.range().start.index;
  for (const r of cfgTestRanges) {
    if (idx < r.start) {
      return false;
    }
    if (idx >= r.start && idx < r.end) {
      return true;
    }
  }
  return false;
}

/**
 * Finds all matching AST nodes of the given Tree-sitter kinds inside native
 * Rust and excludes any node covered by `#[cfg(test)]` / `#![cfg(test)]`.
 */
export function findProdNodes(parsed: ParsedRustFile, kinds: readonly string[]): SgNode[] {
  const rule = kinds.length === 1 ? { kind: kinds[0]! } : { any: kinds.map((kind) => ({ kind })) };
  const matches = parsed.root.findAll({ rule });
  if (parsed.cfgTestRanges.length === 0) {
    return matches;
  }
  return matches.filter((node) => !isInCfgTestRange(node, parsed.cfgTestRanges));
}

/**
 * Replaces every `#[cfg(test)]` / `#![cfg(test)]`-annotated Rust item
 * (modules, functions, uses, statements, fields, match arms, or blocks) with
 * spaces while preserving line breaks so reported line numbers remain exact.
 */
export function stripCfgTestItems(source: string): string {
  if (!source.includes("cfg")) {
    return source;
  }
  const { cfgTestRanges } = parseRustFile(source);
  if (cfgTestRanges.length === 0) {
    return source;
  }
  let out = "";
  let cursor = 0;
  for (const r of cfgTestRanges) {
    if (r.start < cursor) {
      continue;
    }
    out += source.slice(cursor, r.start);
    out += source.slice(r.start, r.end).replace(/[^\r\n]/g, " ");
    cursor = r.end;
  }
  out += source.slice(cursor);
  return out;
}

/**
 * Returns outer `#[...]` attribute items directly preceding `node` in its
 * parent's child list (skipping comments and punctuation).
 */
export function getPrecedingAttributes(node: SgNode): SgNode[] {
  const attrs: SgNode[] = [];
  let current = node.prev();
  while (current) {
    if (current.kind() === "attribute_item") {
      attrs.unshift(current);
      current = current.prev();
      continue;
    }
    if (isCommentNode(current) || !current.isNamed()) {
      current = current.prev();
      continue;
    }
    break;
  }
  return attrs;
}

/**
 * Extracts the inner text of a Rust `string_literal` or `raw_string_literal`
 * node (including byte/C string prefixes like `b"..."` or `br#"..."#`).
 */
export function extractStringLiteralValue(node: SgNode): string | null {
  const kind = node.kind();
  const text = node.text();
  if (kind === "string_literal") {
    const firstQuote = text.indexOf('"');
    const lastQuote = text.lastIndexOf('"');
    if (firstQuote === -1 || lastQuote <= firstQuote) {
      return null;
    }
    return text.slice(firstQuote + 1, lastQuote);
  }
  if (kind === "raw_string_literal") {
    const match = /^(?:[bc])?r(#*)"([\s\S]*)"\1$/.exec(text);
    return match ? (match[2] ?? "") : null;
  }
  return null;
}

/**
 * Expands a Rust `use_declaration` node into all full canonical paths it
 * references with any leading `::` stripped (e.g.
 * `use ::alolite_core::{data_dir, storage};` ->
 * `["alolite_core::data_dir", "alolite_core::storage"]`).
 */
export function expandUseDeclarationPaths(useDecl: SgNode): string[] {
  const arg = useDecl.field("argument");
  if (!arg) {
    return [];
  }

  const expand = (node: SgNode, prefix: string): string[] => {
    const kind = node.kind();
    const join = (seg: string): string => {
      const cleanSeg = seg.replace(/^::/, "");
      return prefix ? `${prefix}::${cleanSeg}` : cleanSeg;
    };

    if (kind === "identifier" || kind === "crate" || kind === "super" || kind === "self") {
      const txt = node.text();
      return txt === "self" && prefix ? [prefix] : [join(txt)];
    }
    if (kind === "scoped_identifier") {
      return [join(node.text().replaceAll(/\s+/g, ""))];
    }
    if (kind === "use_as_clause") {
      const pathNode = node.field("path");
      return pathNode ? expand(pathNode, prefix) : [];
    }
    if (kind === "use_wildcard") {
      const inner = node.children().find((c) => c.isNamed());
      if (inner) {
        return expand(inner, prefix).map((p) => `${p}::*`);
      }
      return [join("*")];
    }
    if (kind === "scoped_use_list") {
      const pathNode = node.field("path");
      const listNode = node.field("list");
      const nextPrefix = pathNode ? join(pathNode.text().replaceAll(/\s+/g, "")) : prefix;
      if (!listNode) {
        return nextPrefix ? [nextPrefix] : [];
      }
      return expand(listNode, nextPrefix);
    }
    if (kind === "use_list") {
      const out: string[] = [];
      for (const child of node.children()) {
        if (child.isNamed()) {
          out.push(...expand(child, prefix));
        }
      }
      return out;
    }
    return [join(node.text().replaceAll(/\s+/g, ""))];
  };

  return expand(arg, "");
}

export interface RustCommentLine {
  readonly line: number;
  readonly raw: string;
  readonly body: string;
  readonly isRustDoc: boolean;
  readonly docPrefix: "///" | "//!" | "/**" | "/*!" | null;
}

/**
 * Extracts all comment lines from a Rust source file using Tree-sitter comment
 * nodes (`line_comment` and `block_comment`) so string/raw-string literals are
 * never misclassified as comments.
 */
export function extractRustCommentLines(source: string): RustCommentLine[] {
  const { root } = parseRustFile(source);
  const commentNodes = root.findAll({
    rule: { any: [{ kind: "line_comment" }, { kind: "block_comment" }] },
  });
  const results: RustCommentLine[] = [];

  for (const node of commentNodes) {
    const kind = node.kind();
    if (kind === "line_comment") {
      const line = lineOf(node);
      const raw = node
        .text()
        .replace(/\r?\n$/, "")
        .trim();
      if (raw.startsWith("///") && !raw.startsWith("////")) {
        results.push({
          line,
          raw,
          body: raw.slice(3).trim(),
          isRustDoc: true,
          docPrefix: "///",
        });
      } else if (raw.startsWith("//!")) {
        results.push({
          line,
          raw,
          body: raw.slice(3).trim(),
          isRustDoc: true,
          docPrefix: "//!",
        });
      } else if (raw.startsWith("//")) {
        results.push({
          line,
          raw,
          body: raw.slice(2).trim(),
          isRustDoc: false,
          docPrefix: null,
        });
      }
      continue;
    }

    if (kind === "block_comment") {
      const startLine = lineOf(node);
      const text = node.text();
      const isInnerBlockDoc = text.startsWith("/*!");
      const isOuterBlockDoc = text.startsWith("/**") && !text.startsWith("/***") && text !== "/**/";
      const isBlockDoc = isInnerBlockDoc || isOuterBlockDoc;
      const docPrefix = isInnerBlockDoc ? "/*!" : isOuterBlockDoc ? "/**" : null;
      const rawLines = text.split(/\r?\n/);
      for (let i = 0; i < rawLines.length; i += 1) {
        const rawLine = (rawLines[i] ?? "").trim();
        let body = rawLine;
        if (i === 0) {
          body = isBlockDoc ? body.slice(3) : body.slice(2);
        } else if (body.startsWith("*")) {
          body = body.slice(1);
        }
        if (i === rawLines.length - 1) {
          body = body.replace(/\*\/$/, "");
        }
        results.push({
          line: startLine + i,
          raw: rawLine,
          body: body.trim(),
          isRustDoc: isBlockDoc,
          docPrefix,
        });
      }
    }
  }

  return results;
}
