#!/usr/bin/env bun
/**
 * Static protocol extractor for unpacked or binary desktop bundles.
 *
 * Accepts an installer/archive (`.exe`, `.dmg`, `.zip`, `.7z`, `.deb`, `.rpm`,
 * `.AppImage`, `.tar.*`), an Electron `app.asar`, or an already-unpacked
 * directory, then extracts clean-room metadata:
 *   - HTTP command registry (`commandId`, domain, path)
 *   - Service method bindings (`httpMethod`, encryption mode, request param keys)
 *   - Caller-side response property hints
 *   - WebSocket command constants
 *   - Diff against `crates/alolite-protocol/src/registry/http_table.rs`
 */
import { createHash } from "node:crypto";
import {
  closeSync,
  existsSync,
  fstatSync,
  mkdirSync,
  openSync,
  readdirSync,
  readFileSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import {
  DOMAIN_PRESETS,
  loadHttpRegistry,
  matchesDomainSelection,
  normalizeApiPath,
  type RegistryIndex,
} from "./registry.ts";
import { cleanupWorkDir, prepareUnpackedApp } from "./unpack.ts";

export type EncryptionKind = "encodeAES" | "encryptParam" | "plain" | "unknown";

export interface ExtractedMethodCall {
  name: string;
  httpMethod: "GET" | "POST" | "UNKNOWN";
  encryption: EncryptionKind;
  signed: boolean;
  paramKeys: string[];
  queryKeys: string[];
  responseHints: string[];
}

export interface ExtractedEndpoint {
  cmdId: number | null;
  domain: string;
  rawDomain?: string;
  path: string;
  source: "registry-object" | "registry-helper" | "registry-enum" | "call-site";
  bundleFile: string;
  rustRegistered: boolean;
  rustDomain?: string;
  rustPath?: string;
  /** Distinct call-site paths sharing the same numeric cmdId (e.g. legacy aliases or server collisions). */
  collisionPaths?: string[];
  methods: ExtractedMethodCall[];
}

export interface WsCommandConstant {
  name: string;
  code: number;
  group: "ws" | "signal" | "e2ee" | "close";
}

export interface ProtoFileInfo {
  file: string;
  syntax?: string;
  packageName?: string;
  messageCount: number;
  messages: string[];
  enums: string[];
}

export interface RegistryDiff {
  rustTotal: number;
  bundleTotal: number;
  matchedCount: number;
  missingFromRust: Array<{ cmdId: number; domain: string; path: string }>;
  onlyInRust: Array<{ cmdId: number; domain: string; path: string }>;
  pathMismatches: Array<{ cmdId: number; bundlePath: string; rustPath: string }>;
}

export interface WasmExportEntry {
  name: string;
  kind: "func" | "table" | "memory" | "global" | "tag" | "unknown";
  index: number;
}

export interface WasmModuleInfo {
  file: string;
  sizeBytes: number;
  sha256: string;
  exportCount: number;
  exports: WasmExportEntry[];
}

export interface ExtractReport {
  generatedAt: string;
  inputPath: string;
  sourceKind: string;
  appDir: string;
  scannedFiles: string[];
  appVersion?: string;
  domains: Record<string, string>;
  stats: {
    httpEndpoints: number;
    withCmdId: number;
    withMethods: number;
    withParams: number;
    withResponseHints: number;
    wsCommands: number;
    wasmModules: number;
    wasmExports: number;
    protoFiles: number;
    protoMessages: number;
    ipcGlobals: number;
  };
  registryDiff: RegistryDiff;
  httpEndpoints: ExtractedEndpoint[];
  wsCommands: WsCommandConstant[];
  wasmModules: WasmModuleInfo[];
  protoFiles: ProtoFileInfo[];
  ipcGlobals: string[];
}

const MAX_JS_BYTES = 45_000_000;
const SKIP_DIR_NAMES = new Set(["node_modules", ".git", "__pycache__", "libs", "native"]);

const IGNORED_RESPONSE_PROPS = new Set([
  "then",
  "catch",
  "finally",
  "map",
  "filter",
  "forEach",
  "reduce",
  "some",
  "every",
  "find",
  "findIndex",
  "includes",
  "indexOf",
  "slice",
  "splice",
  "push",
  "pop",
  "shift",
  "unshift",
  "sort",
  "join",
  "split",
  "trim",
  "replace",
  "toString",
  "valueOf",
  "hasOwnProperty",
  "keys",
  "values",
  "entries",
  "length",
  "size",
  "bind",
  "call",
  "apply",
  "default",
  "constructor",
  "prototype",
  "preventDefault",
  "stopPropagation",
  "target",
  "currentTarget",
]);

const IGNORED_PARAM_KEYS = new Set([
  "domainType",
  "commandId",
  "path",
  "query",
  "retry",
  "headers",
  "method",
  "timeout",
  "signal",
  "body",
]);

const SPECIAL_DOMAIN_NAMES = new Map<string, string>([
  ["chat_e2ee", "ChatE2ee"],
  ["chate2ee", "ChatE2ee"],
  ["chat_e2ee_group", "ChatE2eeGroup"],
  ["chate2eegroup", "ChatE2eeGroup"],
  ["media_store_send2me", "MediaStoreSend2Me"],
  ["mediastoresend2me", "MediaStoreSend2Me"],
  ["zinstant_msg", "ZInstantMsg"],
  ["zinstantmsg", "ZInstantMsg"],
  ["ai_features", "AiFeatures"],
  ["aifeatures", "AiFeatures"],
  ["fallback_lp", "FallbackLp"],
  ["fallbacklp", "FallbackLp"],
]);

/** Convert raw JS enum domain key (e.g. `GROUP_CLOUD` or `authDomain`) to PascalCase. */
export function normalizeDomainName(raw: string): string {
  const cleaned = raw
    .trim()
    .replace(/\(\)$/, "")
    .replace(/^.*\.([A-Za-z0-9_]+)$/, "$1")
    .replace(/^get([A-Za-z0-9_]+)Domain$/, "$1")
    .replace(/Domain$/, "");
  if (!cleaned) return "Unknown";
  const special = SPECIAL_DOMAIN_NAMES.get(cleaned.toLowerCase());
  if (special) return special;
  return cleaned
    .split(/[_\s-]+/)
    .filter(Boolean)
    .map((part) => {
      const lower = part.toLowerCase();
      return lower.charAt(0).toUpperCase() + lower.slice(1);
    })
    .join("");
}

function parseJsInt(token: string): number | null {
  const n = Number(token);
  if (!Number.isFinite(n)) return null;
  const rounded = Math.round(n);
  return Math.abs(n - rounded) < 1e-9 ? rounded : null;
}

/**
 * Scan from an opening delimiter (`{` or `(`) to its matching close delimiter,
 * skipping JS single/double/template strings and comments safely in O(n).
 */
export function findMatchingClose(
  source: string,
  openIndex: number,
  openChar: string,
  closeChar: string,
  maxScan = 250_000,
): number {
  const end = Math.min(source.length, openIndex + maxScan);
  let depth = 0;
  for (let i = openIndex; i < end; i += 1) {
    const ch = source[i];
    if (ch === '"' || ch === "'" || ch === "`") {
      const quote = ch;
      i += 1;
      while (i < end) {
        const c = source[i];
        if (c === "\\") {
          i += 2;
          continue;
        }
        if (c === quote) break;
        i += 1;
      }
      continue;
    }
    if (ch === "/" && i + 1 < end) {
      const next = source[i + 1];
      if (next === "/") {
        const nl = source.indexOf("\n", i + 2);
        if (nl < 0 || nl >= end) return -1;
        i = nl;
        continue;
      }
      if (next === "*") {
        const close = source.indexOf("*/", i + 2);
        if (close < 0 || close >= end) return -1;
        i = close + 1;
        continue;
      }
    }
    if (ch === openChar) depth += 1;
    else if (ch === closeChar) {
      depth -= 1;
      if (depth === 0) return i;
    }
  }
  return -1;
}

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function extractTopLevelObjectKeys(objBody: string): string[] {
  const keys: string[] = [];
  let depth = 0;
  let expectingKey = true;
  let i = 0;
  const n = objBody.length;

  while (i < n) {
    const ch = objBody[i];
    if (ch === " " || ch === "\t" || ch === "\n" || ch === "\r") {
      i += 1;
      continue;
    }
    if (depth === 0 && expectingKey) {
      if (ch === ".") {
        // Spread syntax `...expr`
        expectingKey = false;
        i += 1;
        continue;
      }
      if (ch === '"' || ch === "'") {
        const quote = ch;
        let j = i + 1;
        while (j < n && objBody[j] !== quote) {
          if (objBody[j] === "\\") j += 2;
          else j += 1;
        }
        const key = objBody.slice(i + 1, j);
        let k = j + 1;
        while (k < n && /\s/.test(objBody[k] ?? "")) k += 1;
        if (objBody[k] === ":" && key && !IGNORED_PARAM_KEYS.has(key)) {
          keys.push(key);
        }
        expectingKey = false;
        i = k + 1;
        continue;
      }
      if (/[A-Za-z_$]/.test(ch)) {
        let j = i + 1;
        while (j < n && /[\w$]/.test(objBody[j] ?? "")) j += 1;
        const ident = objBody.slice(i, j);
        let k = j;
        while (k < n && /\s/.test(objBody[k] ?? "")) k += 1;
        if (objBody[k] === ":" && ident && !IGNORED_PARAM_KEYS.has(ident)) {
          keys.push(ident);
          expectingKey = false;
          i = k + 1;
          continue;
        }
        if ((objBody[k] === "," || k >= n) && ident && !IGNORED_PARAM_KEYS.has(ident)) {
          keys.push(ident);
          expectingKey = true;
          i = k + 1;
          continue;
        }
        expectingKey = false;
        i = j;
        continue;
      }
    }

    if (ch === '"' || ch === "'" || ch === "`") {
      const quote = ch;
      i += 1;
      while (i < n) {
        if (objBody[i] === "\\") i += 2;
        else if (objBody[i] === quote) break;
        else i += 1;
      }
      i += 1;
      continue;
    }
    if (ch === "{" || ch === "(" || ch === "[") {
      depth += 1;
    } else if (ch === "}" || ch === ")" || ch === "]") {
      depth = Math.max(0, depth - 1);
    } else if (ch === "," && depth === 0) {
      expectingKey = true;
    }
    i += 1;
  }

  return [...new Set(keys)];
}

/** Extract the domain map enum (e.g. `ALIAS:"alias", ...`) from a bundle. */
export function extractDomainEnum(source: string): Record<string, string> {
  const anchor = source.indexOf('VOICE_CALL:"voice_call"');
  if (anchor < 0) return {};
  const open = source.lastIndexOf("{", anchor);
  if (open < 0 || anchor - open > 4000) return {};
  const close = findMatchingClose(source, open, "{", "}", 8000);
  if (close < 0) return {};
  const body = source.slice(open + 1, close);
  const out: Record<string, string> = {};
  for (const m of body.matchAll(/([A-Z][A-Z0-9_]+):"([^"]+)"/g)) {
    const key = m[1];
    const val = m[2];
    if (key && val) out[key] = val;
  }
  return out;
}

const WASM_EXPORT_KINDS = ["func", "table", "memory", "global", "tag"] as const;

function readLeb128U32(bytes: Uint8Array, offset: number): { value: number; next: number } {
  let result = 0;
  let shift = 0;
  let pos = offset;
  while (pos < bytes.length && shift < 35) {
    const byte = bytes[pos] ?? 0;
    pos += 1;
    result |= (byte & 0x7f) << shift;
    if ((byte & 0x80) === 0) {
      return { value: result >>> 0, next: pos };
    }
    shift += 7;
  }
  throw new Error("Malformed LEB128 varuint in WASM binary");
}

/**
 * Parse the binary Export Section (id 7) of a WebAssembly module without external tools.
 */
export function parseWasmExports(bytes: Uint8Array): WasmExportEntry[] {
  if (
    bytes.length < 8 ||
    bytes[0] !== 0x00 ||
    bytes[1] !== 0x61 ||
    bytes[2] !== 0x73 ||
    bytes[3] !== 0x6d ||
    bytes[4] !== 0x01 ||
    bytes[5] !== 0x00 ||
    bytes[6] !== 0x00 ||
    bytes[7] !== 0x00
  ) {
    throw new Error("Invalid WebAssembly binary header");
  }

  const decoder = new TextDecoder("utf-8", { fatal: false });
  const exports: WasmExportEntry[] = [];
  let offset = 8;

  while (offset < bytes.length) {
    const sectionId = bytes[offset] ?? 0;
    offset += 1;
    const sizeInfo = readLeb128U32(bytes, offset);
    offset = sizeInfo.next;
    const sectionEnd = offset + sizeInfo.value;
    if (sectionEnd > bytes.length) {
      break;
    }

    if (sectionId === 7) {
      const countInfo = readLeb128U32(bytes, offset);
      let cursor = countInfo.next;
      for (let i = 0; i < countInfo.value && cursor < sectionEnd; i += 1) {
        const nameLen = readLeb128U32(bytes, cursor);
        cursor = nameLen.next;
        const nameBytes = bytes.subarray(cursor, cursor + nameLen.value);
        cursor += nameLen.value;
        const kindByte = bytes[cursor] ?? 255;
        cursor += 1;
        const indexInfo = readLeb128U32(bytes, cursor);
        cursor = indexInfo.next;
        const kind = WASM_EXPORT_KINDS[kindByte] ?? "unknown";
        exports.push({
          name: decoder.decode(nameBytes),
          kind,
          index: indexInfo.value,
        });
      }
      break;
    }

    offset = sectionEnd;
  }

  return exports.toSorted((a, b) => a.kind.localeCompare(b.kind) || a.name.localeCompare(b.name));
}

function readRegularFileIfWithinLimit(filePath: string, maxBytes: number): Buffer | null {
  let fd: number;
  try {
    fd = openSync(filePath, "r");
  } catch {
    return null;
  }
  try {
    const st = fstatSync(fd);
    if (!st.isFile() || st.size <= 0 || st.size > maxBytes) {
      return null;
    }
    return readFileSync(fd);
  } catch {
    return null;
  } finally {
    closeSync(fd);
  }
}

function scanWasmModules(appDir: string): WasmModuleInfo[] {
  const results: WasmModuleInfo[] = [];
  const walk = (dir: string, depth: number): void => {
    if (depth > 5) return;
    let entries;
    try {
      entries = readdirSync(dir, { withFileTypes: true });
    } catch {
      return;
    }
    for (const entry of entries) {
      const name = entry.name;
      if (name === "node_modules" || name === ".git" || name === "__pycache__") continue;
      const full = join(dir, name);
      if (entry.isDirectory()) {
        walk(full, depth + 1);
      } else if (entry.isFile() && name.endsWith(".wasm")) {
        const buf = readRegularFileIfWithinLimit(full, MAX_JS_BYTES);
        if (!buf) continue;
        try {
          const exports = parseWasmExports(buf);
          const sha256 = createHash("sha256").update(buf).digest("hex");
          results.push({
            file: relative(appDir, full),
            sizeBytes: buf.length,
            sha256,
            exportCount: exports.length,
            exports,
          });
        } catch {
          // Skip malformed or non-standard .wasm files
        }
      }
    }
  };
  walk(appDir, 0);
  return results.toSorted((a, b) => a.file.localeCompare(b.file));
}

type ConstValue = number | string | Record<string, unknown>;

function findWebpackModuleBody(source: string, moduleId: string): string | null {
  const candidates = [`"${moduleId}":function`, `,${moduleId}:function`, `{${moduleId}:function`];
  for (const needle of candidates) {
    const idx = source.indexOf(needle);
    if (idx < 0) continue;
    const brace = source.indexOf("{", idx + needle.length);
    if (brace < 0) continue;
    const close = findMatchingClose(source, brace, "{", "}", 200_000);
    if (close > brace) {
      return source.slice(brace + 1, close);
    }
  }
  return null;
}

function parseModuleImports(modBody: string): Map<string, string> {
  const imports = new Map<string, string>();
  for (const m of modBody.matchAll(
    /(?:^|[,;\s{(])([A-Za-z_$][\w$]*)=[A-Za-z_$][\w$]*\("([^"]+)"\)/g,
  )) {
    const alias = m[1];
    const targetId = m[2];
    if (alias && targetId) imports.set(alias, targetId);
  }
  return imports;
}

function parseSimpleObjectLiteral(objInner: string): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  let i = 0;
  const n = objInner.length;
  while (i < n) {
    while (i < n && /[\s,]/.test(objInner[i] ?? "")) i += 1;
    if (i >= n) break;
    let key = "";
    if (objInner[i] === '"' || objInner[i] === "'") {
      const q = objInner[i];
      let j = i + 1;
      while (j < n && objInner[j] !== q) {
        if (objInner[j] === "\\") j += 2;
        else j += 1;
      }
      key = objInner.slice(i + 1, j);
      i = j + 1;
    } else if (/[A-Za-z_$]/.test(objInner[i] ?? "")) {
      let j = i + 1;
      while (j < n && /[\w$]/.test(objInner[j] ?? "")) j += 1;
      key = objInner.slice(i, j);
      i = j;
    } else {
      break;
    }
    while (i < n && /\s/.test(objInner[i] ?? "")) i += 1;
    if (objInner[i] !== ":") {
      while (i < n && objInner[i] !== ",") i += 1;
      continue;
    }
    i += 1;
    while (i < n && /\s/.test(objInner[i] ?? "")) i += 1;
    if (objInner[i] === "{") {
      const close = findMatchingClose(objInner, i, "{", "}", 8000);
      if (close > i) {
        out[key] = parseSimpleObjectLiteral(objInner.slice(i + 1, close));
        i = close + 1;
        continue;
      }
      break;
    }
    if (objInner[i] === '"' || objInner[i] === "'") {
      const q = objInner[i];
      let j = i + 1;
      while (j < n && objInner[j] !== q) {
        if (objInner[j] === "\\") j += 2;
        else j += 1;
      }
      out[key] = objInner.slice(i + 1, j);
      i = j + 1;
      continue;
    }
    const rest = objInner.slice(i);
    const numMatch = rest.match(/^(\d+(?:e\d+)?)(?=\s*(?:[,}]|$))/i);
    if (numMatch?.[1]) {
      const parsed = parseJsInt(numMatch[1]);
      if (parsed !== null) out[key] = parsed;
      i += numMatch[1].length;
      continue;
    }
    let depth = 0;
    while (i < n) {
      const ch = objInner[i];
      if (ch === "{" || ch === "(" || ch === "[") depth += 1;
      else if (ch === "}" || ch === ")" || ch === "]") depth = Math.max(0, depth - 1);
      else if (ch === "," && depth === 0) break;
      i += 1;
    }
  }
  return out;
}

function resolveWebpackExport(
  source: string,
  moduleId: string,
  exportName: string,
  cache: Map<string, ConstValue | null>,
  depth = 0,
): ConstValue | null {
  if (depth > 4) return null;
  const cacheKey = `${moduleId}::${exportName}`;
  if (cache.has(cacheKey)) return cache.get(cacheKey) ?? null;
  cache.set(cacheKey, null);

  const body = findWebpackModuleBody(source, moduleId);
  if (!body) return null;

  const expEsc = escapeRegExp(exportName);
  const expRe = new RegExp(
    `\\.d\\([^,]+,"${expEsc}",\\s*\\(?function\\(\\)\\{return\\s+([A-Za-z_$][\\w$.]*)\\s*;?\\}\\)?\\)`,
  );
  const expMatch = body.match(expRe);
  const localExpr = expMatch?.[1];
  if (!localExpr) return null;

  const imports = parseModuleImports(body);
  if (localExpr.includes(".")) {
    const [impAlias, ...rest] = localExpr.split(".");
    const targetMod = impAlias ? imports.get(impAlias) : undefined;
    const targetExp = rest[0];
    if (!targetMod || !targetExp) return null;
    let resolved = resolveWebpackExport(source, targetMod, targetExp, cache, depth + 1);
    for (let i = 1; i < rest.length && resolved && typeof resolved === "object"; i += 1) {
      const seg = rest[i] ?? "";
      resolved = (resolved[seg] as ConstValue | undefined) ?? null;
    }
    cache.set(cacheKey, resolved);
    return resolved;
  }

  const localEsc = escapeRegExp(localExpr);
  const strMatch = body.match(new RegExp(`(?<![\\w$])${localEsc}="([^"]+)"`));
  if (strMatch?.[1] !== undefined) {
    cache.set(cacheKey, strMatch[1]);
    return strMatch[1];
  }
  const numMatch = body.match(new RegExp(`(?<![\\w$])${localEsc}=(\\d+(?:[eE]\\d+)?)(?![\\w$.])`));
  if (numMatch?.[1] !== undefined) {
    const parsed = parseJsInt(numMatch[1]);
    if (parsed !== null) {
      cache.set(cacheKey, parsed);
      return parsed;
    }
  }
  const objMatch = body.match(new RegExp(`(?<![\\w$])${localEsc}=\\{`));
  if (objMatch && objMatch.index !== undefined) {
    const open = objMatch.index + objMatch[0].length - 1;
    const close = findMatchingClose(body, open, "{", "}", 20_000);
    if (close > open) {
      const parsedObj = parseSimpleObjectLiteral(body.slice(open + 1, close));
      cache.set(cacheKey, parsedObj);
      return parsedObj;
    }
  }

  return null;
}

function resolveExprFromImports(
  source: string,
  imports: Map<string, string>,
  expr: string,
  cache: Map<string, ConstValue | null>,
): ConstValue | null {
  const trimmed = expr.trim();
  const num = parseJsInt(trimmed);
  if (num !== null) return num;
  if (
    (trimmed.startsWith('"') && trimmed.endsWith('"')) ||
    (trimmed.startsWith("'") && trimmed.endsWith("'"))
  ) {
    return trimmed.slice(1, -1);
  }
  const parts = trimmed.split(".");
  if (parts.length < 2) return null;
  const modId = imports.get(parts[0] ?? "");
  const expName = parts[1];
  if (!modId || !expName) return null;
  let value = resolveWebpackExport(source, modId, expName, cache);
  for (let i = 2; i < parts.length && value && typeof value === "object"; i += 1) {
    value = (value[parts[i] ?? ""] as ConstValue | undefined) ?? null;
  }
  return value;
}

interface RawRegistryEntry {
  cmdId: number;
  domain: string;
  rawDomain: string;
  path: string;
  source: "registry-object" | "registry-helper" | "registry-enum";
}

interface EnumModuleIndex {
  moduleId: string;
  members: Map<string, number>;
}

function extractEnumModuleIndexes(source: string): EnumModuleIndex[] {
  const out: EnumModuleIndex[] = [];
  const enumRe =
    /([A-Za-z_$][\w$]*)=function\(([A-Za-z_$][\w$]*)\)\{\s*return\s+\2\[\2\.[A-Za-z_$][\w$]*=\d+/g;

  for (const enumMatch of source.matchAll(enumRe)) {
    const paramVar = enumMatch[2];
    const startIdx = enumMatch.index;
    if (!paramVar || startIdx === undefined) continue;

    const fnBrace = source.indexOf("{", startIdx);
    if (fnBrace < 0) continue;
    const fnClose = findMatchingClose(source, fnBrace, "{", "}", 20_000);
    if (fnClose < 0) continue;

    const enumBody = source.slice(fnBrace + 1, fnClose);
    const members = new Map<string, number>();
    const paramEsc = escapeRegExp(paramVar);
    const memberRe = new RegExp(
      `(?<![\\w$])${paramEsc}\\.([A-Za-z_$][\\w$]*)=(\\d+(?:[eE]\\d+)?)`,
      "g",
    );
    for (const mm of enumBody.matchAll(memberRe)) {
      const name = mm[1];
      const code = parseJsInt(mm[2] ?? "");
      if (name && code !== null) members.set(name, code);
    }
    if (members.size === 0) continue;

    const lookback = source.slice(Math.max(0, startIdx - 400), startIdx);
    const modMatches = [...lookback.matchAll(/["']([^"']{2,16})["']:function\(/g)];
    const moduleId = modMatches.at(-1)?.[1] ?? "";
    if (moduleId) out.push({ moduleId, members });
  }
  return out;
}

function extractLocalConstantRegistryEntries(
  source: string,
  rustById: Map<number, { domain: string; path: string }[]>,
): RawRegistryEntry[] {
  const results: RawRegistryEntry[] = [];
  const declRe = /const\s+(?:[A-Za-z_$][\w$]*=\d+,\s*){2,}[^;]{0,400}"\/api\/[^"]+"/g;

  for (const m of source.matchAll(declRe)) {
    const slice = m[0];
    const nums = [...slice.matchAll(/[A-Za-z_$][\w$]*=(\d{4,6})(?=[,;]|$)/g)]
      .map((nm) => parseJsInt(nm[1] ?? ""))
      .filter((n): n is number => n !== null && n >= 10_000 && n <= 40_000);
    const paths = [...slice.matchAll(/[A-Za-z_$][\w$]*="(\/api\/[^"]+)"/g)]
      .map((pm) => normalizeApiPath(pm[1] ?? ""))
      .filter((p) => p.startsWith("/api/"));
    if (nums.length < 2 || nums.length !== paths.length) continue;
    const anyKnown = nums.some((id) => rustById.has(id));
    if (!anyKnown) continue;

    for (let i = 0; i < nums.length; i += 1) {
      const cmdId = nums[i]!;
      const path = paths[i]!;
      const domain = rustById.get(cmdId)?.[0]?.domain ?? inferDomainFromPath(path);
      results.push({
        cmdId,
        domain,
        rawDomain: domain,
        path,
        source: "registry-helper",
      });
    }
  }
  return results;
}

function extractEnumRegistryEntries(source: string): RawRegistryEntry[] {
  const results: RawRegistryEntry[] = [];
  const enumRe =
    /([A-Za-z_$][\w$]*)=function\(([A-Za-z_$][\w$]*)\)\{\s*return\s+\2\[\2\.[A-Za-z_$][\w$]*=\d+/g;

  for (const enumMatch of source.matchAll(enumRe)) {
    const enumVar = enumMatch[1];
    const paramVar = enumMatch[2];
    const startIdx = enumMatch.index;
    if (!enumVar || !paramVar || startIdx === undefined) continue;

    const fnBrace = source.indexOf("{", startIdx);
    if (fnBrace < 0) continue;
    const fnClose = findMatchingClose(source, fnBrace, "{", "}", 20_000);
    if (fnClose < 0) continue;

    const enumBody = source.slice(fnBrace + 1, fnClose);
    const members = new Map<string, number>();
    const paramEsc = escapeRegExp(paramVar);
    const memberRe = new RegExp(
      `(?<![\\w$])${paramEsc}\\.([A-Za-z_$][\\w$]*)=(\\d+(?:[eE]\\d+)?)`,
      "g",
    );
    for (const mm of enumBody.matchAll(memberRe)) {
      const name = mm[1];
      const code = parseJsInt(mm[2] ?? "");
      if (name && code !== null) members.set(name, code);
    }
    if (members.size === 0) continue;

    const tail = source.slice(fnClose, Math.min(source.length, fnClose + 12_000));
    const endBoundary = tail.search(/\},\s*"[^"]+":function\(/);
    const scope = endBoundary > 0 ? tail.slice(0, endBoundary) : tail;

    const enumEsc = escapeRegExp(enumVar);
    const helpers: Array<{ name: string; rawDomain: string }> = [];
    for (const hm of scope.matchAll(
      /([A-Za-z_$][\w$]*)=\([^)]*\)=>\{Object\([^)]+\)\([^,]+,([^,]+),/g,
    )) {
      const name = hm[1];
      const rawDomain = hm[2]?.trim();
      if (name && rawDomain) helpers.push({ name, rawDomain });
    }

    for (const helper of helpers) {
      const fnEsc = escapeRegExp(helper.name);
      const callRe = new RegExp(
        `(?<![\\w$])${fnEsc}\\(${enumEsc}\\.([A-Za-z_$][\\w$]*),"([^"]+)"\\)`,
        "g",
      );
      for (const cm of scope.matchAll(callRe)) {
        const memberName = cm[1] ?? "";
        const rawPath = cm[2] ?? "";
        const cmdId = members.get(memberName);
        if (cmdId === undefined || !rawPath.startsWith("/")) continue;
        results.push({
          cmdId,
          domain: normalizeDomainName(helper.rawDomain),
          rawDomain: helper.rawDomain,
          path: normalizeApiPath(rawPath.split("?")[0] ?? rawPath),
          source: "registry-enum",
        });
      }
    }

    const tempAssignRe = new RegExp(
      `([A-Za-z_$][\\w$]*)=${enumEsc}\\.([A-Za-z_$][\\w$]*),([A-Za-z_$][\\w$]*)="([^"]+)",Object\\([^)]+\\)\\([^,]+,([^,]+),\\1,\\3\\)`,
      "g",
    );
    for (const tm of scope.matchAll(tempAssignRe)) {
      const memberName = tm[2] ?? "";
      const rawPath = tm[4] ?? "";
      const rawDomain = tm[5]?.trim() ?? "";
      const cmdId = members.get(memberName);
      if (cmdId === undefined || !rawPath.startsWith("/")) continue;
      results.push({
        cmdId,
        domain: normalizeDomainName(rawDomain),
        rawDomain,
        path: normalizeApiPath(rawPath.split("?")[0] ?? rawPath),
        source: "registry-enum",
      });
    }

    const directCallRe = new RegExp(
      `Object\\([^)]+\\)\\([^,]+,([^,]+),${enumEsc}\\.([A-Za-z_$][\\w$]*),"([^"]+)"\\)`,
      "g",
    );
    for (const dm of scope.matchAll(directCallRe)) {
      const rawDomain = dm[1]?.trim() ?? "";
      const memberName = dm[2] ?? "";
      const rawPath = dm[3] ?? "";
      const cmdId = members.get(memberName);
      if (cmdId === undefined || !rawPath.startsWith("/")) continue;
      results.push({
        cmdId,
        domain: normalizeDomainName(rawDomain),
        rawDomain,
        path: normalizeApiPath(rawPath.split("?")[0] ?? rawPath),
        source: "registry-enum",
      });
    }
  }

  return results;
}

function locateRegistryModuleSlice(source: string): string {
  const body = findWebpackModuleBody(source, "675T");
  return body ?? source;
}

/** Extract HTTP `(commandId, domain, path)` definitions from a bundle's central registry. */
export function extractRegistryEntries(source: string): RawRegistryEntry[] {
  const mod = locateRegistryModuleSlice(source);
  const byId = new Map<number, RawRegistryEntry>();
  const modImports = parseModuleImports(mod);
  const resolveCache = new Map<string, ConstValue | null>();

  const domVars = new Map<string, string>();
  for (const m of mod.matchAll(
    /(?:const|let|var|,)\s*([A-Za-z_$][\w$]*)=([A-Za-z_$][\w$]*(?:\.[A-Za-z_$][\w$]*)+)/g,
  )) {
    const varName = m[1];
    const expr = m[2];
    if (!varName || !expr || expr.includes("n(")) continue;
    domVars.set(varName, expr);
  }

  for (const m of mod.matchAll(
    /\{domainType:([A-Za-z_$][\w$.]*),commandId:(\d+(?:e\d+)?),path:"([^"]+)"\}/gi,
  )) {
    const domTok = m[1] ?? "";
    const cmdId = parseJsInt(m[2] ?? "");
    const rawPath = m[3] ?? "";
    if (cmdId === null || !rawPath.startsWith("/")) continue;
    const rawDomain = domVars.get(domTok) ?? domTok;
    byId.set(cmdId, {
      cmdId,
      domain: normalizeDomainName(rawDomain),
      rawDomain,
      path: normalizeApiPath(rawPath.split("?")[0] ?? rawPath),
      source: "registry-object",
    });
  }

  // Computed object entries such as `[ve.c]:{domainType:Ie,commandId:ve.c,path:ve.d}`.
  for (const m of mod.matchAll(
    /\{domainType:([A-Za-z_$][\w$.]*),commandId:([A-Za-z_$][\w$.]+),path:([A-Za-z_$][\w$.]+)\}/g,
  )) {
    const domTok = m[1] ?? "";
    const cmdExpr = m[2] ?? "";
    const pathExpr = m[3] ?? "";
    const resolvedId = resolveExprFromImports(source, modImports, cmdExpr, resolveCache);
    const resolvedPath = resolveExprFromImports(source, modImports, pathExpr, resolveCache);
    if (typeof resolvedId !== "number" || typeof resolvedPath !== "string") continue;
    if (!resolvedPath.startsWith("/")) continue;
    const rawDomain = domVars.get(domTok) ?? domTok;
    byId.set(resolvedId, {
      cmdId: resolvedId,
      domain: normalizeDomainName(rawDomain),
      rawDomain,
      path: normalizeApiPath(resolvedPath.split("?")[0] ?? resolvedPath),
      source: "registry-object",
    });
  }

  const helpers: Array<{ name: string; rawDomain: string }> = [];
  for (const m of mod.matchAll(
    /([A-Za-z_$][\w$]*)=\([^)]*\)=>\{Object\([^)]+\)\([^,]+,([^,]+),/g,
  )) {
    const name = m[1];
    const rawDomain = m[2];
    if (name && rawDomain) helpers.push({ name, rawDomain: rawDomain.trim() });
  }

  for (const helper of helpers) {
    const fnEsc = escapeRegExp(helper.name);
    const callRe = new RegExp(`(?<![\\w$])${fnEsc}\\((\\d+(?:e\\d+)?),"([^"]+)"\\)`, "gi");
    for (const m of mod.matchAll(callRe)) {
      const cmdId = parseJsInt(m[1] ?? "");
      const rawPath = m[2] ?? "";
      if (cmdId === null || !rawPath.startsWith("/")) continue;
      byId.set(cmdId, {
        cmdId,
        domain: normalizeDomainName(helper.rawDomain),
        rawDomain: helper.rawDomain,
        path: normalizeApiPath(rawPath.split("?")[0] ?? rawPath),
        source: "registry-helper",
      });
    }
  }

  // Inline IIFE helper calls such as `((e,t)=>{Object(A.a)(Oe,i.a.BANNER,e,t)})(Re.a,Re.c)`.
  for (const m of mod.matchAll(
    /\(\([^)]*\)=>\{Object\([^)]+\)\([^,]+,([^,]+),[^)]+\)\}\)\(([^,)]+),([^,)]+)\)/g,
  )) {
    const rawDomain = (m[1] ?? "").trim();
    const resolvedId = resolveExprFromImports(source, modImports, m[2] ?? "", resolveCache);
    const resolvedPath = resolveExprFromImports(source, modImports, m[3] ?? "", resolveCache);
    if (typeof resolvedId !== "number" || typeof resolvedPath !== "string") continue;
    if (!resolvedPath.startsWith("/")) continue;
    byId.set(resolvedId, {
      cmdId: resolvedId,
      domain: normalizeDomainName(rawDomain),
      rawDomain,
      path: normalizeApiPath(resolvedPath.split("?")[0] ?? resolvedPath),
      source: "registry-helper",
    });
  }

  const enumEntries = extractEnumRegistryEntries(source);
  const combined = new Map<string, RawRegistryEntry>();
  for (const entry of byId.values()) {
    combined.set(`${entry.cmdId}:${entry.path}`, entry);
  }
  for (const entry of enumEntries) {
    const key = `${entry.cmdId}:${entry.path}`;
    if (!combined.has(key)) combined.set(key, entry);
  }

  return [...combined.values()].toSorted(
    (a, b) => a.cmdId - b.cmdId || a.path.localeCompare(b.path),
  );
}

/** Extract WebSocket command constants (`AUTHEN`, `SignalCommands`, `E2eeMap`, close codes). */
export function extractWsCommands(source: string): WsCommandConstant[] {
  const out = new Map<string, WsCommandConstant>();

  const collectPairs = (body: string, group: WsCommandConstant["group"], prefix = ""): void => {
    for (const m of body.matchAll(/([A-Z][A-Z0-9_]+):(\d+(?:[eE]\d+)?)/g)) {
      const rawName = m[1];
      const code = parseJsInt(m[2] ?? "");
      if (!rawName || code === null) continue;
      const name = prefix ? `${prefix}_${rawName}` : rawName;
      out.set(`${group}:${name}:${code}`, { name, code, group });
    }
  };

  const collectEnumAround = (needle: string, group: WsCommandConstant["group"]): void => {
    const idx = source.indexOf(needle);
    if (idx < 0) return;
    const open = source.lastIndexOf("{", idx);
    if (open < 0 || idx - open > 3000) return;
    const close = findMatchingClose(source, open, "{", "}", 8000);
    if (close < 0) return;
    collectPairs(source.slice(open + 1, close), group);
  };

  collectEnumAround("PUSH_MSG_1_1:501", "ws");
  collectEnumAround("PUSH_MSG_GROUP:521", "ws");
  collectEnumAround("MSG_11_PC_SF_ID:713", "e2ee");
  collectEnumAround("NOT_AUTHENTICATED:3e3", "close");

  const sigIdx = source.indexOf("SignalCommands:");
  if (sigIdx >= 0) {
    const open = source.indexOf("{", sigIdx);
    const close = open >= 0 ? findMatchingClose(source, open, "{", "}", 8000) : -1;
    if (open >= 0 && close > open) {
      const outer = source.slice(open + 1, close);
      for (const m of outer.matchAll(/([A-Z][A-Z0-9_]+):\{/g)) {
        const subName = m[1];
        const subOpen = (m.index ?? 0) + m[0].length - 1;
        const subClose = findMatchingClose(outer, subOpen, "{", "}", 4000);
        if (subName && subClose > subOpen) {
          collectPairs(outer.slice(subOpen + 1, subClose), "signal", subName);
        }
      }
    }
  }

  return [...out.values()].toSorted(
    (a, b) => a.code - b.code || a.group.localeCompare(b.group) || a.name.localeCompare(b.name),
  );
}

function scanProtoFiles(appDir: string): ProtoFileInfo[] {
  const results: ProtoFileInfo[] = [];
  const walk = (dir: string, depth: number): void => {
    if (depth > 5) return;
    let entries;
    try {
      entries = readdirSync(dir, { withFileTypes: true });
    } catch {
      return;
    }
    for (const entry of entries) {
      const name = entry.name;
      if (name === "node_modules" || name === ".git" || name === "__pycache__") continue;
      const full = join(dir, name);
      if (entry.isDirectory()) {
        walk(full, depth + 1);
      } else if (entry.isFile() && name.endsWith(".proto")) {
        const buf = readRegularFileIfWithinLimit(full, 5_000_000);
        if (!buf) continue;
        try {
          const text = buf.toString("utf8");
          const syntax = text.match(/^\s*syntax\s*=\s*"([^"]+)"/m)?.[1];
          const packageName = text.match(/^\s*package\s+([A-Za-z0-9_.]+)\s*;/m)?.[1];
          const messages = [
            ...new Set(
              [...text.matchAll(/^\s*message\s+([A-Za-z_]\w*)\s*\{/gm)]
                .map((m) => m[1] ?? "")
                .filter(Boolean),
            ),
          ].toSorted();
          const enums = [
            ...new Set(
              [...text.matchAll(/^\s*enum\s+([A-Za-z_]\w*)\s*\{/gm)]
                .map((m) => m[1] ?? "")
                .filter(Boolean),
            ),
          ].toSorted();
          results.push({
            file: relative(appDir, full),
            syntax,
            packageName,
            messageCount: messages.length,
            messages,
            enums,
          });
        } catch {
          // Skip unreadable .proto files
        }
      }
    }
  };
  walk(appDir, 0);
  return results.toSorted((a, b) => a.file.localeCompare(b.file));
}

export function scanIpcGlobals(appDir: string): string[] {
  const candidates = [
    join(appDir, "main-dist", "preload-render.js"),
    join(appDir, "preload-render.js"),
  ];
  const globals = new Set<string>();
  for (const filePath of candidates) {
    const buf = readRegularFileIfWithinLimit(filePath, 10_000_000);
    if (!buf) continue;
    const text = buf.toString("utf8");
    for (const m of text.matchAll(/exposeInMainWorld\(\s*["'](\$z[A-Za-z0-9_]+)["']/g)) {
      if (m[1]) globals.add(m[1]);
    }
    if (globals.size > 0) break;
  }
  return [...globals].toSorted();
}

function collectObjectLiteralsInCall(body: string, fnRegex: RegExp): string[] {
  const keys: string[] = [];
  for (const m of body.matchAll(fnRegex)) {
    const start = (m.index ?? 0) + m[0].length - 1;
    if (body[start] !== "{") continue;
    const close = findMatchingClose(body, start, "{", "}", 8000);
    if (close > start) {
      keys.push(...extractTopLevelObjectKeys(body.slice(start + 1, close)));
    }
  }
  return keys;
}

function extractParamKeysFromMethodBody(body: string): {
  paramKeys: string[];
  queryKeys: string[];
  encryption: EncryptionKind;
  signed: boolean;
} {
  const paramKeys = new Set<string>();
  const queryKeys = new Set<string>();

  const hasEncodeAes = /encodeAES\s*\(|_?encodeParams_?\s*\(/.test(body);
  const hasEncryptParam = /encryptParam\s*\(/.test(body);
  const signed = /getSignKey|signkey/i.test(body);

  let encryption: EncryptionKind = "unknown";
  if (hasEncryptParam) encryption = "encryptParam";
  else if (hasEncodeAes) encryption = "encodeAES";
  else if (/(?:this|\w+)\._(?:get|post)/.test(body)) encryption = "plain";

  // 1. Direct JSON.stringify({ ... }) inside encodeAES or standalone
  for (const key of collectObjectLiteralsInCall(body, /JSON\.stringify\(\{/g)) {
    paramKeys.add(key);
  }
  // 2. encryptParam({ ... }, ...) and encodeParams({ ... })
  for (const key of collectObjectLiteralsInCall(body, /(?:encryptParam|encodeParams)\(\{/g)) {
    paramKeys.add(key);
  }
  // 3. Variables passed to JSON.stringify(v), encryptParam(v), encodeAES(v), _encodeParams(v), or _constructUrlParams(v)
  const payloadVars = new Set<string>();
  for (const m of body.matchAll(
    /(?:JSON\.stringify|encryptParam|encodeAES|_?encodeParams_?|_constructUrlParams)\(([A-Za-z_$][\w$]*)[,)]/g,
  )) {
    if (m[1]) payloadVars.add(m[1]);
  }
  const addInlineJsonStringKeys = (snippet: string): void => {
    for (const jm of snippet.matchAll(/\\?"([A-Za-z_][A-Za-z0-9_]*)\\?"\s*:/g)) {
      const k = jm[1];
      if (k && !IGNORED_PARAM_KEYS.has(k) && k !== "Content-Type") paramKeys.add(k);
    }
  };
  for (const jm of body.matchAll(/encodeAES\(\s*(['"`])(\{[\s\S]{0,400}?)\1/g)) {
    addInlineJsonStringKeys(jm[2] ?? "");
  }
  for (const jm of body.matchAll(/['"]\{\s*\\?"[A-Za-z_][A-Za-z0-9_]*\\?"\s*:[^;]{0,300}?\}/g)) {
    addInlineJsonStringKeys(jm[0]);
  }
  for (const varName of payloadVars) {
    const esc = escapeRegExp(varName);
    for (const key of collectObjectLiteralsInCall(body, new RegExp(`(?<![\\w$])${esc}=\\{`, "g"))) {
      paramKeys.add(key);
    }
    for (const key of collectObjectLiteralsInCall(
      body,
      new RegExp(
        `(?<![\\w$])${esc}=Object\\([^)]+\\)\\(Object\\([^)]+\\)\\(\\{\\},this\\._getCommonParamsObj\\(\\)\\),\\{\\},\\{`,
        "g",
      ),
    )) {
      if (key !== "params") paramKeys.add(key);
    }
    for (const m of body.matchAll(
      new RegExp(`(?<![\\w$])${esc}\\.([A-Za-z_$][\\w$]*)=(?!=)`, "g"),
    )) {
      const k = m[1];
      if (k && !IGNORED_PARAM_KEYS.has(k)) paramKeys.add(k);
    }
  }
  // 4. FormData fields and direct inline form-encoded POST bodies (e.g. `"token="+e`)
  for (const fm of body.matchAll(/\.append\(\s*["']([A-Za-z_][A-Za-z0-9_]*)["']\s*,/g)) {
    if (fm[1] && !IGNORED_PARAM_KEYS.has(fm[1])) paramKeys.add(fm[1]);
  }
  for (const bm of body.matchAll(/this\._post\([^,]+,\s*["']([A-Za-z_][A-Za-z0-9_]*)=["']\s*\+/g)) {
    const k = bm[1];
    if (k && k !== "params" && !IGNORED_PARAM_KEYS.has(k)) paramKeys.add(k);
  }
  // 5. Direct query object merged with _getCommonParamsObj() and `&key=` query concatenations
  for (const key of collectObjectLiteralsInCall(body, /_getCommonParamsObj\(\)\),\{\},\{/g)) {
    if (key !== "params") queryKeys.add(key);
  }
  for (const key of collectObjectLiteralsInCall(body, /_constructUrlParams\(\{/g)) {
    if (key !== "params") paramKeys.add(key);
  }
  for (const qm of body.matchAll(/&([A-Za-z_][A-Za-z0-9_]*)=["']\s*\+/g)) {
    const k = qm[1];
    if (k && k !== "params" && k !== "zpw_ver" && k !== "zpw_type") queryKeys.add(k);
  }
  // 6. Fallback for plain requests passing an object literal directly to _get/_post
  if (paramKeys.size === 0 && encryption === "plain") {
    for (const key of collectObjectLiteralsInCall(body, /this\._(?:get|post)\([^,]+,\{/g)) {
      paramKeys.add(key);
    }
  }

  return {
    paramKeys: [...paramKeys].toSorted(),
    queryKeys: [...queryKeys].filter((k) => !paramKeys.has(k)).toSorted(),
    encryption,
    signed,
  };
}

/** Collect caller-side property accesses on the resolved value of a service method. */
export function extractResponseHints(
  source: string,
  methodName: string,
  maxCallers = 12,
): string[] {
  const hints = new Set<string>();
  const needle = `.${methodName}(`;
  let pos = 0;
  let seen = 0;

  const collectProps = (varName: string, scope: string): void => {
    const esc = escapeRegExp(varName);
    const re = new RegExp(
      `(?<![\\w$])${esc}\\??\\.([A-Za-z_$][\\w$]*)(?:\\??\\.([A-Za-z_$][\\w$]*))?(?![\\w$])`,
      "g",
    );
    for (const m of scope.matchAll(re)) {
      const first = m[1];
      const second = m[2];
      if (!first || IGNORED_RESPONSE_PROPS.has(first)) continue;
      if (
        second &&
        !IGNORED_RESPONSE_PROPS.has(second) &&
        (first === "data" || first === "result")
      ) {
        hints.add(`${first}.${second}`);
      } else {
        hints.add(first);
      }
    }
  };

  const addDestructuredHints = (pattern: string, prefix = ""): void => {
    for (const key of extractTopLevelObjectKeys(pattern)) {
      if (IGNORED_RESPONSE_PROPS.has(key)) continue;
      hints.add(prefix ? `${prefix}.${key}` : key);
    }
    for (const nested of pattern.matchAll(/([A-Za-z_$][\w$]*)\s*:\s*\{([^{}]{1,200})\}/g)) {
      const parentKey = nested[1];
      if (!parentKey || IGNORED_RESPONSE_PROPS.has(parentKey)) continue;
      const nextPrefix = prefix ? `${prefix}.${parentKey}` : parentKey;
      for (const innerKey of extractTopLevelObjectKeys(nested[2] ?? "")) {
        if (!IGNORED_RESPONSE_PROPS.has(innerKey)) hints.add(`${nextPrefix}.${innerKey}`);
      }
    }
  };

  while (seen < maxCallers) {
    const idx = source.indexOf(needle, pos);
    if (idx < 0) break;
    pos = idx + needle.length;
    const prev = source[idx - 1] ?? "";
    if (!/[\w$)]/.test(prev)) continue;
    seen += 1;

    const callParenOpen = idx + needle.length - 1;
    const callParenClose = findMatchingClose(source, callParenOpen, "(", ")", 1200);
    if (callParenClose > callParenOpen) {
      let chainedCursor = callParenClose + 1;
      for (let hop = 0; hop < 2; hop += 1) {
        const chained = source.slice(chainedCursor, Math.min(source.length, chainedCursor + 180));
        const passThrough = chained.match(/^\s*\.then\([A-Za-z_$][\w$.]*\)/);
        if (passThrough) {
          chainedCursor += passThrough[0].length;
          continue;
        }
        const thenIdent = chained.match(/^\s*\.then\(\(?([A-Za-z_$][\w$]*)\)?=>/);
        if (thenIdent?.[1]) {
          const bodyStart = chainedCursor + thenIdent[0].length;
          const bodySlice = source.slice(bodyStart, Math.min(source.length, bodyStart + 450));
          collectProps(thenIdent[1], bodySlice);
          for (const dm of bodySlice.matchAll(/data\.data\.([A-Za-z_$][\w$]*)/g)) {
            if (dm[1] && !IGNORED_RESPONSE_PROPS.has(dm[1])) hints.add(`data.data.${dm[1]}`);
          }
          break;
        }
        const thenDestr = chained.match(/^\s*\.then\(\(\{/);
        if (thenDestr) {
          const openBrace = chainedCursor + thenDestr[0].length - 1;
          const closeBrace = findMatchingClose(source, openBrace, "{", "}", 500);
          if (closeBrace > openBrace) {
            const tail = source.slice(closeBrace + 1, closeBrace + 10);
            if (/^\s*\)\s*=>/.test(tail) || /^\s*=>/.test(tail)) {
              addDestructuredHints(source.slice(openBrace + 1, closeBrace));
              break;
            }
          }
        }
        break;
      }
    }

    const before = source.slice(Math.max(0, idx - 180), idx);
    const awaitMatch = before.match(
      /(?:const|let|var)\s+([A-Za-z_$][\w$]*)=await\s+[A-Za-z_$][\w$.]*$/,
    );
    if (awaitMatch?.[1]) {
      const startAfter = callParenClose > callParenOpen ? callParenClose + 1 : idx;
      const scope = source.slice(startAfter, Math.min(source.length, startAfter + 650));
      collectProps(awaitMatch[1], scope);
    } else {
      const awaitTail = before.match(/=\s*await\s+[A-Za-z_$][\w$.]*$/);
      if (awaitTail && awaitTail.index !== undefined) {
        const closeBraceIdx = before.slice(0, awaitTail.index).trimEnd().length - 1;
        const absClose = Math.max(0, idx - 180) + closeBraceIdx;
        if (source[absClose] === "}") {
          let depth = 0;
          let openBrace = -1;
          for (let j = absClose; j >= Math.max(0, absClose - 320); j -= 1) {
            if (source[j] === "}") depth += 1;
            else if (source[j] === "{") {
              depth -= 1;
              if (depth === 0) {
                openBrace = j;
                break;
              }
            }
          }
          if (openBrace >= 0) {
            const declPrefix = source.slice(Math.max(0, openBrace - 16), openBrace);
            if (/(?:const|let|var)\s+$/.test(declPrefix)) {
              addDestructuredHints(source.slice(openBrace + 1, absClose));
            }
          }
        }
      }
    }
  }

  return [...hints].toSorted().slice(0, 24);
}

interface ParsedMethodInfo {
  method: ExtractedMethodCall;
  paths: string[];
  cmdIds: number[];
  enumCmdIds: number[];
}

function extractDestructuredFromMethodBody(body: string): string[] {
  const hints = new Set<string>();
  for (const m of body.matchAll(/\{([^{}]{1,160})\}\s*=\s*null\s*!=\s*[A-Za-z_$][\w$]*\s*\?/g)) {
    for (const k of extractTopLevelObjectKeys(m[1] ?? "")) {
      if (!IGNORED_RESPONSE_PROPS.has(k)) hints.add(k);
    }
  }
  return [...hints];
}

function parseServiceMethods(
  source: string,
  knownCmdIds: Set<number>,
  includeResponseHints: boolean,
  externalSource?: string,
  externalCache?: Map<string, ConstValue | null>,
  enumModules: EnumModuleIndex[] = [],
): ParsedMethodInfo[] {
  const results: ParsedMethodInfo[] = [];
  const methodRe = /(?:static\s+(?:async\s+)?|(?<![.\w$])async\s+)([A-Za-z_$][\w$]*)\s*\(/g;
  const seenOffsets = new Set<number>();
  const resolveSrc = externalSource ?? source;
  const cache = externalCache ?? new Map<string, ConstValue | null>();
  const SKIP_NAMES = new Set(["if", "for", "while", "switch", "catch", "function", "return"]);
  const enumByModId = new Map(enumModules.map((em) => [em.moduleId, em.members]));

  // Lazily build chunk-level `alias=s("modId")` map only when an imported cmdId ref appears.
  let chunkImports: Map<string, string> | null = null;
  const getChunkImports = (): Map<string, string> => {
    if (chunkImports) return chunkImports;
    chunkImports = new Map<string, string>();
    for (const im of source.matchAll(
      /(?:^|[,;\s{(])([A-Za-z_$][\w$]*)=[A-Za-z_$][\w$]*\("([^"]+)"\)/g,
    )) {
      if (im[1] && im[2]) chunkImports.set(im[1], im[2]);
    }
    return chunkImports;
  };

  for (const m of source.matchAll(methodRe)) {
    const name = m[1];
    const startIdx = m.index ?? -1;
    if (!name || SKIP_NAMES.has(name) || startIdx < 0 || seenOffsets.has(startIdx)) continue;
    const parenOpen = source.indexOf("(", startIdx);
    if (parenOpen < 0) continue;
    const parenClose = findMatchingClose(source, parenOpen, "(", ")", 2000);
    if (parenClose < 0) continue;
    const braceOpen = source.indexOf("{", parenClose);
    if (braceOpen < 0 || braceOpen - parenClose > 16) continue;
    const braceClose = findMatchingClose(source, braceOpen, "{", "}", 20_000);
    if (braceClose < 0) continue;

    seenOffsets.add(startIdx);
    const body = source.slice(braceOpen + 1, braceClose);
    const hasHttpCall =
      /\._(?:get|post|postSendMsg)\s*\(/.test(body) ||
      body.includes("/api/") ||
      (/\bnew\s+[A-Za-z_$][\w$]*\b/.test(body) && /\.run\s*\(/.test(body));
    if (!hasHttpCall) {
      continue;
    }

    const paths = [
      ...new Set(
        [...body.matchAll(/"(\/(?:api|keepalive)[^"\\]{0,120})"/g)]
          .map((pm) => normalizeApiPath((pm[1] ?? "").split("?")[0] ?? ""))
          .filter((p) => p.startsWith("/api/") || p === "/keepalive"),
      ),
    ];

    const cmdIds: number[] = [];
    const callMethodRe = /\._(?:get|post|postSendMsg)\(/g;
    for (const cm of body.matchAll(callMethodRe)) {
      const callParenOpen = (cm.index ?? 0) + cm[0].length - 1;
      const callParenClose = findMatchingClose(body, callParenOpen, "(", ")", 1200);
      const argsSlice =
        callParenClose > callParenOpen
          ? body.slice(callParenOpen + 1, callParenClose)
          : body.slice(callParenOpen + 1, callParenOpen + 600);
      for (const numMatch of argsSlice.matchAll(/,\s*(\d+(?:e\d+)?)(?=\s*(?:,|$))/gi)) {
        const cid = parseJsInt(numMatch[1] ?? "");
        if (cid !== null && (knownCmdIds.has(cid) || (cid >= 1_000 && cid <= 40_000))) {
          cmdIds.push(cid);
        }
      }
      // Resolve imported webpack constant cmdId args like `jl.default._get(s, null, nse.a)`.
      for (const refMatch of argsSlice.matchAll(
        /,\s*([A-Za-z_$][\w$]*\.[A-Za-z_$][\w$.]*)(?=\s*(?:,|$))/g,
      )) {
        const ref = refMatch[1] ?? "";
        if (ref.startsWith("this.") || ref.startsWith("null")) continue;
        const resolved = resolveExprFromImports(resolveSrc, getChunkImports(), ref, cache);
        if (typeof resolved === "number" && knownCmdIds.has(resolved)) {
          cmdIds.push(resolved);
        }
      }
    }
    for (const cm of body.matchAll(/\b[A-Za-z_$]\s*=\s*(\d{4,5})\b/g)) {
      const cid = parseJsInt(cm[1] ?? "");
      if (cid !== null && knownCmdIds.has(cid)) cmdIds.push(cid);
    }

    const enumCmdIds: number[] = [];
    if (enumByModId.size > 0) {
      const lookback = source.slice(Math.max(0, startIdx - 12_000), startIdx);
      const localImports = new Map<string, string>();
      for (const [k, v] of getChunkImports()) localImports.set(k, v);
      for (const im of lookback.matchAll(
        /(?:^|[,;\s{(])([A-Za-z_$][\w$]*)=[A-Za-z_$][\w$]*\("([^"]+)"\)/g,
      )) {
        if (im[1] && im[2]) localImports.set(im[1], im[2]);
      }
      for (const [alias, modId] of localImports) {
        const members = enumByModId.get(modId);
        if (!members) continue;
        const aliasEsc = escapeRegExp(alias);
        for (const em of body.matchAll(
          new RegExp(`(?<![\\w$])${aliasEsc}\\.a\\.([A-Za-z_$][\\w$]*)`, "g"),
        )) {
          const cid = members.get(em[1] ?? "");
          if (cid !== undefined) enumCmdIds.push(cid);
        }
      }
    }

    if (paths.length === 0 && cmdIds.length === 0 && enumCmdIds.length === 0) continue;

    let httpMethod: "GET" | "POST" | "UNKNOWN" = "UNKNOWN";
    if (
      /\._postSendMsg\s*\(|\._post\s*\(/.test(body) ||
      /new\s+[A-Za-z_$][\w$]*\([^)]*\.post\b/.test(body)
    ) {
      httpMethod = "POST";
    }
    if (
      (/\._get\s*\(/.test(body) ||
        (/\bnew\s+[A-Za-z_$][\w$]*\b/.test(body) && /\.run\s*\(/.test(body))) &&
      httpMethod === "UNKNOWN"
    ) {
      httpMethod = "GET";
    }

    const { paramKeys, queryKeys, encryption, signed } = extractParamKeysFromMethodBody(body);
    const callerHints = includeResponseHints ? extractResponseHints(source, name) : [];
    const inlineHints = includeResponseHints ? extractDestructuredFromMethodBody(body) : [];
    const responseHints = [...new Set([...callerHints, ...inlineHints])].toSorted().slice(0, 24);

    results.push({
      method: {
        name,
        httpMethod,
        encryption,
        signed,
        paramKeys,
        queryKeys,
        responseHints,
      },
      paths,
      cmdIds: [...new Set(cmdIds)],
      enumCmdIds: [...new Set(enumCmdIds)],
    });
  }

  return results;
}

export interface ExtractBundleOptions {
  rustRegistry?: RegistryIndex;
  includeResponseHints?: boolean;
  bundleLabel?: string;
  externalModuleSource?: string;
  externalModuleCache?: Map<string, ConstValue | null>;
}

/**
 * Pure static extractor over a single JS bundle string.
 * Designed for deterministic unit testing and multi-bundle aggregation.
 */
export function extractFromBundleSource(
  source: string,
  options: ExtractBundleOptions = {},
): {
  domains: Record<string, string>;
  endpoints: ExtractedEndpoint[];
  wsCommands: WsCommandConstant[];
} {
  const rustRegistry = options.rustRegistry ?? {
    byPath: new Map(),
    byId: new Map(),
    all: [],
  };
  const rustById = new Map(rustRegistry.all.map((c) => [c.id, c]));
  const bundleFile = options.bundleLabel ?? "<memory>";
  const includeResponseHints = options.includeResponseHints ?? true;

  const domains = extractDomainEnum(source);
  const registryEntries = [
    ...extractRegistryEntries(source),
    ...extractLocalConstantRegistryEntries(source, rustRegistry.byId),
  ];
  const enumModules = extractEnumModuleIndexes(source);
  const wsCommands = extractWsCommands(source);

  const byPath = new Map<string, ExtractedEndpoint>();
  const byCmdId = new Map<number, ExtractedEndpoint>();
  const enumByCmdId = new Map<number, ExtractedEndpoint[]>();
  const allRegistryEndpoints: ExtractedEndpoint[] = [];

  for (const entry of registryEntries) {
    const rustByPathMatch =
      rustRegistry.byPath.get(entry.path)?.find((c) => c.id === entry.cmdId) ??
      rustRegistry.byPath.get(entry.path)?.[0];
    const rustByIdSpecs = rustRegistry.byId.get(entry.cmdId) ?? [];
    const rustMatch =
      entry.source === "registry-enum"
        ? (rustByPathMatch ?? (rustByIdSpecs.length === 1 ? rustByIdSpecs[0] : undefined))
        : (rustByIdSpecs[0] ?? rustByPathMatch);

    const endpoint: ExtractedEndpoint = {
      cmdId: entry.cmdId,
      domain: entry.domain,
      rawDomain: entry.rawDomain,
      path: entry.path,
      source: entry.source,
      bundleFile,
      rustRegistered: Boolean(rustMatch),
      rustDomain: rustMatch?.domain,
      rustPath: rustMatch?.path,
      methods: [],
    };
    allRegistryEndpoints.push(endpoint);

    if (entry.source === "registry-enum") {
      const list = enumByCmdId.get(entry.cmdId) ?? [];
      list.push(endpoint);
      enumByCmdId.set(entry.cmdId, list);
    } else if (!byCmdId.has(entry.cmdId)) {
      byCmdId.set(entry.cmdId, endpoint);
    }
    if (!byPath.has(entry.path)) byPath.set(entry.path, endpoint);
  }

  const knownCmdIds = new Set<number>([...byCmdId.keys(), ...rustById.keys()]);
  const methods = parseServiceMethods(
    source,
    knownCmdIds,
    includeResponseHints,
    options.externalModuleSource,
    options.externalModuleCache,
    enumModules,
  );

  for (const info of methods) {
    const targetEndpoints = new Set<ExtractedEndpoint>();
    for (const cid of info.enumCmdIds) {
      for (const ep of enumByCmdId.get(cid) ?? []) {
        targetEndpoints.add(ep);
      }
    }
    for (const cid of info.cmdIds) {
      let ep = byCmdId.get(cid);
      if (!ep) {
        const rustMatch = rustById.get(cid);
        if (rustMatch) {
          ep = {
            cmdId: rustMatch.id,
            domain: rustMatch.domain,
            path: rustMatch.path,
            source: "call-site",
            bundleFile,
            rustRegistered: true,
            rustDomain: rustMatch.domain,
            rustPath: rustMatch.path,
            methods: [],
          };
          byCmdId.set(cid, ep);
          if (!byPath.has(ep.path)) byPath.set(ep.path, ep);
        }
      }
      if (ep) targetEndpoints.add(ep);
    }
    const inferredCmdId =
      info.paths.length === 1 && info.cmdIds.length === 1 ? info.cmdIds[0] : null;
    for (const p of info.paths) {
      let ep = byPath.get(p);
      if (!ep) {
        const rustByPath = rustRegistry.byPath.get(p)?.[0];
        const rustByIdMatch = inferredCmdId !== null ? rustById.get(inferredCmdId) : undefined;
        const rustMatch = rustByPath ?? rustByIdMatch;
        const resolvedCmdId = rustByPath?.id ?? inferredCmdId ?? null;
        ep = {
          cmdId: resolvedCmdId,
          domain: rustMatch?.domain ?? inferDomainFromPath(p),
          path: p,
          source: "call-site",
          bundleFile,
          rustRegistered: Boolean(rustMatch),
          rustDomain: rustMatch?.domain,
          rustPath: rustMatch?.path,
          methods: [],
        };
        byPath.set(p, ep);
        if (ep.cmdId !== null && !byCmdId.has(ep.cmdId)) byCmdId.set(ep.cmdId, ep);
      }
      targetEndpoints.add(ep);
    }

    for (const ep of targetEndpoints) {
      if (!ep.methods.some((existing) => existing.name === info.method.name)) {
        ep.methods.push(info.method);
      }
    }
  }

  const allEndpoints = [
    ...new Set([...allRegistryEndpoints, ...byCmdId.values(), ...byPath.values()]),
  ].toSorted((a, b) => {
    const idA = a.cmdId ?? Number.MAX_SAFE_INTEGER;
    const idB = b.cmdId ?? Number.MAX_SAFE_INTEGER;
    return idA - idB || a.path.localeCompare(b.path);
  });

  return { domains, endpoints: allEndpoints, wsCommands };
}

function inferDomainFromPath(path: string): string {
  const seg = path.split("/").filter(Boolean)[1] ?? "";
  if (!seg) return "Unknown";
  return normalizeDomainName(seg);
}

function findCandidateJsBundles(appDir: string): string[] {
  const found: Array<{ path: string; size: number }> = [];
  const walk = (dir: string, depth: number): void => {
    if (depth > 4) return;
    let names: string[];
    try {
      names = readdirSync(dir);
    } catch {
      return;
    }
    for (const name of names) {
      if (SKIP_DIR_NAMES.has(name)) continue;
      const full = join(dir, name);
      let st;
      try {
        st = statSync(full);
      } catch {
        continue;
      }
      if (st.isDirectory()) {
        walk(full, depth + 1);
      } else if (name.endsWith(".js") && st.size > 0 && st.size <= MAX_JS_BYTES) {
        found.push({ path: full, size: st.size });
      }
    }
  };
  walk(appDir, 0);

  // Prioritize the main renderer bundle first so duplicate modules resolve cleanly.
  return found
    .toSorted((a, b) => {
      const score = (p: string): number => {
        if (p.includes("compact-app-pc.")) return 0;
        if (p.includes("main-startup.")) return 1;
        if (p.includes("login-startup.")) return 2;
        if (p.includes("shared-worker.")) return 3;
        if (p.includes("main.js")) return 4;
        return 5;
      };
      return score(a.path) - score(b.path) || b.size - a.size;
    })
    .map((f) => f.path);
}

function computeRegistryDiff(
  endpoints: ExtractedEndpoint[],
  rustRegistry: RegistryIndex,
): RegistryDiff {
  const bundlePrimaryById = new Map<number, ExtractedEndpoint>();
  const bundleEnumEntries: ExtractedEndpoint[] = [];

  for (const ep of endpoints) {
    if (ep.cmdId === null) continue;
    if (ep.source === "registry-enum") {
      bundleEnumEntries.push(ep);
      continue;
    }
    const prev = bundlePrimaryById.get(ep.cmdId);
    if (!prev || (prev.source === "call-site" && ep.source !== "call-site")) {
      bundlePrimaryById.set(ep.cmdId, ep);
    }
  }

  const bundleEntries: ExtractedEndpoint[] = [...bundlePrimaryById.values()];
  const seenKeys = new Set(bundleEntries.map((ep) => `${ep.cmdId}:${normalizeApiPath(ep.path)}`));
  for (const ep of bundleEnumEntries) {
    const key = `${ep.cmdId}:${normalizeApiPath(ep.path)}`;
    if (!seenKeys.has(key)) {
      seenKeys.add(key);
      bundleEntries.push(ep);
    }
  }

  const missingFromRust: RegistryDiff["missingFromRust"] = [];
  const pathMismatches: RegistryDiff["pathMismatches"] = [];
  const matchedRustKeys = new Set<string>();
  let matchedCount = 0;

  for (const ep of bundleEntries) {
    if (ep.cmdId === null) continue;
    const rustSpecs = rustRegistry.byId.get(ep.cmdId) ?? [];
    if (rustSpecs.length === 0) {
      missingFromRust.push({ cmdId: ep.cmdId, domain: ep.domain, path: ep.path });
      continue;
    }
    const normEpPath = normalizeApiPath(ep.path);
    const exact = rustSpecs.find((r) => normalizeApiPath(r.path) === normEpPath);
    if (exact) {
      matchedRustKeys.add(`${exact.id}:${normalizeApiPath(exact.path)}`);
      matchedCount += 1;
    } else {
      const first = rustSpecs[0]!;
      matchedRustKeys.add(`${first.id}:${normalizeApiPath(first.path)}`);
      pathMismatches.push({ cmdId: ep.cmdId, bundlePath: ep.path, rustPath: first.path });
      matchedCount += 1;
    }
  }

  const onlyInRust: RegistryDiff["onlyInRust"] = [];
  for (const r of rustRegistry.all) {
    const key = `${r.id}:${normalizeApiPath(r.path)}`;
    if (!matchedRustKeys.has(key)) {
      onlyInRust.push({ cmdId: r.id, domain: r.domain, path: r.path });
    }
  }

  return {
    rustTotal: rustRegistry.all.length,
    bundleTotal: bundleEntries.length,
    matchedCount,
    missingFromRust: missingFromRust.toSorted((a, b) => a.cmdId - b.cmdId),
    onlyInRust: onlyInRust.toSorted((a, b) => a.cmdId - b.cmdId),
    pathMismatches: pathMismatches.toSorted((a, b) => a.cmdId - b.cmdId),
  };
}

function mergeMethods(target: ExtractedMethodCall[], incoming: ExtractedMethodCall[]): void {
  for (const method of incoming) {
    const existing = target.find((m) => m.name === method.name);
    if (!existing) {
      target.push(method);
      continue;
    }
    if (existing.httpMethod === "UNKNOWN" && method.httpMethod !== "UNKNOWN") {
      existing.httpMethod = method.httpMethod;
    }
    if (existing.encryption === "unknown" && method.encryption !== "unknown") {
      existing.encryption = method.encryption;
    }
    existing.signed = existing.signed || method.signed;
    existing.paramKeys = [...new Set([...existing.paramKeys, ...method.paramKeys])].toSorted();
    existing.queryKeys = [...new Set([...existing.queryKeys, ...method.queryKeys])].toSorted();
    existing.responseHints = [
      ...new Set([...existing.responseHints, ...method.responseHints]),
    ].toSorted();
  }
}

export interface RunExtractOptions {
  inputPath: string;
  workDir?: string;
  domain: string;
  filter?: string;
  keepUnpacked: boolean;
  includeResponseHints: boolean;
  registryPath?: string;
}

export function runExtract(options: RunExtractOptions): ExtractReport {
  const unpacked = prepareUnpackedApp({
    inputPath: options.inputPath,
    workDir: options.workDir,
    jsOnly: true,
  });

  try {
    const rustRegistry = loadHttpRegistry(options.registryPath);
    const pkgPath = join(unpacked.appDir, "package.json");
    let appVersion: string | undefined;
    if (existsSync(pkgPath)) {
      try {
        const pkg = JSON.parse(readFileSync(pkgPath, "utf8")) as { version?: string };
        if (typeof pkg.version === "string") appVersion = pkg.version;
      } catch {
        // Ignore malformed package.json
      }
    }

    const candidates = findCandidateJsBundles(unpacked.appDir);
    const mergedEndpoints = new Map<string, ExtractedEndpoint>();
    const mergedWs = new Map<string, WsCommandConstant>();
    let mergedDomains: Record<string, string> = {};
    const scannedFiles: string[] = [];
    let primaryRegistryLoaded = false;
    let primaryBundleSource: string | undefined;
    const sharedModuleCache = new Map<string, ConstValue | null>();

    for (const filePath of candidates) {
      const relFile = relative(unpacked.appDir, filePath);
      // Worker bundles often inline a verbatim copy of compact-app-pc's registry; skip redundant >10MB worker clones.
      if (
        primaryRegistryLoaded &&
        (relFile.includes("search-worker.") ||
          relFile.includes("sync-v2-sub-worker.") ||
          relFile.includes("default-login-main-startup-shared-worker-znotification."))
      ) {
        continue;
      }
      const source = readFileSync(filePath, "utf8");
      if (
        !source.includes("/api/") &&
        !source.includes("commandId:") &&
        !source.includes("PUSH_MSG_1_1")
      ) {
        continue;
      }
      scannedFiles.push(relFile);

      const partial = extractFromBundleSource(source, {
        rustRegistry,
        includeResponseHints: options.includeResponseHints,
        bundleLabel: relFile,
        externalModuleSource: primaryBundleSource,
        externalModuleCache: sharedModuleCache,
      });

      if (
        partial.endpoints.some(
          (e) => e.source === "registry-object" || e.source === "registry-helper",
        )
      ) {
        primaryRegistryLoaded = true;
        primaryBundleSource ??= source;
      }

      if (Object.keys(partial.domains).length > Object.keys(mergedDomains).length) {
        mergedDomains = partial.domains;
      }
      for (const ws of partial.wsCommands) {
        mergedWs.set(`${ws.group}:${ws.name}:${ws.code}`, ws);
      }
      for (const ep of partial.endpoints) {
        const key =
          ep.cmdId !== null
            ? ep.source === "registry-enum"
              ? `enum:${ep.cmdId}:${normalizeApiPath(ep.path)}`
              : `id:${ep.cmdId}`
            : `path:${ep.path}`;
        const existing = mergedEndpoints.get(key);
        if (!existing) {
          mergedEndpoints.set(key, ep);
        } else if (existing.source === "call-site" && ep.source !== "call-site") {
          const prevPath = normalizeApiPath(existing.path);
          const nextPath = normalizeApiPath(ep.path);
          if (prevPath !== nextPath) {
            ep.collisionPaths = [...new Set([...(ep.collisionPaths ?? []), prevPath])].toSorted();
          }
          mergeMethods(ep.methods, existing.methods);
          mergedEndpoints.set(key, ep);
        } else {
          const existingPath = normalizeApiPath(existing.path);
          const incomingPath = normalizeApiPath(ep.path);
          if (incomingPath !== existingPath) {
            existing.collisionPaths = [
              ...new Set([...(existing.collisionPaths ?? []), incomingPath]),
            ].toSorted();
          }
          mergeMethods(existing.methods, ep.methods);
        }
      }
    }

    const allEndpoints = [...mergedEndpoints.values()].toSorted((a, b) => {
      const idA = a.cmdId ?? Number.MAX_SAFE_INTEGER;
      const idB = b.cmdId ?? Number.MAX_SAFE_INTEGER;
      return idA - idB || a.path.localeCompare(b.path);
    });
    const registryDiff = computeRegistryDiff(allEndpoints, rustRegistry);

    const filterNeedle = options.filter ? options.filter.toLowerCase() : "";
    const filteredEndpoints = allEndpoints.filter((ep) => {
      const fakeCmd = ep.rustRegistered
        ? { id: ep.cmdId ?? 0, domain: ep.rustDomain ?? ep.domain, path: ep.path }
        : ep.domain !== "Unknown"
          ? { id: ep.cmdId ?? 0, domain: ep.domain, path: ep.path }
          : undefined;

      const domainMatch =
        options.domain.trim().toLowerCase() === "unregistered"
          ? !ep.rustRegistered
          : matchesDomainSelection(options.domain, fakeCmd, ep.path);
      if (!domainMatch) return false;
      if (!filterNeedle) return true;
      const hay = `${ep.cmdId ?? ""} ${ep.domain} ${ep.path} ${ep.methods.map((m) => m.name).join(" ")}`;
      return hay.toLowerCase().includes(filterNeedle);
    });

    const wsCommands = [...mergedWs.values()].toSorted(
      (a, b) => a.code - b.code || a.name.localeCompare(b.name),
    );
    const wasmModules = scanWasmModules(unpacked.appDir);
    const wasmExportsCount = wasmModules.reduce((acc, mod) => acc + mod.exportCount, 0);
    const protoFiles = scanProtoFiles(unpacked.appDir);
    const protoMessagesCount = protoFiles.reduce((acc, pf) => acc + pf.messageCount, 0);
    const ipcGlobals = scanIpcGlobals(unpacked.appDir);

    return {
      generatedAt: new Date().toISOString(),
      inputPath: resolve(options.inputPath),
      sourceKind: unpacked.sourceKind,
      appDir: unpacked.appDir,
      scannedFiles,
      appVersion,
      domains: mergedDomains,
      stats: {
        httpEndpoints: filteredEndpoints.length,
        withCmdId: filteredEndpoints.filter((e) => e.cmdId !== null).length,
        withMethods: filteredEndpoints.filter((e) => e.methods.length > 0).length,
        withParams: filteredEndpoints.filter((e) =>
          e.methods.some((m) => m.paramKeys.length > 0 || m.queryKeys.length > 0),
        ).length,
        withResponseHints: filteredEndpoints.filter((e) =>
          e.methods.some((m) => m.responseHints.length > 0),
        ).length,
        wsCommands: wsCommands.length,
        wasmModules: wasmModules.length,
        wasmExports: wasmExportsCount,
        protoFiles: protoFiles.length,
        protoMessages: protoMessagesCount,
        ipcGlobals: ipcGlobals.length,
      },
      registryDiff,
      httpEndpoints: filteredEndpoints,
      wsCommands,
      wasmModules,
      protoFiles,
      ipcGlobals,
    };
  } finally {
    if (!options.keepUnpacked && unpacked.createdWorkDir) {
      cleanupWorkDir(unpacked.createdWorkDir);
    }
  }
}

export function renderMarkdownReport(report: ExtractReport): string {
  const lines: string[] = [
    "# Static Protocol Extraction Report",
    "",
    `- Input: \`${report.inputPath}\` (${report.sourceKind})`,
    `- App version: \`${report.appVersion ?? "unknown"}\``,
    `- Scanned bundles: ${report.scannedFiles.length}`,
    `- HTTP endpoints: ${report.stats.httpEndpoints} (${report.stats.withMethods} with methods, ${report.stats.withParams} with params, ${report.stats.withResponseHints} with response hints)`,
    `- Registry diff vs \`http_table.rs\`: ${report.registryDiff.matchedCount}/${report.registryDiff.rustTotal} matched, ${report.registryDiff.missingFromRust.length} missing in Rust, ${report.registryDiff.onlyInRust.length} only in Rust, ${report.registryDiff.pathMismatches.length} path mismatches`,
    `- WebSocket constants: ${report.stats.wsCommands}`,
    `- WebAssembly modules: ${report.stats.wasmModules} (${report.stats.wasmExports} exports)`,
    `- Protobuf schemas: ${report.stats.protoFiles} (${report.stats.protoMessages} messages)`,
    `- Preload IPC globals: ${report.stats.ipcGlobals}`,
    "",
    "## HTTP Endpoints",
    "",
    "| CmdId | Domain | Path | Method(s) | Encryption | Param Keys | Response Hints | Rust |",
    "| ---: | :--- | :--- | :--- | :--- | :--- | :--- | :--- |",
  ];

  for (const ep of report.httpEndpoints) {
    const methodNames = ep.methods.map((m) => `${m.httpMethod} \`${m.name}\``).join(", ") || "-";
    const enc = [...new Set(ep.methods.map((m) => m.encryption))].join(", ") || "-";
    const params = [...new Set(ep.methods.flatMap((m) => m.paramKeys))].join(", ") || "-";
    const hints =
      [...new Set(ep.methods.flatMap((m) => m.responseHints))].slice(0, 8).join(", ") || "-";
    lines.push(
      `| ${ep.cmdId ?? "-"} | ${ep.domain} | \`${ep.path}\` | ${methodNames} | ${enc} | ${params} | ${hints} | ${ep.rustRegistered ? "yes" : "no"} |`,
    );
  }

  if (report.wsCommands.length > 0) {
    lines.push(
      "",
      "## WebSocket Commands",
      "",
      "| Code | Group | Name |",
      "| ---: | :--- | :--- |",
    );
    for (const ws of report.wsCommands) {
      lines.push(`| ${ws.code} | ${ws.group} | \`${ws.name}\` |`);
    }
  }

  if (report.wasmModules.length > 0) {
    lines.push("", "## WebAssembly Exports", "");
    for (const mod of report.wasmModules) {
      lines.push(
        `### \`${mod.file}\` (${mod.sizeBytes} B, \`${mod.sha256.slice(0, 12)}\`, ${mod.exportCount} exports)`,
        "",
        "| Kind | Index | Name |",
        "| :--- | ---: | :--- |",
      );
      for (const exp of mod.exports) {
        lines.push(`| ${exp.kind} | ${exp.index} | \`${exp.name}\` |`);
      }
      lines.push("");
    }
  }

  if (report.ipcGlobals.length > 0) {
    lines.push(
      "",
      "## Preload IPC Globals",
      "",
      report.ipcGlobals.map((g) => `\`${g}\``).join(", "),
    );
  }

  return `${lines.join("\n")}\n`;
}

function printUsage(): void {
  console.log(
    [
      "Usage: bun scripts/protocol-harness/extract-bundle.ts [options]",
      "",
      "Options:",
      "  -i, --input <path>      Binary installer, .asar file, or unpacked app directory (required)",
      "  -o, --out <path>        Write JSON or Markdown report to file (default: stdout)",
      "  --work-dir <path>       Working directory for archive/ASAR unpacking",
      "  --format <json|markdown> Output format (default: json)",
      "  --domain <name>         Filter by preset, ApiDomain name, or 'unregistered' (default: all)",
      "  --filter <text>         Case-insensitive substring on cmdId, domain, path, or method name",
      "  --keep-unpacked         Keep extracted archive/ASAR directory after finishing",
      "  --no-response-hints     Skip caller-side response property scanning",
      "  --summary               Print concise extraction stats to stderr",
      "  --list-domains          List available domain presets",
      "  -h, --help              Show this help",
    ].join("\n"),
  );
}

export function parseExtractCli(argv: readonly string[]) {
  const opts = {
    input: "",
    out: "",
    workDir: "",
    format: "json" as "json" | "markdown",
    domain: "all",
    filter: "",
    keepUnpacked: false,
    includeResponseHints: true,
    summary: false,
    listDomains: false,
    help: false,
  };

  for (let i = 0; i < argv.length; i += 1) {
    const a = argv[i];
    if ((a === "--input" || a === "-i") && argv[i + 1]) opts.input = argv[++i] ?? "";
    else if ((a === "--out" || a === "-o") && argv[i + 1]) opts.out = argv[++i] ?? "";
    else if (a === "--work-dir" && argv[i + 1]) opts.workDir = argv[++i] ?? "";
    else if (a === "--format" && argv[i + 1]) {
      const f = (argv[++i] ?? "").toLowerCase();
      opts.format = f === "markdown" || f === "md" ? "markdown" : "json";
    } else if (a === "--domain" && argv[i + 1]) opts.domain = argv[++i] ?? "all";
    else if (a === "--filter" && argv[i + 1]) opts.filter = argv[++i] ?? "";
    else if (a === "--keep-unpacked") opts.keepUnpacked = true;
    else if (a === "--no-response-hints") opts.includeResponseHints = false;
    else if (a === "--summary") opts.summary = true;
    else if (a === "--list-domains") opts.listDomains = true;
    else if (a === "--help" || a === "-h") opts.help = true;
  }
  return opts;
}

if (import.meta.main) {
  const opts = parseExtractCli(process.argv.slice(2));
  if (opts.help) {
    printUsage();
    process.exit(0);
  }
  if (opts.listDomains) {
    for (const [name, domains] of Object.entries(DOMAIN_PRESETS)) {
      console.log(`  ${name.padEnd(12)} ${domains.length === 0 ? "(all)" : domains.join(", ")}`);
    }
    console.log("  unregistered (endpoints missing from http_table.rs)");
    process.exit(0);
  }
  if (!opts.input) {
    console.error("Error: --input <path> is required. Use --help for usage.");
    process.exit(1);
  }

  const report = runExtract({
    inputPath: opts.input,
    workDir: opts.workDir || undefined,
    domain: opts.domain,
    filter: opts.filter || undefined,
    keepUnpacked: opts.keepUnpacked,
    includeResponseHints: opts.includeResponseHints,
  });

  if (opts.summary) {
    console.error(
      [
        `Extracted ${report.stats.httpEndpoints} HTTP endpoints (${report.stats.withMethods} with methods, ${report.stats.withParams} with params, ${report.stats.withResponseHints} with response hints)`,
        `Registry diff: ${report.registryDiff.matchedCount}/${report.registryDiff.rustTotal} matched, ${report.registryDiff.missingFromRust.length} missing in Rust, ${report.registryDiff.onlyInRust.length} only in Rust, ${report.registryDiff.pathMismatches.length} path mismatches`,
        `WebSocket commands: ${report.stats.wsCommands} | WASM: ${report.stats.wasmModules} modules (${report.stats.wasmExports} exports) | Scanned JS files: ${report.scannedFiles.length}`,
      ].join("\n"),
    );
  }

  const rendered =
    opts.format === "markdown"
      ? renderMarkdownReport(report)
      : `${JSON.stringify(report, null, 2)}\n`;

  if (opts.out) {
    mkdirSync(dirname(resolve(opts.out)), { recursive: true });
    writeFileSync(resolve(opts.out), rendered, "utf8");
  } else {
    process.stdout.write(rendered);
  }
}
