import { existsSync, readdirSync } from "node:fs";
import path from "node:path";

export interface ArchitectureViolation {
  readonly rule: string;
  readonly location: string;
  readonly message: string;
}

export interface RustLineRule {
  readonly pattern: string;
  readonly regex?: RegExp;
  readonly message: string;
}

export const VN_DIACRITIC_RE =
  /[àáạảãâầấậẩẫăằắặẳẵèéẹẻẽêềếệểễìíịỉĩòóọỏõôồốộổỗơờớợởỡùúụủũưừứựửữỳýỵỷỹđÀÁẠẢÃÂẦẤẬẨẪĂẰẮẶẲẴÈÉẸẺẼÊỀẾỆỂỄÌÍỊỈĨÒÓỌỎÕÔỒỐỘỔỖƠỜỚỢỞỠÙÚỤỦŨƯỪỨỰỬỮỲÝỴỶỸĐ]/;

const CFG_TEST_ATTR_RE = /^#\[\s*cfg\s*\(\s*test\s*\)\s*\]/;
const SEMICOLON_ITEM_RE =
  /^(?:pub(?:\s*\([^)]*\))?\s+)?(?:(?:use|let|static|type)\b|extern\s+crate\b|const\s+(?!fn\b|unsafe\s+fn\b))/;
const BLOCK_OR_SEMI_ITEM_RE =
  /^(?:pub(?:\s*\([^)]*\))?\s+)?(?:(?:default|unsafe|async|const)\s+)*(?:extern(?:\s+"[^"]*")?\s+)?(?:fn|mod|struct|enum|union|trait|impl)\b/;

function skipLineComment(source: string, pos: number): number {
  let i = pos + 2;
  while (i < source.length && source[i] !== "\n") {
    i += 1;
  }
  return i;
}

function skipBlockComment(source: string, pos: number): number {
  let i = pos + 2;
  let depth = 1;
  while (i < source.length && depth > 0) {
    if (source[i] === "/" && source[i + 1] === "*") {
      depth += 1;
      i += 2;
    } else if (source[i] === "*" && source[i + 1] === "/") {
      depth -= 1;
      i += 2;
    } else {
      i += 1;
    }
  }
  return i;
}

function trySkipRawString(source: string, pos: number): number {
  if (pos > 0 && /[A-Za-z0-9_]/.test(source[pos - 1] ?? "")) {
    return -1;
  }
  let i = pos;
  if (source[i] === "r") {
    i += 1;
  } else if ((source[i] === "b" || source[i] === "c") && source[i + 1] === "r") {
    i += 2;
  } else {
    return -1;
  }
  let hashes = 0;
  while (i < source.length && source[i] === "#") {
    hashes += 1;
    i += 1;
  }
  if (source[i] !== '"') {
    return -1;
  }
  i += 1;
  while (i < source.length) {
    if (source[i] === '"') {
      let closeHashes = 0;
      while (closeHashes < hashes && source[i + 1 + closeHashes] === "#") {
        closeHashes += 1;
      }
      if (closeHashes === hashes) {
        return i + 1 + hashes;
      }
    }
    i += 1;
  }
  return source.length;
}

function skipNormalString(source: string, pos: number): number {
  let i = pos + 1;
  while (i < source.length) {
    const ch = source[i];
    if (ch === "\\") {
      i += 2;
      continue;
    }
    if (ch === '"') {
      return i + 1;
    }
    i += 1;
  }
  return source.length;
}

function trySkipCharLiteral(source: string, pos: number): number {
  if (source[pos + 1] === "\\") {
    let i = pos + 3;
    while (i < source.length && source[i] !== "\n") {
      if (source[i] === "'") {
        return i + 1;
      }
      i += 1;
    }
    return -1;
  }
  if (pos + 2 < source.length && source[pos + 2] === "'" && source[pos + 1] !== "\n") {
    return pos + 3;
  }
  return -1;
}

function trySkipCommentOrLiteral(source: string, pos: number): number {
  const ch = source[pos];
  if (ch === "/" && source[pos + 1] === "/") {
    return skipLineComment(source, pos);
  }
  if (ch === "/" && source[pos + 1] === "*") {
    return skipBlockComment(source, pos);
  }
  if (ch === "r" || ch === "b" || ch === "c") {
    const rawEnd = trySkipRawString(source, pos);
    if (rawEnd !== -1) {
      return rawEnd;
    }
  }
  if (ch === '"') {
    return skipNormalString(source, pos);
  }
  if (ch === "'") {
    return trySkipCharLiteral(source, pos);
  }
  return -1;
}

function skipOuterAttribute(source: string, pos: number): number {
  let i = pos + 2;
  let depth = 1;
  while (i < source.length && depth > 0) {
    const skipped = trySkipCommentOrLiteral(source, i);
    if (skipped !== -1) {
      i = skipped;
      continue;
    }
    if (source[i] === "[") {
      depth += 1;
    } else if (source[i] === "]") {
      depth -= 1;
    }
    i += 1;
  }
  return i;
}

function skipTriviaAndOuterAttrs(source: string, pos: number): number {
  let i = pos;
  while (i < source.length) {
    const ch = source[i] ?? "";
    if (/\s/.test(ch)) {
      i += 1;
      continue;
    }
    if (ch === "/" && source[i + 1] === "/") {
      i = skipLineComment(source, i);
      continue;
    }
    if (ch === "/" && source[i + 1] === "*") {
      i = skipBlockComment(source, i);
      continue;
    }
    if (ch === "#" && source[i + 1] === "[") {
      i = skipOuterAttribute(source, i);
      continue;
    }
    break;
  }
  return i;
}

function findCfgTestItemEnd(source: string, itemStart: number): number {
  const head = source.slice(itemStart, itemStart + 128);
  const mustEndWithSemicolon = SEMICOLON_ITEM_RE.test(head);
  const ignoreCommaAtZero = mustEndWithSemicolon || BLOCK_OR_SEMI_ITEM_RE.test(head);

  let i = itemStart;
  let parenDepth = 0;
  let bracketDepth = 0;
  let braceDepth = 0;
  let angleDepth = 0;

  while (i < source.length) {
    const skipped = trySkipCommentOrLiteral(source, i);
    if (skipped !== -1) {
      i = skipped;
      continue;
    }

    const ch = source[i] ?? "";
    const atZero = parenDepth === 0 && bracketDepth === 0 && braceDepth === 0;

    if (ch === "(") {
      parenDepth += 1;
      i += 1;
      continue;
    }
    if (ch === ")") {
      if (parenDepth === 0) {
        return i;
      }
      parenDepth -= 1;
      i += 1;
      continue;
    }
    if (ch === "[") {
      bracketDepth += 1;
      i += 1;
      continue;
    }
    if (ch === "]") {
      if (bracketDepth === 0) {
        return i;
      }
      bracketDepth -= 1;
      i += 1;
      continue;
    }
    if (ch === "{") {
      braceDepth += 1;
      i += 1;
      continue;
    }
    if (ch === "}") {
      if (braceDepth === 0) {
        return i;
      }
      braceDepth -= 1;
      i += 1;
      if (!mustEndWithSemicolon && parenDepth === 0 && bracketDepth === 0 && braceDepth === 0) {
        return i;
      }
      continue;
    }

    if (atZero) {
      if (ch === ";") {
        return i + 1;
      }
      if (!ignoreCommaAtZero) {
        if (ch === "<" && source[i + 1] !== "=" && source[i + 1] !== "<") {
          angleDepth += 1;
        } else if (ch === ">" && angleDepth > 0 && source[i - 1] !== "-" && source[i - 1] !== "=") {
          angleDepth -= 1;
        } else if (ch === "," && angleDepth === 0) {
          return i + 1;
        }
      }
    }

    i += 1;
  }

  return source.length;
}

/**
 * Replaces every `#[cfg(test)]`-annotated Rust item (blocks, functions, modules,
 * statements, or fields) with spaces while preserving all newlines so reported
 * line numbers for subsequent production code remain exact.
 */
export function stripCfgTestItems(source: string): string {
  if (!source.includes("cfg")) {
    return source;
  }

  let out = "";
  let lastCopied = 0;
  let i = 0;

  while (i < source.length) {
    const skipped = trySkipCommentOrLiteral(source, i);
    if (skipped !== -1) {
      i = skipped;
      continue;
    }

    if (source[i] === "#") {
      const attrMatch = CFG_TEST_ATTR_RE.exec(source.slice(i, i + 32));
      if (attrMatch) {
        const attrStart = i;
        const afterAttr = i + attrMatch[0].length;
        const itemStart = skipTriviaAndOuterAttrs(source, afterAttr);
        const itemEnd = findCfgTestItemEnd(source, itemStart);

        out += source.slice(lastCopied, attrStart);
        out += source.slice(attrStart, itemEnd).replace(/[^\r\n]/g, " ");
        lastCopied = itemEnd;
        i = itemEnd;
        continue;
      }
    }

    i += 1;
  }

  if (lastCopied === 0) {
    return source;
  }
  out += source.slice(lastCopied);
  return out;
}

export function walkFiles(
  dir: string,
  predicate: (filePath: string) => boolean,
  skipDirNames?: ReadonlySet<string>,
): string[] {
  if (!existsSync(dir)) {
    return [];
  }
  const results: string[] = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (entry.isDirectory() && skipDirNames?.has(entry.name)) {
      continue;
    }
    const fullPath = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      results.push(...walkFiles(fullPath, predicate, skipDirNames));
    } else if (entry.isFile() && predicate(fullPath)) {
      results.push(fullPath);
    }
  }
  return results.toSorted();
}

export function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}
