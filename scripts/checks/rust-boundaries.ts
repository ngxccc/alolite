import type { SgNode } from "@ast-grep/napi";
import { existsSync, readFileSync } from "node:fs";
import path from "node:path";
import {
  expandUseDeclarationPaths,
  extractStringLiteralValue,
  findProdNodes,
  getPrecedingAttributes,
  isInCfgTestRange,
  lineOf,
  parseRustFile,
  stripCfgTestItems,
} from "./rust-ast.ts";
import {
  type ArchitectureViolation,
  type RustLineRule,
  VN_DIACRITIC_RE,
  walkFiles,
} from "./shared.ts";

const STORE_HANDLE_BYPASS_SYMBOLS = new Set([
  "db_path_for_account",
  "load_threads_cache",
  "save_threads_cache",
  "load_history_into_threads",
  "persist_account_threads_with_poll_state",
  "persist_resolved_thread_names",
  "commit_mobile_backup_to_store",
  "commit_sync_v2_messages_to_store",
  "commit_phone_sync_to_store",
]);

const STORE_HANDLE_BYPASS_CALL_METHODS = new Set([
  "persist_thread_snapshot",
  "preload_account_history",
  "oldest_message_id",
]);

const TAURI_BLOCKING_CALL_NAMES = new Set([
  "load_autoreply_rules",
  "save_autoreply_rules",
  "load_or_init_device_identity",
  "load_from_file",
]);

const TAURI_BLOCKING_SCOPED_PATHS = new Set([
  "MessageStore::open",
  "AppSettings::load",
  "AppSettings::save",
]);

const EXACT_RELATIVE_STORAGE_LITERAL_RE =
  /^(?:session\.json|device\.json|threads_cache\.json|zalo_history\.db|app_settings\.json|autoreply_rules\.json|custom_stickers\.json|qr\.png|crash\.log|call-debug\.log|alolite\.log(?:\.1)?|sync_v2_message\.bin|sync_v2_session\.bin|sync_v2_keys\.json|(?:stickers_cache|accounts|dump)(?:\/.*)?)$/;

const STORE_HANDLE_PREFILTER_RE =
  /(?:MessageStore::open|db_path_for_account|load_threads_cache|save_threads_cache|load_history_into_threads|persist_thread_snapshot|persist_account_threads_with_poll_state|persist_resolved_thread_names|commit_mobile_backup_to_store|commit_sync_v2_messages_to_store|commit_phone_sync_to_store|preload_account_history|oldest_message_id|storage)/;

const TAURI_BLOCKING_PREFILTER_RE =
  /(?:std::fs|MessageStore::open|AppSettings::load|AppSettings::save|load_autoreply_rules|save_autoreply_rules|load_or_init_device_identity|load_from_file|export_custom_stickers_template)/;

const APP_PATHS_PREFILTER_RE =
  /(?:set_current_dir|session\.json|device\.json|threads_cache\.json|zalo_history\.db|app_settings\.json|autoreply_rules\.json|custom_stickers\.json|qr\.png|crash\.log|call-debug\.log|alolite\.log|sync_v2_message\.bin|sync_v2_session\.bin|sync_v2_keys\.json|stickers_cache|accounts|dump)/;

const HARDCODED_ZALO_URL_RE = /https?:\/\/[^"\s']*\b(?:zalo\.me|zaloapp\.com)\b/i;

const VN_CLASSIFY_KEYWORD_RE =
  /(?:lỗi|thất bại|chưa đăng nhập|không hợp lệ|không tìm thấy|quá nhiều|mạng|kết nối|tài khoản business|đang gửi yêu cầu|chờ xác nhận|từ chối|hết hạn|mật khẩu|thành công|giải mã|không thể)/i;

const ZERO_ARG_WINDOW_METHODS = new Set(["is_focused", "is_visible", "is_minimized"]);
const MENU_MUTATION_METHODS = new Set(["set_text", "set_checked"]);

const ERROR_MACRO_PATHS = new Set(["bail", "anyhow::bail", "anyhow", "anyhow::anyhow"]);
const ERR_MESSAGE_HELPER_METHODS = new Set([
  "into",
  "to_string",
  "to_owned",
  "unwrap_or",
  "unwrap_or_else",
  "map_err",
  "context",
  "with_context",
]);
const ERR_MESSAGE_MACROS = new Set(["format", "anyhow", "anyhow::anyhow"]);

function compactText(node: SgNode): string {
  return node.text().replaceAll(/\s+/g, "").replace(/^::/, "");
}

function unwrapCallee(fnNode: SgNode | null): SgNode | null {
  if (!fnNode) {
    return null;
  }
  return fnNode.kind() === "generic_function" ? (fnNode.field("function") ?? fnNode) : fnNode;
}

function lastSegment(compactPath: string): string {
  const idx = compactPath.lastIndexOf("::");
  return idx === -1 ? compactPath : compactPath.slice(idx + 2);
}

function isOutermostScopedPath(node: SgNode): boolean {
  const parentKind = node.parent()?.kind();
  return parentKind !== "scoped_identifier" && parentKind !== "scoped_type_identifier";
}

function maskRustComments(source: string): string {
  const { root } = parseRustFile(source);
  const comments = root.findAll({
    rule: { any: [{ kind: "line_comment" }, { kind: "block_comment" }] },
  });
  if (comments.length === 0) {
    return source;
  }
  const ranges = comments.map((c) => ({ start: c.range().start.index, end: c.range().end.index }));
  ranges.sort((a, b) => a.start - b.start);
  let out = "";
  let cursor = 0;
  for (const r of ranges) {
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

export function evaluateRustLineRules(
  rule: string,
  filePath: string,
  source: string,
  rules: readonly RustLineRule[],
): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  const prodWithoutComments = maskRustComments(stripCfgTestItems(source));
  const lines = prodWithoutComments.split("\n");
  for (let i = 0; i < lines.length; i += 1) {
    const trimmed = (lines[i] ?? "").trim();
    if (!trimmed) {
      continue;
    }
    for (const r of rules) {
      const matched = r.regex ? r.regex.test(trimmed) : trimmed.includes(r.pattern);
      if (matched) {
        violations.push({
          rule,
          location: `${filePath}:${i + 1}`,
          message: r.message,
        });
      }
    }
  }
  return violations;
}

function evaluateStoreHandleBoundaryFile(
  filePath: string,
  source: string,
  includeDesktopStorageImports: boolean,
): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  const seen = new Set<string>();
  const bypassLines = new Set<number>();

  const pushHit = (line: number, key: string, message: string, isBypass = true): void => {
    const dedupKey = `${line}:${key}`;
    if (seen.has(dedupKey)) {
      return;
    }
    seen.add(dedupKey);
    if (isBypass) {
      bypassLines.add(line);
    }
    violations.push({
      rule: "store-handle-boundary",
      location: `${filePath}:${line}`,
      message,
    });
  };

  const bypassMsg = (pattern: string): string =>
    `direct \`${pattern}\` bypasses \`StoreHandle\` (use \`self.store\` / \`StoreHandle\` instead)`;

  if (!STORE_HANDLE_PREFILTER_RE.test(source)) {
    return [];
  }
  const parsed = parseRustFile(source);
  const desktopImportCandidates: { line: number; key: string; message: string }[] = [];
  const nodes = findProdNodes(parsed, [
    "use_declaration",
    "scoped_identifier",
    "scoped_type_identifier",
    "call_expression",
  ]);

  for (const node of nodes) {
    const kind = node.kind();
    const line = lineOf(node);

    if (kind === "use_declaration") {
      for (const fullPath of expandUseDeclarationPaths(node)) {
        if (fullPath.startsWith("alolite_core::storage::")) {
          pushHit(line, "alolite_core::storage::", bypassMsg("alolite_core::storage::"));
        }
        if (
          includeDesktopStorageImports &&
          (fullPath === "alolite_core::storage" || fullPath.startsWith("alolite_core::storage::"))
        ) {
          desktopImportCandidates.push({
            line,
            key: "alolite_core::storage",
            message:
              "`alolite-desktop` must not import `alolite_core::storage`; route through `CoreEngine`",
          });
        }
        const seg = lastSegment(fullPath);
        if (STORE_HANDLE_BYPASS_SYMBOLS.has(seg)) {
          pushHit(line, seg, bypassMsg(seg));
        }
      }
      continue;
    }

    if (
      (kind === "scoped_identifier" || kind === "scoped_type_identifier") &&
      isOutermostScopedPath(node) &&
      !node.inside({ rule: { kind: "use_declaration" } })
    ) {
      const text = compactText(node);
      if (text === "MessageStore::open" || text.endsWith("::MessageStore::open")) {
        pushHit(line, "MessageStore::open", bypassMsg("MessageStore::open"));
      }
      if (text.startsWith("alolite_core::storage::")) {
        pushHit(line, "alolite_core::storage::", bypassMsg("alolite_core::storage::"));
      } else if (includeDesktopStorageImports && text.startsWith("storage::")) {
        desktopImportCandidates.push({
          line,
          key: "storage::",
          message:
            "`alolite-desktop` must not call `storage::*` directly; route through `CoreEngine`",
        });
      }
      const seg = lastSegment(text);
      if (STORE_HANDLE_BYPASS_SYMBOLS.has(seg)) {
        pushHit(line, seg, bypassMsg(seg));
      }
      continue;
    }

    if (kind === "call_expression") {
      const fnNode = unwrapCallee(node.field("function"));
      if (!fnNode) {
        continue;
      }
      if (fnNode.kind() === "identifier") {
        const name = fnNode.text();
        if (STORE_HANDLE_BYPASS_SYMBOLS.has(name)) {
          pushHit(line, name, bypassMsg(name));
        } else if (STORE_HANDLE_BYPASS_CALL_METHODS.has(name)) {
          pushHit(line, `${name}(`, bypassMsg(`${name}(`));
        }
      } else if (fnNode.kind() === "field_expression") {
        const method = fnNode.field("field")?.text() ?? "";
        if (STORE_HANDLE_BYPASS_CALL_METHODS.has(method)) {
          pushHit(line, `${method}(`, bypassMsg(`${method}(`));
        }
      } else if (fnNode.kind() === "scoped_identifier") {
        const seg = lastSegment(compactText(fnNode));
        if (STORE_HANDLE_BYPASS_CALL_METHODS.has(seg)) {
          pushHit(line, `${seg}(`, bypassMsg(`${seg}(`));
        }
      }
    }
  }

  for (const cand of desktopImportCandidates) {
    if (!bypassLines.has(cand.line)) {
      pushHit(cand.line, cand.key, cand.message, false);
    }
  }

  return violations.toSorted((a, b) => {
    const lineA = Number(a.location.split(":").at(-1) ?? 0);
    const lineB = Number(b.location.split(":").at(-1) ?? 0);
    return lineA - lineB;
  });
}

function evaluateProtocolStoragePurityFile(
  filePath: string,
  source: string,
  side: "protocol" | "storage",
): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  const seen = new Set<string>();

  const pushHit = (line: number, key: string, message: string): void => {
    const dedupKey = `${line}:${key}`;
    if (seen.has(dedupKey)) {
      return;
    }
    seen.add(dedupKey);
    violations.push({
      rule: "protocol-storage-purity",
      location: `${filePath}:${line}`,
      message,
    });
  };

  const checkPath = (line: number, fullPath: string): void => {
    if (side === "protocol") {
      if (
        fullPath === "rusqlite" ||
        fullPath.startsWith("rusqlite::") ||
        fullPath.includes("::rusqlite::")
      ) {
        pushHit(
          line,
          "rusqlite",
          "protocol/ must not import `rusqlite` (`INV-5`); move persistence to `storage/`",
        );
      }
      if (fullPath === "crate::storage" || fullPath.startsWith("crate::storage::")) {
        pushHit(
          line,
          "crate::storage",
          "protocol/ must not depend on `crate::storage` (`INV-5`); compose inside `CoreEngine`",
        );
      }
    } else {
      if (
        fullPath === "crate::protocol::session" ||
        fullPath.startsWith("crate::protocol::session::")
      ) {
        pushHit(
          line,
          "crate::protocol::session",
          "storage/ must not import `crate::protocol::session` (`INV-5`); keep HTTP/Session in `protocol/`",
        );
      }
      if (
        fullPath === "reqwest" ||
        fullPath.startsWith("reqwest::") ||
        fullPath.includes("::reqwest::")
      ) {
        pushHit(
          line,
          "reqwest",
          "storage/ must not import `reqwest` (`INV-5`); keep network I/O in `protocol/`",
        );
      }
    }
  };

  if (
    side === "protocol"
      ? !source.includes("rusqlite") && !source.includes("storage")
      : !source.includes("session") && !source.includes("reqwest")
  ) {
    return [];
  }
  const parsed = parseRustFile(source);
  const nodes = findProdNodes(parsed, [
    "use_declaration",
    "extern_crate_declaration",
    "scoped_identifier",
    "scoped_type_identifier",
  ]);
  for (const node of nodes) {
    const kind = node.kind();
    const line = lineOf(node);
    if (kind === "use_declaration") {
      for (const fullPath of expandUseDeclarationPaths(node)) {
        checkPath(line, fullPath);
      }
      continue;
    }
    if (kind === "extern_crate_declaration") {
      const name = node.field("name")?.text();
      if (name) {
        checkPath(line, name);
      }
      continue;
    }
    if (
      (kind === "scoped_identifier" || kind === "scoped_type_identifier") &&
      isOutermostScopedPath(node) &&
      !node.inside({ rule: { kind: "use_declaration" } })
    ) {
      checkPath(line, compactText(node));
    }
  }

  return violations;
}

function isEngineReceiver(receiver: SgNode | null): boolean {
  if (!receiver) {
    return false;
  }
  if (receiver.kind() === "identifier") {
    return receiver.text() === "engine";
  }
  if (receiver.kind() === "field_expression") {
    return receiver.field("field")?.text() === "engine";
  }
  return false;
}

function evaluateTauriCommandBlockingReadsFile(
  filePath: string,
  source: string,
): ArchitectureViolation[] {
  if (!TAURI_BLOCKING_PREFILTER_RE.test(source)) {
    return [];
  }
  const violations: ArchitectureViolation[] = [];
  const seen = new Set<string>();

  const pushHit = (line: number, pattern: string): void => {
    const key = `${line}:${pattern}`;
    if (seen.has(key)) {
      return;
    }
    seen.add(key);
    violations.push({
      rule: "tauri-command-blocking-read",
      location: `${filePath}:${line}`,
      message: `blocking disk I/O \`${pattern}\` in \`alolite-desktop\` (\`INV-3\`); move into \`CoreEngine\` / \`spawn_blocking\``,
    });
  };

  const parsed = parseRustFile(source);
  const nodes = findProdNodes(parsed, [
    "use_declaration",
    "scoped_identifier",
    "scoped_type_identifier",
    "call_expression",
  ]);

  for (const node of nodes) {
    const kind = node.kind();
    const line = lineOf(node);

    if (kind === "use_declaration") {
      for (const fullPath of expandUseDeclarationPaths(node)) {
        if (fullPath.startsWith("std::fs::") || fullPath === "std::fs") {
          pushHit(line, "std::fs::");
        }
        const seg = lastSegment(fullPath);
        if (TAURI_BLOCKING_CALL_NAMES.has(seg)) {
          pushHit(line, seg);
        }
        if (seg === "export_custom_stickers_template") {
          pushHit(line, "export_custom_stickers_template");
        }
      }
      continue;
    }

    if (
      (kind === "scoped_identifier" || kind === "scoped_type_identifier") &&
      isOutermostScopedPath(node) &&
      !node.inside({ rule: { kind: "use_declaration" } })
    ) {
      const text = compactText(node);
      if (text.startsWith("std::fs::")) {
        pushHit(line, "std::fs::");
      }
      for (const banned of TAURI_BLOCKING_SCOPED_PATHS) {
        if (text === banned || text.endsWith(`::${banned}`)) {
          pushHit(line, banned);
        }
      }
      const seg = lastSegment(text);
      if (TAURI_BLOCKING_CALL_NAMES.has(seg)) {
        pushHit(line, seg);
      }
      if (seg === "export_custom_stickers_template") {
        pushHit(line, "export_custom_stickers_template");
      }
      continue;
    }

    if (kind === "call_expression") {
      const fnNode = unwrapCallee(node.field("function"));
      if (!fnNode) {
        continue;
      }
      if (fnNode.kind() === "identifier") {
        const name = fnNode.text();
        if (TAURI_BLOCKING_CALL_NAMES.has(name)) {
          pushHit(line, name);
        } else if (name === "export_custom_stickers_template") {
          pushHit(line, "export_custom_stickers_template");
        }
      } else if (fnNode.kind() === "field_expression") {
        const method = fnNode.field("field")?.text() ?? "";
        if (TAURI_BLOCKING_CALL_NAMES.has(method)) {
          pushHit(line, method);
        } else if (
          method === "export_custom_stickers_template" &&
          !isEngineReceiver(fnNode.field("value"))
        ) {
          pushHit(line, "export_custom_stickers_template");
        }
      }
    }
  }

  return violations;
}

export function evaluateAppPathsRules(
  relPath: string,
  source: string,
  allowRelativeStorageLiterals: boolean,
): ArchitectureViolation[] {
  if (
    !source.includes("set_current_dir") &&
    (allowRelativeStorageLiterals || !APP_PATHS_PREFILTER_RE.test(source))
  ) {
    return [];
  }
  const violations: ArchitectureViolation[] = [];
  const seen = new Set<string>();
  const parsed = parseRustFile(source);

  const pushHit = (line: number, key: string, message: string): void => {
    const dedup = `${line}:${key}`;
    if (seen.has(dedup)) {
      return;
    }
    seen.add(dedup);
    violations.push({
      rule: "app-paths-boundary",
      location: `${relPath}:${line}`,
      message,
    });
  };

  const kinds = allowRelativeStorageLiterals
    ? ["use_declaration", "scoped_identifier", "call_expression"]
    : [
        "use_declaration",
        "scoped_identifier",
        "call_expression",
        "string_literal",
        "raw_string_literal",
      ];

  for (const node of findProdNodes(parsed, kinds)) {
    const kind = node.kind();
    const line = lineOf(node);

    if (kind === "use_declaration") {
      for (const fullPath of expandUseDeclarationPaths(node)) {
        if (lastSegment(fullPath) === "set_current_dir") {
          pushHit(
            line,
            "set_current_dir",
            "`set_current_dir` is banned; inject `AppPaths` instead of mutating process-global `cwd`",
          );
        }
      }
      continue;
    }

    if (
      kind === "scoped_identifier" &&
      isOutermostScopedPath(node) &&
      !node.inside({ rule: { kind: "use_declaration" } })
    ) {
      if (lastSegment(compactText(node)) === "set_current_dir") {
        pushHit(
          line,
          "set_current_dir",
          "`set_current_dir` is banned; inject `AppPaths` instead of mutating process-global `cwd`",
        );
      }
      continue;
    }

    if (kind === "call_expression") {
      const fnNode = unwrapCallee(node.field("function"));
      if (fnNode?.kind() === "identifier" && fnNode.text() === "set_current_dir") {
        pushHit(
          line,
          "set_current_dir",
          "`set_current_dir` is banned; inject `AppPaths` instead of mutating process-global `cwd`",
        );
      }
      continue;
    }

    if (
      !allowRelativeStorageLiterals &&
      (kind === "string_literal" || kind === "raw_string_literal")
    ) {
      const value = extractStringLiteralValue(node);
      if (value !== null && EXACT_RELATIVE_STORAGE_LITERAL_RE.test(value)) {
        pushHit(
          line,
          "raw-storage-literal",
          "raw relative storage literal is banned outside `common/data_dir.rs`; resolve via `AppPaths`",
        );
      }
    }
  }

  return violations;
}

export function checkStoreHandleBoundary(repoRoot: string): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  const engineDir = path.join(repoRoot, "crates/alolite-core/src/core/engine");
  for (const filePath of walkFiles(engineDir, (p) => p.endsWith(".rs"))) {
    const base = path.basename(filePath);
    const rel = path.relative(repoRoot, filePath);
    const normRel = rel.replaceAll("\\", "/");
    if (
      normRel === "crates/alolite-core/src/core/engine/store_handle.rs" ||
      base === "tests.rs" ||
      normRel.startsWith("crates/alolite-core/src/core/engine/store_handle/")
    ) {
      continue;
    }
    const src = readFileSync(filePath, "utf8");
    violations.push(...evaluateStoreHandleBoundaryFile(rel, src, false));
  }
  for (const mcpRel of [
    "crates/alolite-mcp/src/bin/alolite-mcp.rs",
    "crates/alolite-core/src/bin/alolite-mcp.rs",
  ]) {
    const mcpBin = path.join(repoRoot, mcpRel);
    if (existsSync(mcpBin)) {
      violations.push(
        ...evaluateStoreHandleBoundaryFile(mcpRel, readFileSync(mcpBin, "utf8"), false),
      );
    }
  }
  const desktopDir = path.join(repoRoot, "crates/alolite-desktop/src");
  for (const filePath of walkFiles(desktopDir, (p) => p.endsWith(".rs"))) {
    if (path.basename(filePath) === "tests.rs") {
      continue;
    }
    const rel = path.relative(repoRoot, filePath).replaceAll("\\", "/");
    violations.push(...evaluateStoreHandleBoundaryFile(rel, readFileSync(filePath, "utf8"), true));
  }
  return violations;
}

export function checkProtocolStoragePurity(repoRoot: string): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  for (const protocolDir of [
    path.join(repoRoot, "crates/alolite-protocol/src"),
    path.join(repoRoot, "crates/alolite-core/src/protocol"),
  ])
    for (const filePath of walkFiles(protocolDir, (p) => p.endsWith(".rs"))) {
      const rel = path.relative(repoRoot, filePath);
      violations.push(
        ...evaluateProtocolStoragePurityFile(rel, readFileSync(filePath, "utf8"), "protocol"),
      );
    }
  for (const storageDir of [
    path.join(repoRoot, "crates/alolite-storage/src"),
    path.join(repoRoot, "crates/alolite-core/src/storage"),
  ])
    for (const filePath of walkFiles(storageDir, (p) => p.endsWith(".rs"))) {
      const rel = path.relative(repoRoot, filePath);
      violations.push(
        ...evaluateProtocolStoragePurityFile(rel, readFileSync(filePath, "utf8"), "storage"),
      );
    }
  return violations;
}

export function checkTauriCommandBlockingReads(repoRoot: string): ArchitectureViolation[] {
  const desktopDir = path.join(repoRoot, "crates/alolite-desktop/src");
  const violations: ArchitectureViolation[] = [];
  for (const filePath of walkFiles(desktopDir, (p) => p.endsWith(".rs"))) {
    if (path.basename(filePath) === "tests.rs") {
      continue;
    }
    const rel = path.relative(repoRoot, filePath).replaceAll("\\", "/");
    violations.push(...evaluateTauriCommandBlockingReadsFile(rel, readFileSync(filePath, "utf8")));
  }
  return violations;
}

export function checkAppPathsBoundary(repoRoot: string): ArchitectureViolation[] {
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
      const isDataDir =
        rel === "crates/alolite-common/src/data_dir.rs" ||
        rel === "crates/alolite-common/src/data_dir/mod.rs" ||
        rel === "crates/alolite-core/src/common/data_dir.rs";
      violations.push(...evaluateAppPathsRules(rel, readFileSync(filePath, "utf8"), isDataDir));
    }
  }
  return violations;
}

function isAsyncFunctionItem(node: SgNode): boolean {
  if (node.kind() !== "function_item") {
    return false;
  }
  const mods = node.children().find((c) => c.kind() === "function_modifiers");
  return mods ? /\basync\b/.test(mods.text()) : false;
}

function isSpawnBlockingCall(node: SgNode): boolean {
  if (node.kind() !== "call_expression") {
    return false;
  }
  const fnNode = unwrapCallee(node.field("function"));
  return fnNode ? lastSegment(compactText(fnNode)) === "spawn_blocking" : false;
}

export function evaluateCoreAsyncBlockingFs(
  relPath: string,
  source: string,
): ArchitectureViolation[] {
  if (!source.includes("std::fs::")) {
    return [];
  }
  const violations: ArchitectureViolation[] = [];
  const seenLines = new Set<number>();
  const parsed = parseRustFile(source);

  const fsNodes = findProdNodes(parsed, ["scoped_identifier", "scoped_type_identifier"]);
  for (const node of fsNodes) {
    if (!isOutermostScopedPath(node) || !compactText(node).startsWith("std::fs::")) {
      continue;
    }
    let inAsyncFn = false;
    let inSpawnBlocking = false;
    let cur = node.parent();
    while (cur) {
      if (isSpawnBlockingCall(cur)) {
        inSpawnBlocking = true;
        break;
      }
      if (cur.kind() === "async_block") {
        inAsyncFn = true;
        break;
      }
      if (cur.kind() === "function_item") {
        inAsyncFn = isAsyncFunctionItem(cur);
        break;
      }
      cur = cur.parent();
    }
    if (inAsyncFn && !inSpawnBlocking) {
      const line = lineOf(node);
      if (!seenLines.has(line)) {
        seenLines.add(line);
        violations.push({
          rule: "core-engine-async-blocking-fs",
          location: `${relPath}:${line}`,
          message:
            "blocking `std::fs::` inside `async fn` in `core/`; move into `tokio::task::spawn_blocking`",
        });
      }
    }
  }

  return violations;
}

export function checkCoreEngineAsyncBlockingFs(repoRoot: string): ArchitectureViolation[] {
  const coreDir = path.join(repoRoot, "crates/alolite-core/src/core");
  const violations: ArchitectureViolation[] = [];
  for (const filePath of walkFiles(coreDir, (p) => p.endsWith(".rs"))) {
    if (path.basename(filePath) === "tests.rs") {
      continue;
    }
    const rel = path.relative(repoRoot, filePath).replaceAll("\\", "/");
    violations.push(...evaluateCoreAsyncBlockingFs(rel, readFileSync(filePath, "utf8")));
  }
  return violations;
}

function isPureFieldOrIdentChain(node: SgNode | null): boolean {
  if (!node) {
    return false;
  }
  const kind = node.kind();
  if (kind === "identifier" || kind === "self") {
    return true;
  }
  if (kind === "field_expression") {
    return isPureFieldOrIdentChain(node.field("value"));
  }
  return false;
}

function isPureTakeCall(arg: SgNode): boolean {
  if (arg.kind() !== "call_expression") {
    return false;
  }
  const fnNode = arg.field("function");
  if (!fnNode || fnNode.kind() !== "field_expression") {
    return false;
  }
  if (fnNode.field("field")?.text() !== "take") {
    return false;
  }
  const args = arg.field("arguments");
  const namedArgs = args ? args.children().filter((c) => c.isNamed()) : [];
  if (namedArgs.length !== 0) {
    return false;
  }
  return isPureFieldOrIdentChain(fnNode.field("value"));
}

export function evaluateDropCallSwallowing(
  relPath: string,
  source: string,
): ArchitectureViolation[] {
  if (!source.includes("drop")) {
    return [];
  }
  const violations: ArchitectureViolation[] = [];
  const parsed = parseRustFile(source);

  for (const node of findProdNodes(parsed, ["call_expression"])) {
    const fnNode = unwrapCallee(node.field("function"));
    if (!fnNode) {
      continue;
    }
    const fnText = compactText(fnNode);
    if (fnText !== "drop" && fnText !== "std::mem::drop" && fnText !== "core::mem::drop") {
      continue;
    }
    const argsNode = node.field("arguments");
    const firstArg = argsNode?.children().find((c) => c.isNamed());
    if (!firstArg || isPureTakeCall(firstArg)) {
      continue;
    }
    const hasCall =
      firstArg.kind() === "call_expression" ||
      firstArg.kind() === "await_expression" ||
      firstArg.kind() === "macro_invocation" ||
      firstArg.find({
        rule: {
          any: [
            { kind: "call_expression" },
            { kind: "await_expression" },
            { kind: "macro_invocation" },
          ],
        },
      }) !== null;
    if (hasCall) {
      violations.push({
        rule: "no-drop-call-swallow",
        location: `${relPath}:${lineOf(node)}`,
        message:
          'do not use `drop(...)` to swallow a call\'s return value/Result; handle or log the error, or use `#[allow(clippy::let_underscore_must_use, reason = "...")] let _ = ...;` for best-effort cleanup',
      });
    }
  }

  return violations;
}

function evaluateNoUnpooledStoreOpenFile(
  filePath: string,
  source: string,
): ArchitectureViolation[] {
  if (!source.includes("MessageStore::open")) {
    return [];
  }
  const violations: ArchitectureViolation[] = [];
  const seen = new Set<string>();
  const parsed = parseRustFile(source);

  for (const node of findProdNodes(parsed, ["call_expression"])) {
    const fnNode = unwrapCallee(node.field("function"));
    if (!fnNode) {
      continue;
    }
    const text = compactText(fnNode);
    const line = lineOf(node);
    if (text === "MessageStore::open" || text.endsWith("::MessageStore::open")) {
      const key = `${line}:open`;
      if (!seen.has(key)) {
        seen.add(key);
        violations.push({
          rule: "no-unpooled-store-open",
          location: `${filePath}:${line}`,
          message:
            "`MessageStore::open(` is banned outside `storage/`; route database access through `SqliteStorePool` / `StoreHandle`",
        });
      }
    } else if (
      text === "MessageStore::open_with_keyring" ||
      text.endsWith("::MessageStore::open_with_keyring")
    ) {
      const key = `${line}:open_with_keyring`;
      if (!seen.has(key)) {
        seen.add(key);
        violations.push({
          rule: "no-unpooled-store-open",
          location: `${filePath}:${line}`,
          message:
            "`MessageStore::open_with_keyring(` is banned outside `storage/`; route database access through `SqliteStorePool` / `StoreHandle`",
        });
      }
    }
  }

  return violations;
}

export function checkNoUnpooledStoreOpen(repoRoot: string): ArchitectureViolation[] {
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
      if (
        rel.startsWith("crates/alolite-storage/src/") ||
        rel.startsWith("crates/alolite-core/src/storage/") ||
        rel === "crates/alolite-core/src/core/engine/zl_zip_importer.rs"
      ) {
        continue;
      }
      violations.push(...evaluateNoUnpooledStoreOpenFile(rel, readFileSync(filePath, "utf8")));
    }
  }
  return violations;
}

export function checkDropCallErrorSwallowing(repoRoot: string): ArchitectureViolation[] {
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
      violations.push(...evaluateDropCallSwallowing(rel, readFileSync(filePath, "utf8")));
    }
  }
  return violations;
}

export function checkNoDesktopInCore(repoRoot: string): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  const coreSrc = path.join(repoRoot, "crates/alolite-core/src");
  for (const filePath of walkFiles(coreSrc, (p) => p.endsWith(".rs"))) {
    const rel = path.relative(repoRoot, filePath).replaceAll("\\", "/");
    const base = path.basename(filePath);
    if (/^desktop_.*\.rs$/.test(base)) {
      violations.push({
        rule: "no-desktop-in-core",
        location: rel,
        message:
          "`desktop_*.rs` files are banned in `crates/alolite-core/src/` (`ADR-0004`); keep desktop UI state in `crates/alolite-desktop/src/state/`",
      });
    }
    if (base === "tests.rs") {
      continue;
    }
    const source = readFileSync(filePath, "utf8");
    if (!source.includes("desktop_")) {
      continue;
    }
    const parsed = parseRustFile(source);
    for (const node of findProdNodes(parsed, ["mod_item"])) {
      const hasVis = node.children().some((c) => c.kind() === "visibility_modifier");
      const name = node.field("name")?.text() ?? "";
      if (hasVis && name.startsWith("desktop_")) {
        violations.push({
          rule: "no-desktop-in-core",
          location: `${rel}:${lineOf(node)}`,
          message:
            "`alolite-core` must not declare `pub mod desktop_*` (`ADR-0004`); keep desktop UI state in `crates/alolite-desktop/src/state/`",
        });
      }
    }
  }
  return violations;
}

function isCoreEventSinkImpl(node: SgNode): boolean {
  if (node.kind() !== "impl_item") {
    return false;
  }
  const traitNode = node.field("trait");
  return traitNode ? lastSegment(compactText(traitNode)) === "CoreEventSink" : false;
}

export function evaluateEventSinkNoDirectWindowQueries(
  relPath: string,
  source: string,
): ArchitectureViolation[] {
  if (!source.includes("handle_core_event") && !source.includes("CoreEventSink")) {
    return [];
  }
  const violations: ArchitectureViolation[] = [];
  const parsed = parseRustFile(source);

  const fns = findProdNodes(parsed, ["function_item"]);
  for (const fnNode of fns) {
    const fnName = fnNode.field("name")?.text() ?? "";
    let isTargetSinkFn = fnName === "handle_core_event";
    if (!isTargetSinkFn && fnName === "emit") {
      let cur = fnNode.parent();
      while (cur) {
        if (isCoreEventSinkImpl(cur)) {
          isTargetSinkFn = true;
          break;
        }
        cur = cur.parent();
      }
    }
    if (!isTargetSinkFn) {
      continue;
    }
    const calls = fnNode
      .findAll({ rule: { kind: "call_expression" } })
      .filter((call) => !isInCfgTestRange(call, parsed.cfgTestRanges));
    for (const call of calls) {
      const callee = unwrapCallee(call.field("function"));
      if (callee?.kind() !== "field_expression") {
        continue;
      }
      const method = callee.field("field")?.text() ?? "";
      const namedArgs =
        call
          .field("arguments")
          ?.children()
          .filter((c) => c.isNamed()) ?? [];
      const isZeroArgWindowQuery = ZERO_ARG_WINDOW_METHODS.has(method) && namedArgs.length === 0;
      const isMenuMutation = MENU_MUTATION_METHODS.has(method);
      if (isZeroArgWindowQuery || isMenuMutation) {
        violations.push({
          rule: "event-sink-no-direct-window-queries",
          location: `${relPath}:${lineOf(call)}`,
          message:
            "direct window/menu call (`.is_focused()`, `.is_visible()`, `.is_minimized()`, `.set_text(`, `.set_checked(`) inside `handle_core_event` / `CoreEventSink::emit` blocks `CoreEngine` threads; offload onto a background worker",
        });
      }
    }
  }

  return violations;
}

export function checkEventSinkNoDirectWindowQueries(repoRoot: string): ArchitectureViolation[] {
  const desktopDir = path.join(repoRoot, "crates/alolite-desktop/src");
  const violations: ArchitectureViolation[] = [];
  for (const filePath of walkFiles(desktopDir, (p) => p.endsWith(".rs"))) {
    if (path.basename(filePath) === "tests.rs") {
      continue;
    }
    const rel = path.relative(repoRoot, filePath).replaceAll("\\", "/");
    violations.push(...evaluateEventSinkNoDirectWindowQueries(rel, readFileSync(filePath, "utf8")));
  }
  return violations;
}

export function evaluateZaloHostsInEndpointsOnly(
  relPath: string,
  source: string,
): ArchitectureViolation[] {
  const normalized = relPath.replaceAll("\\", "/");
  if (
    normalized.endsWith("protocol/endpoints.rs") ||
    normalized.endsWith("/tests.rs") ||
    normalized.endsWith("_tests.rs")
  ) {
    return [];
  }
  if (!HARDCODED_ZALO_URL_RE.test(source)) {
    return [];
  }
  const violations: ArchitectureViolation[] = [];
  const seenLines = new Set<number>();
  const parsed = parseRustFile(source);

  for (const node of findProdNodes(parsed, ["string_literal", "raw_string_literal"])) {
    const value = extractStringLiteralValue(node);
    if (value !== null && HARDCODED_ZALO_URL_RE.test(value)) {
      const line = lineOf(node);
      if (!seenLines.has(line)) {
        seenLines.add(line);
        violations.push({
          rule: "zalo-hosts-in-endpoints-only",
          location: `${normalized}:${line}`,
          message:
            "Hardcoded Zalo URL outside `crates/alolite-core/src/protocol/endpoints.rs`. Centralize all Zalo hosts in `protocol/endpoints.rs`.",
        });
      }
    }
  }

  return violations;
}

export function checkZaloHostsInEndpointsOnly(repoRoot: string): ArchitectureViolation[] {
  const coreDir = path.join(repoRoot, "crates/alolite-core/src");
  const violations: ArchitectureViolation[] = [];
  for (const filePath of walkFiles(coreDir, (p) => p.endsWith(".rs"))) {
    const rel = path.relative(repoRoot, filePath).replaceAll("\\", "/");
    violations.push(...evaluateZaloHostsInEndpointsOnly(rel, readFileSync(filePath, "utf8")));
  }
  return violations;
}

function findTauriCommandAttribute(fnNode: SgNode): SgNode | null {
  for (const attrItem of getPrecedingAttributes(fnNode)) {
    const attr = attrItem.children().find((c) => c.kind() === "attribute");
    const attrPath = attr?.children().find((c) => c.isNamed());
    if (attrPath && compactText(attrPath) === "tauri::command") {
      return attrItem;
    }
  }
  return null;
}

function returnsResultWithStringError(fnNode: SgNode): boolean {
  const returnType = fnNode.field("return_type");
  if (!returnType || returnType.kind() !== "generic_type") {
    return false;
  }
  const typeNode = returnType.field("type");
  if (!typeNode || lastSegment(compactText(typeNode)) !== "Result") {
    return false;
  }
  const typeArgs = returnType.field("type_arguments");
  if (!typeArgs) {
    return false;
  }
  const args = typeArgs.children().filter((c) => c.isNamed());
  if (args.length !== 2) {
    return false;
  }
  const errType = compactText(args[1]!);
  return errType === "String" || errType === "std::string::String";
}

export function evaluateTypedTauriCommandErrors(
  relPath: string,
  source: string,
): ArchitectureViolation[] {
  const normalized = relPath.replaceAll("\\", "/");
  const violations: ArchitectureViolation[] = [];
  const parsed = parseRustFile(source);

  for (const node of findProdNodes(parsed, ["function_item"])) {
    const tauriAttr = findTauriCommandAttribute(node);
    if (!tauriAttr) {
      continue;
    }
    if (returnsResultWithStringError(node)) {
      const fnName = node.field("name")?.text() ?? "<unknown>";
      violations.push({
        rule: "typed-tauri-command-errors",
        location: `${normalized}:${lineOf(tauriAttr)}`,
        message: `#[tauri::command] \`${fnName}\` returns \`Result<_, String>\`; return \`Result<_, CoreErrorDto>\` instead.`,
      });
    }
  }

  return violations;
}

export function checkTypedTauriCommandErrors(repoRoot: string): ArchitectureViolation[] {
  const filePath = path.join(repoRoot, "crates/alolite-desktop/src/commands.rs");
  if (!existsSync(filePath)) return [];
  const rel = path.relative(repoRoot, filePath).replaceAll("\\", "/");
  return evaluateTypedTauriCommandErrors(rel, readFileSync(filePath, "utf8"));
}

export function evaluateNoStringErrorClassification(
  relPath: string,
  source: string,
): ArchitectureViolation[] {
  const normalized = relPath.replaceAll("\\", "/");
  if (normalized.endsWith("/tests.rs") || normalized.endsWith("_tests.rs")) {
    return [];
  }
  if (!source.includes(".contains(") || !VN_CLASSIFY_KEYWORD_RE.test(source)) {
    return [];
  }
  const violations: ArchitectureViolation[] = [];
  const parsed = parseRustFile(source);

  for (const node of findProdNodes(parsed, ["call_expression"])) {
    const fnNode = unwrapCallee(node.field("function"));
    if (!fnNode || fnNode.kind() !== "field_expression") {
      continue;
    }
    if (fnNode.field("field")?.text() !== "contains") {
      continue;
    }
    const firstArg = node
      .field("arguments")
      ?.children()
      .find((c) => c.isNamed());
    if (!firstArg) {
      continue;
    }
    const value = extractStringLiteralValue(firstArg);
    if (value !== null && VN_CLASSIFY_KEYWORD_RE.test(value)) {
      violations.push({
        rule: "no-string-error-classification",
        location: `${normalized}:${lineOf(node)}`,
        message:
          "Do not classify errors or sync stages via Vietnamese substring `.contains(...)`; use `TypedCoreError`, `CoreErrorCode`, or explicit stage enums.",
      });
    }
  }

  return violations;
}

export function checkNoStringErrorClassification(repoRoot: string): ArchitectureViolation[] {
  const dirs = [
    path.join(repoRoot, "crates/alolite-common/src"),
    path.join(repoRoot, "crates/alolite-protocol/src"),
    path.join(repoRoot, "crates/alolite-core/src/core"),
    path.join(repoRoot, "crates/alolite-core/src/common"),
    path.join(repoRoot, "crates/alolite-core/src/protocol"),
  ];
  const violations: ArchitectureViolation[] = [];
  for (const dir of dirs) {
    for (const filePath of walkFiles(dir, (p) => p.endsWith(".rs"))) {
      const rel = path.relative(repoRoot, filePath).replaceAll("\\", "/");
      violations.push(...evaluateNoStringErrorClassification(rel, readFileSync(filePath, "utf8")));
    }
  }
  return violations;
}

// Zero-tolerance cap for Vietnamese literals inside backend error constructors.
// All legacy call sites have been migrated to TypedCoreError / CoreErrorReason / English diagnostics.
export const VIETNAMESE_ERROR_CONSTRUCTOR_RATCHET_MAX = 0;

function findFirstVietnameseLiteral(subtree: SgNode): string | null {
  if (subtree.kind() === "string_literal" || subtree.kind() === "raw_string_literal") {
    const value = extractStringLiteralValue(subtree);
    return value !== null && VN_DIACRITIC_RE.test(value) ? value : null;
  }
  const literals = subtree.findAll({
    rule: { any: [{ kind: "string_literal" }, { kind: "raw_string_literal" }] },
  });
  for (const lit of literals) {
    const value = extractStringLiteralValue(lit);
    if (value !== null && VN_DIACRITIC_RE.test(value)) {
      return value;
    }
  }
  return null;
}

function isErrorMessageExpression(expr: SgNode): boolean {
  const kind = expr.kind();
  if (kind === "string_literal" || kind === "raw_string_literal") {
    return true;
  }
  if (kind === "parenthesized_expression") {
    const inner = expr.children().find((c) => c.isNamed());
    return inner ? isErrorMessageExpression(inner) : false;
  }
  if (kind === "if_expression" || kind === "match_expression" || kind === "binary_expression") {
    return expr
      .children()
      .some(
        (c) =>
          c.isNamed() &&
          (isErrorMessageExpression(c) ||
            c.kind() === "block" ||
            c.kind() === "else_clause" ||
            c.kind() === "match_block"),
      );
  }
  if (kind === "macro_invocation") {
    const macroNode = expr.field("macro");
    return macroNode ? ERR_MESSAGE_MACROS.has(compactText(macroNode)) : false;
  }
  if (kind === "call_expression") {
    const fnNode = unwrapCallee(expr.field("function"));
    if (!fnNode) {
      return false;
    }
    if (fnNode.kind() === "scoped_identifier") {
      const text = compactText(fnNode);
      return (
        /(?:^|::)(?:CoreErrorDto|TypedCoreError)::[a-z_]+$/.test(text) ||
        text === "String::from" ||
        text === "std::string::String::from"
      );
    }
    if (fnNode.kind() === "field_expression") {
      const method = fnNode.field("field")?.text() ?? "";
      return ERR_MESSAGE_HELPER_METHODS.has(method);
    }
  }
  return false;
}

function getErrorConstructorKind(node: SgNode): "direct" | "err_wrapper" | null {
  if (node.kind() !== "call_expression") {
    return null;
  }
  const fnNode = unwrapCallee(node.field("function"));
  if (!fnNode) {
    return null;
  }
  const kind = fnNode.kind();
  if (kind === "identifier") {
    return fnNode.text() === "Err" ? "err_wrapper" : null;
  }
  if (kind === "field_expression") {
    const method = fnNode.field("field")?.text() ?? "";
    return method === "context" || method === "with_context" ? "direct" : null;
  }
  if (kind === "scoped_identifier") {
    const text = compactText(fnNode);
    if (text.endsWith("::Err")) {
      return "err_wrapper";
    }
    if (/(?:^|::)(?:CoreErrorDto|TypedCoreError)::[a-z_]+$/.test(text)) {
      return "direct";
    }
  }
  return null;
}

export function evaluateVietnameseInErrorConstructors(
  relPath: string,
  source: string,
): ArchitectureViolation[] {
  const normalized = relPath.replaceAll("\\", "/");
  if (normalized.endsWith("/tests.rs") || normalized.endsWith("_tests.rs")) {
    return [];
  }
  if (!VN_DIACRITIC_RE.test(source)) {
    return [];
  }
  const violations: ArchitectureViolation[] = [];
  const reportedRanges: { start: number; end: number }[] = [];
  const isCovered = (node: SgNode): boolean => {
    const idx = node.range().start.index;
    return reportedRanges.some((r) => idx >= r.start && idx < r.end);
  };

  const parsed = parseRustFile(source);
  for (const node of findProdNodes(parsed, ["macro_invocation", "call_expression"])) {
    if (isCovered(node)) {
      continue;
    }
    const kind = node.kind();

    if (kind === "macro_invocation") {
      const macroNode = node.field("macro");
      const macroPath = macroNode ? compactText(macroNode) : "";
      if (ERROR_MACRO_PATHS.has(macroPath)) {
        const tokenTree = node.children().find((c) => c.kind() === "token_tree");
        const vnLiteral = tokenTree ? findFirstVietnameseLiteral(tokenTree) : null;
        if (vnLiteral !== null) {
          const r = node.range();
          reportedRanges.push({ start: r.start.index, end: r.end.index });
          violations.push({
            rule: "no-vietnamese-in-error-constructors",
            location: `${normalized}:${lineOf(node)}`,
            message: `Backend error constructor embeds Vietnamese prose ("${vnLiteral.slice(0, 60)}"); use TypedCoreError / CoreErrorCode and map UI copy in frontend i18n.`,
          });
        }
      }
      continue;
    }

    const ctorKind = getErrorConstructorKind(node);
    if (!ctorKind) {
      continue;
    }
    const argsNode = node.field("arguments");
    if (!argsNode) {
      continue;
    }
    if (ctorKind === "err_wrapper") {
      const firstArg = argsNode.children().find((c) => c.isNamed());
      if (!firstArg || !isErrorMessageExpression(firstArg)) {
        continue;
      }
    }
    const vnLiteral = findFirstVietnameseLiteral(argsNode);
    if (vnLiteral !== null) {
      const r = node.range();
      reportedRanges.push({ start: r.start.index, end: r.end.index });
      violations.push({
        rule: "no-vietnamese-in-error-constructors",
        location: `${normalized}:${lineOf(node)}`,
        message: `Backend error constructor embeds Vietnamese prose ("${vnLiteral.slice(0, 60)}"); use TypedCoreError / CoreErrorCode and map UI copy in frontend i18n.`,
      });
    }
  }

  return violations;
}

export function checkNoVietnameseInErrorConstructors(repoRoot: string): ArchitectureViolation[] {
  const targets = [
    path.join(repoRoot, "crates/alolite-common/src/error.rs"),
    path.join(repoRoot, "crates/alolite-protocol/src"),
    path.join(repoRoot, "crates/alolite-core/src/core"),
    path.join(repoRoot, "crates/alolite-core/src/common/error.rs"),
    path.join(repoRoot, "crates/alolite-core/src/protocol"),
    path.join(repoRoot, "crates/alolite-desktop/src/commands.rs"),
  ];
  const files: string[] = [];
  for (const target of targets) {
    if (target.endsWith(".rs")) {
      if (existsSync(target)) files.push(target);
    } else {
      files.push(...walkFiles(target, (p) => p.endsWith(".rs")));
    }
  }
  const hits: ArchitectureViolation[] = [];
  for (const filePath of files) {
    const rel = path.relative(repoRoot, filePath).replaceAll("\\", "/");
    hits.push(...evaluateVietnameseInErrorConstructors(rel, readFileSync(filePath, "utf8")));
  }
  if (hits.length <= VIETNAMESE_ERROR_CONSTRUCTOR_RATCHET_MAX) {
    return [];
  }
  return [
    {
      rule: "no-vietnamese-in-error-constructors",
      location: "scripts/checks/rust-boundaries.ts",
      message: `Found ${hits.length} Vietnamese backend error constructor(s), exceeding ratchet cap ${VIETNAMESE_ERROR_CONSTRUCTOR_RATCHET_MAX}. Do not add new Vietnamese prose inside Rust error constructors.`,
    },
    ...hits.slice(0, 10),
  ];
}

export function evaluateNoFromErrorInDispatch(
  relPath: string,
  source: string,
): ArchitectureViolation[] {
  if (!source.includes("from_error")) {
    return [];
  }
  const normalized = relPath.replaceAll("\\", "/");
  const violations: ArchitectureViolation[] = [];
  const parsed = parseRustFile(source);

  for (const node of findProdNodes(parsed, ["scoped_identifier"])) {
    if (!isOutermostScopedPath(node)) {
      continue;
    }
    const text = compactText(node);
    if (text === "CoreErrorDto::from_error" || text.endsWith("::CoreErrorDto::from_error")) {
      violations.push({
        rule: "no-from-error-in-dispatch",
        location: `${normalized}:${lineOf(node)}`,
        message:
          "`CoreErrorDto::from_error` in `dispatch.rs` drops `TypedCoreError` and `anyhow` downcasts; use `CoreErrorDto::from_anyhow` or return `CoreErrorDto` directly.",
      });
    }
  }

  return violations;
}

export function checkNoFromErrorInDispatch(repoRoot: string): ArchitectureViolation[] {
  const filePath = path.join(repoRoot, "crates/alolite-core/src/core/engine/dispatch.rs");
  if (!existsSync(filePath)) return [];
  const rel = path.relative(repoRoot, filePath).replaceAll("\\", "/");
  return evaluateNoFromErrorInDispatch(rel, readFileSync(filePath, "utf8"));
}

export function evaluateNoDuplicateCommonHelpers(
  relPath: string,
  source: string,
): ArchitectureViolation[] {
  const normalized = relPath.replaceAll("\\", "/");
  if (!normalized.endsWith(".rs") || /\/tests\.rs$|\/tests\//.test(normalized)) {
    return [];
  }
  const violations: ArchitectureViolation[] = [];
  const parsed = parseRustFile(source);

  if (
    normalized !== "crates/alolite-common/src/clock.rs" &&
    normalized !== "crates/alolite-core/src/common/clock.rs"
  ) {
    const reportedLines = new Set<number>();
    for (const node of findProdNodes(parsed, ["call_expression"])) {
      const text = compactText(node);
      const line = lineOf(node);
      if (
        !reportedLines.has(line) &&
        text.includes("SystemTime::now()") &&
        text.includes("duration_since") &&
        text.includes("UNIX_EPOCH")
      ) {
        reportedLines.add(line);
        violations.push({
          rule: "no-raw-unix-epoch-outside-clock",
          location: `${normalized}:${line}`,
          message:
            "Do not call `SystemTime::now().duration_since(UNIX_EPOCH)` directly; use `alolite_core::clock::{unix_now, now_ms, now_nanos}`.",
        });
      }
    }
  }

  if (
    normalized !== "crates/alolite-common/src/lib.rs" &&
    normalized !== "crates/alolite-core/src/common/mod.rs"
  ) {
    for (const node of findProdNodes(parsed, ["macro_invocation"])) {
      const text = compactText(node);
      if (
        (text.startsWith("format!(") || text.startsWith("write!(")) &&
        (text.includes('"{:02x}"') || text.includes('"{:02X}"'))
      ) {
        violations.push({
          rule: "no-handrolled-hex-format",
          location: `${normalized}:${lineOf(node)}`,
          message:
            "Do not hand-roll hex formatting with `{:02x}`; use `alolite_core::common::hex_lower`.",
        });
      }
    }

    const reportedHttpLines = new Set<number>();
    for (const node of findProdNodes(parsed, ["binary_expression", "call_expression"])) {
      const text = compactText(node);
      const line = lineOf(node);
      if (
        !reportedHttpLines.has(line) &&
        node.kind() === "binary_expression" &&
        text.includes('.starts_with("http://")') &&
        text.includes('.starts_with("https://")')
      ) {
        reportedHttpLines.add(line);
        violations.push({
          rule: "no-handrolled-http-scheme-check",
          location: `${normalized}:${line}`,
          message:
            'Do not hand-roll `starts_with("http://") || starts_with("https://")`; use `alolite_core::common::is_http_url`.',
        });
      }
      if (
        !reportedHttpLines.has(line) &&
        node.kind() === "call_expression" &&
        text.includes('.replace("http://","https://")')
      ) {
        reportedHttpLines.add(line);
        violations.push({
          rule: "no-handrolled-http-upgrade",
          location: `${normalized}:${line}`,
          message:
            'Do not hand-roll `.replace("http://", "https://")`; use `alolite_core::common::upgrade_http_to_https`.',
        });
      }
    }

    for (const node of findProdNodes(parsed, ["function_item"])) {
      const nameNode = node.field("name");
      const fnName = nameNode?.text() ?? "";
      if (fnName === "strip_vn_diacritics" || fnName === "is_combining_mark") {
        violations.push({
          rule: "no-duplicate-vn-diacritics",
          location: `${normalized}:${lineOf(node)}`,
          message: `Do not re-implement \`${fnName}\`; use \`alolite_core::common::strip_vn_diacritics\`.`,
        });
      }
    }
  }

  return violations;
}

export function checkNoDuplicateCommonHelpers(repoRoot: string): ArchitectureViolation[] {
  const cratesDir = path.join(repoRoot, "crates");
  if (!existsSync(cratesDir)) return [];
  const violations: ArchitectureViolation[] = [];
  for (const filePath of walkFiles(cratesDir, (p) => p.endsWith(".rs"))) {
    const rel = path.relative(repoRoot, filePath).replaceAll("\\", "/");
    violations.push(...evaluateNoDuplicateCommonHelpers(rel, readFileSync(filePath, "utf8")));
  }
  return violations;
}

const RUST_TYPE_OR_CONST_DEDICATED_FILES = new Set([
  "mod.rs",
  "lib.rs",
  "main.rs",
  "types.rs",
  "constants.rs",
  "model.rs",
  "models.rs",
  "error.rs",
  "ipc.rs",
  "events.rs",
  "settings.rs",
  "commands.rs",
  "endpoints.rs",
]);

function isPurePublicRustStruct(node: SgNode): boolean {
  const hasPubVis = node.children().some((c) => c.kind() === "visibility_modifier");
  if (!hasPubVis) return false;
  const fieldList = node.children().find((c) => c.kind() === "field_declaration_list");
  if (fieldList) {
    const fields = fieldList.children().filter((c) => c.kind() === "field_declaration");
    return (
      fields.length > 0 &&
      fields.every((f) => f.children().some((c) => c.kind() === "visibility_modifier"))
    );
  }
  const orderedList = node.children().find((c) => c.kind() === "ordered_field_declaration_list");
  if (orderedList) {
    return orderedList.text().includes("pub ");
  }
  return true;
}

export function evaluateNoMixedRustTypesOrConstantsInLogic(
  relPath: string,
  source: string,
): ArchitectureViolation[] {
  const normalized = relPath.replaceAll("\\", "/");
  const base = path.posix.basename(normalized);
  if (
    !normalized.endsWith(".rs") ||
    RUST_TYPE_OR_CONST_DEDICATED_FILES.has(base) ||
    normalized.includes("/registry/") ||
    normalized.endsWith("/registry.rs") ||
    normalized.endsWith("/tests.rs") ||
    normalized.endsWith("_tests.rs") ||
    normalized.includes("/tests/")
  ) {
    return [];
  }
  const lineCount = source.split("\n").length;
  if (lineCount <= 350) {
    return [];
  }

  const parsed = parseRustFile(source);
  const pubConsts = findProdNodes(parsed, ["const_item"]).filter(
    (n) =>
      n.parent()?.kind() === "source_file" &&
      n.children().some((c) => c.kind() === "visibility_modifier"),
  );
  const pubStructs = findProdNodes(parsed, ["struct_item"]).filter(
    (n) => n.parent()?.kind() === "source_file" && isPurePublicRustStruct(n),
  );
  const pubEnums = findProdNodes(parsed, ["enum_item"]).filter(
    (n) =>
      n.parent()?.kind() === "source_file" &&
      n.children().some((c) => c.kind() === "visibility_modifier"),
  );
  const pureTypeCount = pubStructs.length + pubEnums.length;

  const violations: ArchitectureViolation[] = [];
  if (pubConsts.length >= 4) {
    violations.push({
      rule: "no-mixed-rust-types-or-constants-in-logic",
      location: `${normalized}:${lineOf(pubConsts[0]!)}`,
      message: `Heavy Rust logic file (${lineCount} lines) defines ${pubConsts.length} \`pub const\` items; move them to a sibling \`constants.rs\` and re-export from \`mod.rs\`.`,
    });
  }
  if (lineCount > 400 && pureTypeCount >= 8) {
    const firstType = [...pubStructs, ...pubEnums].toSorted(
      (a, b) => a.range().start.index - b.range().start.index,
    )[0]!;
    violations.push({
      rule: "no-mixed-rust-types-or-constants-in-logic",
      location: `${normalized}:${lineOf(firstType)}`,
      message: `Heavy Rust logic file (${lineCount} lines) defines ${pureTypeCount} pure public DTO/wire types; move them to a sibling \`types.rs\` and re-export from \`mod.rs\`.`,
    });
  }
  return violations;
}

export function checkNoMixedRustTypesOrConstantsInLogic(repoRoot: string): ArchitectureViolation[] {
  const cratesDir = path.join(repoRoot, "crates");
  if (!existsSync(cratesDir)) return [];
  const violations: ArchitectureViolation[] = [];
  for (const filePath of walkFiles(cratesDir, (p) => p.endsWith(".rs"))) {
    const rel = path.relative(repoRoot, filePath).replaceAll("\\", "/");
    violations.push(
      ...evaluateNoMixedRustTypesOrConstantsInLogic(rel, readFileSync(filePath, "utf8")),
    );
  }
  return violations;
}
