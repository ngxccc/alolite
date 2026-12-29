#!/usr/bin/env bun
/**
 * Full-app protocol capture decoder, redactor, and schema extractor for AloLite.
 *
 * Supports:
 *   - Browser DevTools HAR exports (HTTP + _webSocketMessages)
 *   - JSONL captures produced by scripts/protocol-harness/mitm_capture.py
 *   - Direct single-string decoding (--raw "<base64>")
 *
 * Decrypts AES-128/256-CBC (zero IV, PKCS#7) using `zpw_enk`, annotates HTTP
 * paths against `crates/alolite-protocol/src/registry/http_table.rs`, redacts
 * credentials and PII before output, and optionally extracts clean JSON
 * schemas for clean-room protocol fixtures.
 */
import { createCipheriv, createDecipheriv } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import {
  DOMAIN_PRESETS,
  loadHttpRegistry,
  lookupCommand,
  matchesDomainSelection,
  type RegistryIndex,
} from "./registry.ts";

const ZERO_IV = Buffer.alloc(16, 0);

const SENSITIVE_KEY_RE =
  /(?:cookie|zpw_sek|zpw_enk|secret|token|password|passwd|auth|imei|phone|mobile|email|srtpkey|srtpsalt|zrtp|session_?id|access_?key|private_?key|credential|ice_?pwd|ufrag)/i;

const ANONYMIZE_ID_KEY_RE =
  /^(?:uid|user_?id|from_?uid|to_?uid|group_?id|peer_?id|caller_?id|callee_?id|member_?id|admin_?id|creator_?id|global_?id|owner_?id)$/i;

const ANONYMIZE_NAME_KEY_RE = /^(?:display_?name|zalo_?name|dname|avatar|bgavatar|username)$/i;

export interface CaptureEntry {
  ts?: string;
  kind: "http" | "ws";
  method?: string;
  url: string;
  path: string;
  cmdId?: number;
  domain?: string;
  registered?: boolean;
  status?: number;
  direction?: "send" | "receive";
  requestParams?: unknown;
  responseEnvelope?: {
    error_code?: unknown;
    error_message?: unknown;
    data?: unknown;
  };
  wsFrame?: {
    cmd?: number;
    subCmd?: number;
    payload?: unknown;
  };
}

export interface DecodeOptions {
  key: Buffer | null;
  domain?: string;
  filter?: string | null;
  filterRe?: RegExp | null;
  registry?: RegistryIndex;
  anonymizeIds?: boolean;
}

export interface EndpointSchemaSummary {
  key: string;
  kind: "http" | "ws";
  method?: string;
  path?: string;
  cmdId?: number;
  domain?: string;
  registered?: boolean;
  wsCmd?: number;
  wsSubCmd?: number;
  count: number;
  requestSchema?: unknown;
  responseSchema?: unknown;
  wsPayloadSchema?: unknown;
}

export function parseSecretKey(zpwEnk: string): Buffer {
  const trimmed = zpwEnk.trim();
  if (trimmed.length === 16 || trimmed.length === 32) {
    return Buffer.from(trimmed, "utf8");
  }
  const b64 = Buffer.from(trimmed, "base64");
  if (b64.length === 16 || b64.length === 32) {
    return b64;
  }
  throw new Error(
    `Invalid zpw_enk key length (raw=${trimmed.length}, base64=${b64.length}); expected 16 or 32 bytes`,
  );
}

export function encodeAes(key: Buffer, plaintext: string): string {
  const algo = key.length === 16 ? "aes-128-cbc" : key.length === 32 ? "aes-256-cbc" : null;
  if (!algo) {
    throw new Error(`Unsupported AES key length: ${key.length}`);
  }
  const cipher = createCipheriv(algo, key, ZERO_IV);
  const encrypted = Buffer.concat([cipher.update(plaintext, "utf8"), cipher.final()]);
  return encrypted.toString("base64");
}

export function decodeAes(key: Buffer, b64: string): string {
  const algo = key.length === 16 ? "aes-128-cbc" : key.length === 32 ? "aes-256-cbc" : null;
  if (!algo) {
    throw new Error(`Unsupported AES key length: ${key.length}`);
  }
  const raw = Buffer.from(b64.trim(), "base64");
  const decipher = createDecipheriv(algo, key, ZERO_IV);
  const decrypted = Buffer.concat([decipher.update(raw), decipher.final()]);
  return decrypted.toString("utf8");
}

function tryJsonParse(text: string): unknown {
  try {
    return JSON.parse(text);
  } catch {
    return text;
  }
}

export function tryDecodeAesJson(key: Buffer | null, b64: string): unknown {
  if (!key || !b64.trim()) {
    return b64;
  }
  try {
    const plain = decodeAes(key, b64);
    return tryJsonParse(plain);
  } catch {
    return b64;
  }
}

export function redactValue(value: unknown, parentKey = ""): unknown {
  if (parentKey && SENSITIVE_KEY_RE.test(parentKey)) {
    return "<REDACTED>";
  }
  if (Array.isArray(value)) {
    return value.map((item) => redactValue(item));
  }
  if (value && typeof value === "object") {
    const out: Record<string, unknown> = {};
    for (const [k, v] of Object.entries(value as Record<string, unknown>)) {
      out[k] = SENSITIVE_KEY_RE.test(k) ? "<REDACTED>" : redactValue(v, k);
    }
    return out;
  }
  return value;
}

class IdAnonymizer {
  private idMap = new Map<string, string>();
  private nameMap = new Map<string, string>();
  private nextId = 1;
  private nextName = 1;

  private mapId(raw: string): string {
    const existing = this.idMap.get(raw);
    if (existing) return existing;
    const alias = `id_${this.nextId++}`;
    this.idMap.set(raw, alias);
    return alias;
  }

  private mapName(raw: string): string {
    const existing = this.nameMap.get(raw);
    if (existing) return existing;
    const alias = `user_${this.nextName++}`;
    this.nameMap.set(raw, alias);
    return alias;
  }

  apply(value: unknown, parentKey = ""): unknown {
    if (
      parentKey &&
      (typeof value === "string" || typeof value === "number") &&
      value !== "" &&
      value !== "<REDACTED>"
    ) {
      const normalizedKey = parentKey.replace(/[^a-zA-Z0-9_]/g, "");
      if (ANONYMIZE_ID_KEY_RE.test(normalizedKey)) {
        return this.mapId(String(value));
      }
      if (ANONYMIZE_NAME_KEY_RE.test(normalizedKey)) {
        return this.mapName(String(value));
      }
    }
    if (Array.isArray(value)) {
      return value.map((item) => this.apply(item));
    }
    if (value && typeof value === "object") {
      const out: Record<string, unknown> = {};
      for (const [k, v] of Object.entries(value as Record<string, unknown>)) {
        out[k] = this.apply(v, k);
      }
      return out;
    }
    return value;
  }
}

export function anonymizeEntries(entries: CaptureEntry[]): CaptureEntry[] {
  const anon = new IdAnonymizer();
  return entries.map((entry) => ({
    ...entry,
    requestParams: entry.requestParams !== undefined ? anon.apply(entry.requestParams) : undefined,
    responseEnvelope: entry.responseEnvelope
      ? {
          ...entry.responseEnvelope,
          data:
            entry.responseEnvelope.data !== undefined
              ? anon.apply(entry.responseEnvelope.data)
              : undefined,
        }
      : undefined,
    wsFrame: entry.wsFrame
      ? {
          ...entry.wsFrame,
          payload:
            entry.wsFrame.payload !== undefined ? anon.apply(entry.wsFrame.payload) : undefined,
        }
      : undefined,
  }));
}

function extractParamsField(rawQueryOrForm: string): string | null {
  if (!rawQueryOrForm) return null;
  const trimmed = rawQueryOrForm.trim();
  if (trimmed.startsWith("{")) {
    const parsed = tryJsonParse(trimmed);
    if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
      const params = (parsed as Record<string, unknown>).params;
      if (typeof params === "string" && params.trim().length > 0) {
        return params;
      }
    }
  }
  try {
    const sp = new URLSearchParams(trimmed);
    return sp.get("params");
  } catch {
    return null;
  }
}

function decodeEnvelope(
  key: Buffer | null,
  responseText: string,
): CaptureEntry["responseEnvelope"] {
  if (!responseText.trim()) return undefined;
  const parsed = tryJsonParse(responseText);
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
    return { data: redactValue(parsed) };
  }
  const obj = parsed as Record<string, unknown>;
  let decodedData: unknown = obj.data;
  if (typeof obj.data === "string" && obj.data.trim().length > 0) {
    decodedData = tryDecodeAesJson(key, obj.data);
  }
  return {
    error_code: obj.error_code,
    error_message: obj.error_message,
    data: redactValue(decodedData),
  };
}

function decodeWsPayload(
  key: Buffer | null,
  rawData: string,
  isBase64: boolean,
): CaptureEntry["wsFrame"] {
  if (!rawData) return undefined;

  if (!isBase64) {
    const parsed = tryJsonParse(rawData);
    if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
      const obj = parsed as Record<string, unknown>;
      if (typeof obj.data === "string") {
        obj.data = tryDecodeAesJson(key, obj.data);
      }
    }
    return { payload: redactValue(parsed) };
  }

  const buf = Buffer.from(rawData, "base64");
  if (buf.length < 4) {
    return { payload: `<binary ${buf.length}B>` };
  }

  // Standard WS binary frame header: [version(1), cmd(u16le), subCmd(1), body...]
  const cmd = buf.readUInt16LE(1);
  const subCmd = buf[3];
  let bodyBuf: Buffer = buf.subarray(4);

  if (bodyBuf.length >= 2 && bodyBuf[0] === 0x1f && bodyBuf[1] === 0x8b) {
    try {
      bodyBuf = gunzipSync(bodyBuf);
    } catch {
      // Keep raw bytes if decompression fails.
    }
  }

  const text = bodyBuf.toString("utf8");
  const parsed = tryJsonParse(text);
  if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
    const obj = parsed as Record<string, unknown>;
    if (typeof obj.data === "string") {
      obj.data = tryDecodeAesJson(key, obj.data);
    }
    return { cmd, subCmd, payload: redactValue(obj) };
  }
  return { cmd, subCmd, payload: redactValue(tryDecodeAesJson(key, text)) };
}

function safeOriginPath(rawUrl: string): { originUrl: string; path: string; queryStr: string } {
  try {
    const parsed = new URL(rawUrl);
    return {
      originUrl: `${parsed.origin}${parsed.pathname}`,
      path: parsed.pathname,
      queryStr: parsed.search.replace(/^\?/, ""),
    };
  } catch {
    const [base = rawUrl, queryStr = ""] = rawUrl.split("?");
    return { originUrl: base, path: base, queryStr };
  }
}

function matchesTextFilter(
  filterText: string | null,
  filterRe: RegExp | null,
  ...haystacks: string[]
): boolean {
  if (filterText) {
    const needle = filterText.toLowerCase();
    if (!haystacks.some((h) => h.toLowerCase().includes(needle))) {
      return false;
    }
  }
  if (filterRe && !haystacks.some((h) => filterRe.test(h))) {
    return false;
  }
  return true;
}

function shouldKeepHttp(
  url: string,
  path: string,
  domainSelection: string,
  filterText: string | null,
  filterRe: RegExp | null,
  registry: RegistryIndex,
): { keep: boolean; cmdId?: number; domain?: string; registered: boolean } {
  const spec = lookupCommand(registry, path);
  const registered = Boolean(spec);
  if (!matchesDomainSelection(domainSelection, spec, path)) {
    return { keep: false, cmdId: spec?.id, domain: spec?.domain, registered };
  }
  if (!matchesTextFilter(filterText, filterRe, url, path)) {
    return { keep: false, cmdId: spec?.id, domain: spec?.domain, registered };
  }
  return { keep: true, cmdId: spec?.id, domain: spec?.domain, registered };
}

function shouldKeepWs(
  path: string,
  wsFrame: CaptureEntry["wsFrame"],
  domainSelection: string,
  filterText: string | null,
  filterRe: RegExp | null,
): boolean {
  const serialized = JSON.stringify(wsFrame ?? {});
  const normDomain = domainSelection.trim().toLowerCase();
  if (normDomain && normDomain !== "all" && normDomain !== "unregistered") {
    if (!matchesDomainSelection(normDomain, undefined, path, serialized)) {
      return false;
    }
  }
  return matchesTextFilter(filterText, filterRe, path, serialized);
}

export function decodeHar(harJson: unknown, options: DecodeOptions): CaptureEntry[] {
  const registry = options.registry ?? { byPath: new Map(), byId: new Map(), all: [] };
  const domainSelection = options.domain ?? "all";
  const filterText = options.filter ?? null;
  const filterRe = options.filterRe ?? null;
  const log = (harJson as { log?: { entries?: unknown[] } })?.log;
  const entries = Array.isArray(log?.entries) ? log.entries : [];
  const results: CaptureEntry[] = [];

  for (const raw of entries) {
    const entry = raw as {
      startedDateTime?: string;
      request?: {
        method?: string;
        url?: string;
        postData?: { text?: string };
      };
      response?: {
        status?: number;
        content?: { text?: string; encoding?: string };
      };
    };

    const url = entry.request?.url ?? "";
    const { originUrl, path, queryStr } = safeOriginPath(url);

    // HAR 1.2 WebSocket extension field emitted by Chromium DevTools.
    const rawEntry = entry as Record<string, unknown>;
    const wsMessages = rawEntry["_webSocketMessages"] as
      | Array<{ type?: "send" | "receive"; time?: number; opcode?: number; data?: string }>
      | undefined;
    if (Array.isArray(wsMessages) && wsMessages.length > 0) {
      for (const msg of wsMessages) {
        const isBinary = msg.opcode === 2;
        const wsFrame = decodeWsPayload(options.key, msg.data ?? "", isBinary);
        if (shouldKeepWs(path, wsFrame, domainSelection, filterText, filterRe)) {
          results.push({
            ts: entry.startedDateTime,
            kind: "ws",
            url: originUrl,
            path,
            direction: msg.type,
            wsFrame,
          });
        }
      }
      continue;
    }

    const match = shouldKeepHttp(url, path, domainSelection, filterText, filterRe, registry);
    if (!match.keep) {
      continue;
    }

    const postText = entry.request?.postData?.text ?? "";
    const encParams = extractParamsField(postText) ?? extractParamsField(queryStr);
    const decodedParams = encParams
      ? redactValue(tryDecodeAesJson(options.key, encParams))
      : undefined;

    let respText = entry.response?.content?.text ?? "";
    if (entry.response?.content?.encoding === "base64" && respText) {
      respText = Buffer.from(respText, "base64").toString("utf8");
    }
    const responseEnvelope = decodeEnvelope(options.key, respText);

    results.push({
      ts: entry.startedDateTime,
      kind: "http",
      method: entry.request?.method,
      url: originUrl,
      path,
      cmdId: match.cmdId,
      domain: match.domain,
      registered: match.registered,
      status: entry.response?.status,
      requestParams: decodedParams,
      responseEnvelope,
    });
  }

  return options.anonymizeIds ? anonymizeEntries(results) : results;
}

export function decodeJsonl(jsonlText: string, options: DecodeOptions): CaptureEntry[] {
  const registry = options.registry ?? { byPath: new Map(), byId: new Map(), all: [] };
  const domainSelection = options.domain ?? "all";
  const filterText = options.filter ?? null;
  const filterRe = options.filterRe ?? null;
  const results: CaptureEntry[] = [];

  for (const line of jsonlText.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    const rec = JSON.parse(trimmed) as {
      ts?: string;
      kind?: "http" | "ws";
      method?: string;
      url?: string;
      query?: string;
      body?: string;
      status?: number;
      response_body?: string;
      direction?: "send" | "receive";
      is_binary?: boolean;
      data?: string;
    };
    const url = rec.url ?? "";
    const { originUrl, path } = safeOriginPath(url);

    if (rec.kind === "ws") {
      const wsFrame = decodeWsPayload(options.key, rec.data ?? "", Boolean(rec.is_binary));
      if (shouldKeepWs(path, wsFrame, domainSelection, filterText, filterRe)) {
        results.push({
          ts: rec.ts,
          kind: "ws",
          url: originUrl,
          path,
          direction: rec.direction,
          wsFrame,
        });
      }
      continue;
    }

    const match = shouldKeepHttp(url, path, domainSelection, filterText, filterRe, registry);
    if (!match.keep) {
      continue;
    }

    const encParams = extractParamsField(rec.body ?? "") ?? extractParamsField(rec.query ?? "");
    const decodedParams = encParams
      ? redactValue(tryDecodeAesJson(options.key, encParams))
      : undefined;
    const responseEnvelope = decodeEnvelope(options.key, rec.response_body ?? "");

    results.push({
      ts: rec.ts,
      kind: "http",
      method: rec.method,
      url: originUrl,
      path,
      cmdId: match.cmdId,
      domain: match.domain,
      registered: match.registered,
      status: rec.status,
      requestParams: decodedParams,
      responseEnvelope,
    });
  }

  return options.anonymizeIds ? anonymizeEntries(results) : results;
}

function inferSchema(value: unknown, depth = 0): unknown {
  if (depth > 8) return "any";
  if (value === null) return "null";
  if (Array.isArray(value)) {
    if (value.length === 0) return [];
    let merged: unknown = inferSchema(value[0], depth + 1);
    for (let i = 1; i < value.length; i += 1) {
      merged = mergeSchemas(merged, inferSchema(value[i], depth + 1));
    }
    return [merged];
  }
  if (typeof value === "object") {
    const out: Record<string, unknown> = {};
    for (const [k, v] of Object.entries(value as Record<string, unknown>)) {
      out[k] = inferSchema(v, depth + 1);
    }
    return out;
  }
  return typeof value;
}

function mergeSchemas(a: unknown, b: unknown): unknown {
  if (a === undefined) return b;
  if (b === undefined) return a;
  if (a === b) return a;

  if (Array.isArray(a) && Array.isArray(b)) {
    if (a.length === 0) return b;
    if (b.length === 0) return a;
    return [mergeSchemas(a[0], b[0])];
  }

  if (
    a &&
    b &&
    typeof a === "object" &&
    typeof b === "object" &&
    !Array.isArray(a) &&
    !Array.isArray(b)
  ) {
    const out: Record<string, unknown> = { ...(a as Record<string, unknown>) };
    for (const [k, v] of Object.entries(b as Record<string, unknown>)) {
      out[k] = k in out ? mergeSchemas(out[k], v) : v;
    }
    return out;
  }

  const parts = new Set([String(a), String(b)].flatMap((item) => item.split(" | ")));
  return [...parts].toSorted().join(" | ");
}

export function summarizeSchemas(entries: CaptureEntry[]): EndpointSchemaSummary[] {
  const byKey = new Map<string, EndpointSchemaSummary>();

  for (const entry of entries) {
    if (entry.kind === "ws") {
      const cmd = entry.wsFrame?.cmd;
      const subCmd = entry.wsFrame?.subCmd;
      const key = `WS ${cmd ?? "?"}:${subCmd ?? "?"}`;
      const existing = byKey.get(key) ?? {
        key,
        kind: "ws" as const,
        wsCmd: cmd,
        wsSubCmd: subCmd,
        count: 0,
      };
      existing.count += 1;
      if (entry.wsFrame?.payload !== undefined) {
        existing.wsPayloadSchema = mergeSchemas(
          existing.wsPayloadSchema,
          inferSchema(entry.wsFrame.payload),
        );
      }
      byKey.set(key, existing);
      continue;
    }

    const method = (entry.method ?? "GET").toUpperCase();
    const key = `${method} ${entry.path}`;
    const existing = byKey.get(key) ?? {
      key,
      kind: "http" as const,
      method,
      path: entry.path,
      cmdId: entry.cmdId,
      domain: entry.domain,
      registered: entry.registered,
      count: 0,
    };
    existing.count += 1;
    if (entry.requestParams !== undefined) {
      existing.requestSchema = mergeSchemas(
        existing.requestSchema,
        inferSchema(entry.requestParams),
      );
    }
    if (entry.responseEnvelope?.data !== undefined) {
      existing.responseSchema = mergeSchemas(
        existing.responseSchema,
        inferSchema(entry.responseEnvelope.data),
      );
    }
    byKey.set(key, existing);
  }

  return [...byKey.values()].toSorted((a, b) => a.key.localeCompare(b.key));
}

function loadKeyFromSessionFile(sessionPath: string): string {
  const parsed = JSON.parse(readFileSync(sessionPath, "utf8")) as {
    zpw_enk?: string;
    secret_key?: string;
  };
  const key = parsed.zpw_enk ?? parsed.secret_key ?? "";
  if (!key) {
    throw new Error(`No zpw_enk or secret_key field found in ${sessionPath}`);
  }
  return key;
}

function printUsage(): void {
  console.log(
    [
      "AloLite Protocol Capture Decoder",
      "",
      "Usage:",
      "  bun run harness:decode -- --input <capture.har|capture.jsonl> [options]",
      "  bun run harness:decode -- --raw <base64> [--session session.json | --zpw-enk <key>]",
      "",
      "Options:",
      "  -i, --input <file>      Input .har or .jsonl capture file",
      "  -o, --out <file>        Write JSON output to file instead of stdout",
      "  --session <file>        Read zpw_enk from a local session.json",
      "  --zpw-enk <key>         AES key (16/32 bytes raw or base64); or set ZPW_ENK env",
      "  --domain <name>         Filter by preset, ApiDomain name, or 'unregistered' (default: all)",
      "  --filter <text>         Case-insensitive substring filter on URL/path/WS payload",
      "  --anonymize-ids         Replace user/group/peer IDs and names with deterministic aliases",
      "  --schema                Output clean merged JSON key/type schemas per endpoint",
      "  --raw <base64>          Decrypt and redact a single Base64 AES payload",
      "  --list-domains          List available domain presets and registry command count",
      "  -h, --help              Show this help",
    ].join("\n"),
  );
}

export function parseCli(argv: readonly string[]) {
  const opts: {
    input?: string;
    out?: string;
    zpwEnk?: string;
    session?: string;
    domain: string;
    filter?: string;
    raw?: string;
    anonymizeIds: boolean;
    schema: boolean;
    listDomains: boolean;
    help: boolean;
  } = {
    domain: "all",
    anonymizeIds: false,
    schema: false,
    listDomains: false,
    help: false,
  };

  for (let i = 0; i < argv.length; i += 1) {
    const a = argv[i];
    if ((a === "--input" || a === "-i") && argv[i + 1]) {
      opts.input = argv[++i];
    } else if ((a === "--out" || a === "-o") && argv[i + 1]) {
      opts.out = argv[++i];
    } else if (a === "--zpw-enk" && argv[i + 1]) {
      opts.zpwEnk = argv[++i];
    } else if (a === "--session" && argv[i + 1]) {
      opts.session = argv[++i];
    } else if (a === "--domain" && argv[i + 1]) {
      opts.domain = argv[++i] ?? opts.domain;
    } else if (a === "--filter" && argv[i + 1]) {
      opts.filter = argv[++i];
    } else if (a === "--raw" && argv[i + 1]) {
      opts.raw = argv[++i];
    } else if (a === "--anonymize-ids") {
      opts.anonymizeIds = true;
    } else if (a === "--schema") {
      opts.schema = true;
    } else if (a === "--list-domains") {
      opts.listDomains = true;
    } else if (a === "--help" || a === "-h") {
      opts.help = true;
    }
  }
  return opts;
}

if (import.meta.main) {
  const opts = parseCli(process.argv.slice(2));
  if (opts.help) {
    printUsage();
    process.exit(0);
  }

  const registry = loadHttpRegistry();

  if (opts.listDomains) {
    console.log(`Loaded ${registry.all.length} registered HTTP commands from http_table.rs`);
    console.log("\nPresets:");
    for (const [name, domains] of Object.entries(DOMAIN_PRESETS)) {
      const desc = domains.length === 0 ? "(all endpoints)" : domains.join(", ");
      console.log(`  ${name.padEnd(12)} ${desc}`);
    }
    console.log("  unregistered (endpoints not yet in http_table.rs)");
    process.exit(0);
  }

  const rawKey =
    opts.zpwEnk ??
    process.env.ZPW_ENK ??
    (opts.session ? loadKeyFromSessionFile(opts.session) : "");
  const key = rawKey ? parseSecretKey(rawKey) : null;

  if (opts.raw) {
    const decoded = redactValue(tryDecodeAesJson(key, opts.raw));
    console.log(JSON.stringify(decoded, null, 2));
    process.exit(0);
  }

  if (!opts.input) {
    printUsage();
    process.exit(2);
  }

  const text = readFileSync(opts.input, "utf8");
  const decodeOpts: DecodeOptions = {
    key,
    domain: opts.domain,
    filter: opts.filter ?? null,
    registry,
    anonymizeIds: opts.anonymizeIds,
  };

  const entries = opts.input.endsWith(".har")
    ? decodeHar(JSON.parse(text), decodeOpts)
    : decodeJsonl(text, decodeOpts);

  const payload = opts.schema ? summarizeSchemas(entries) : entries;
  const formatted = JSON.stringify(payload, null, 2);

  if (opts.out) {
    writeFileSync(opts.out, formatted + "\n", "utf8");
    console.log(
      `Decoded ${entries.length} entries (${opts.schema ? `${(payload as EndpointSchemaSummary[]).length} schemas` : "full"}) -> ${opts.out}`,
    );
  } else {
    console.log(formatted);
  }
}
