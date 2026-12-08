import { existsSync, readFileSync } from "node:fs";
import path from "node:path";
import {
  type ArchitectureViolation,
  type RustLineRule,
  VN_DIACRITIC_RE,
  stripCfgTestItems,
  walkFiles,
} from "./shared.ts";

const STORE_HANDLE_BYPASS_RULES: readonly RustLineRule[] = [
  "MessageStore::open",
  "db_path_for_account",
  "load_threads_cache",
  "save_threads_cache",
  "load_history_into_threads",
  "persist_thread_snapshot(",
  "persist_account_threads_with_poll_state",
  "persist_resolved_thread_names",
  "commit_mobile_backup_to_store",
  "commit_sync_v2_messages_to_store",
  "commit_phone_sync_to_store",
  "preload_account_history(",
  "oldest_message_id(",
  "alolite_core::storage::",
].map((pattern) => ({
  pattern,
  message: `direct \`${pattern}\` bypasses \`StoreHandle\` (use \`self.store\` / \`StoreHandle\` instead)`,
}));

const DESKTOP_STORAGE_IMPORT_RULES: readonly RustLineRule[] = [
  {
    pattern: "alolite_core::storage",
    regex: /\balolite_core::(?:\{[^;]*\bstorage\b|storage\b)/,
    message:
      "`alolite-desktop` must not import `alolite_core::storage`; route through `CoreEngine`",
  },
  {
    pattern: "storage::",
    regex: /(?<!alolite_core::)\bstorage::/,
    message: "`alolite-desktop` must not call `storage::*` directly; route through `CoreEngine`",
  },
];

const PROTOCOL_PURITY_RULES: readonly RustLineRule[] = [
  {
    pattern: "rusqlite",
    message: "protocol/ must not import `rusqlite` (`INV-5`); move persistence to `storage/`",
  },
  {
    pattern: "crate::storage",
    message: "protocol/ must not depend on `crate::storage` (`INV-5`); compose inside `CoreEngine`",
  },
];

const STORAGE_PURITY_RULES: readonly RustLineRule[] = [
  {
    pattern: "crate::protocol::session",
    message:
      "storage/ must not import `crate::protocol::session` (`INV-5`); keep HTTP/Session in `protocol/`",
  },
  {
    pattern: "reqwest",
    message: "storage/ must not import `reqwest` (`INV-5`); keep network I/O in `protocol/`",
  },
];

const NO_UNPOOLED_STORE_OPEN_RULES: readonly RustLineRule[] = [
  {
    pattern: "MessageStore::open(",
    message:
      "`MessageStore::open(` is banned outside `storage/`; route database access through `SqliteStorePool` / `StoreHandle`",
  },
  {
    pattern: "MessageStore::open_with_keyring(",
    message:
      "`MessageStore::open_with_keyring(` is banned outside `storage/`; route database access through `SqliteStorePool` / `StoreHandle`",
  },
];

const TAURI_COMMAND_BLOCKING_RULES: readonly RustLineRule[] = [
  "load_autoreply_rules",
  "save_autoreply_rules",
  "MessageStore::open",
  "std::fs::",
  "load_or_init_device_identity",
  "load_from_file",
  "AppSettings::load",
  "AppSettings::save",
]
  .map((pattern): RustLineRule => ({
    pattern,
    message: `blocking disk I/O \`${pattern}\` in \`alolite-desktop\` (\`INV-3\`); move into \`CoreEngine\` / \`spawn_blocking\``,
  }))
  .concat([
    {
      pattern: "export_custom_stickers_template",
      regex: /(?<!engine\.)\bexport_custom_stickers_template\b/,
      message:
        "blocking disk I/O `export_custom_stickers_template` in `alolite-desktop` (`INV-3`); move into `CoreEngine` / `spawn_blocking`",
    },
  ]);

const RAW_RELATIVE_STORAGE_LITERAL_RE =
  /(?:^|[^\w/])(?:r#*)?"(?:session\.json|device\.json|threads_cache\.json|zalo_history\.db|app_settings\.json|autoreply_rules\.json|custom_stickers\.json|qr\.png|crash\.log|call-debug\.log|alolite\.log(?:\.1)?|sync_v2_message\.bin|sync_v2_session\.bin|sync_v2_keys\.json|(?:stickers_cache|accounts|dump)(?:\/[^"]*)?)"#?/;

export function evaluateRustLineRules(
  rule: string,
  filePath: string,
  source: string,
  rules: readonly RustLineRule[],
): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  const lines = stripCfgTestItems(source).split("\n");
  for (let i = 0; i < lines.length; i += 1) {
    const trimmed = (lines[i] ?? "").trim();
    if (trimmed.startsWith("//")) {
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

export function evaluateAppPathsRules(
  relPath: string,
  source: string,
  allowRelativeStorageLiterals: boolean,
): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  const lines = stripCfgTestItems(source).split("\n");
  for (let i = 0; i < lines.length; i += 1) {
    const trimmed = (lines[i] ?? "").trim();
    if (trimmed.startsWith("//")) {
      continue;
    }
    if (trimmed.includes("set_current_dir")) {
      violations.push({
        rule: "app-paths-boundary",
        location: `${relPath}:${i + 1}`,
        message:
          "`set_current_dir` is banned; inject `AppPaths` instead of mutating process-global `cwd`",
      });
    }
    if (!allowRelativeStorageLiterals && RAW_RELATIVE_STORAGE_LITERAL_RE.test(trimmed)) {
      violations.push({
        rule: "app-paths-boundary",
        location: `${relPath}:${i + 1}`,
        message:
          "raw relative storage literal is banned outside `common/data_dir.rs`; resolve via `AppPaths`",
      });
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
    violations.push(
      ...evaluateRustLineRules("store-handle-boundary", rel, src, STORE_HANDLE_BYPASS_RULES),
    );
  }
  const mcpBin = path.join(repoRoot, "crates/alolite-core/src/bin/alolite-mcp.rs");
  if (existsSync(mcpBin)) {
    violations.push(
      ...evaluateRustLineRules(
        "store-handle-boundary",
        "crates/alolite-core/src/bin/alolite-mcp.rs",
        readFileSync(mcpBin, "utf8"),
        STORE_HANDLE_BYPASS_RULES,
      ),
    );
  }
  const desktopDir = path.join(repoRoot, "crates/alolite-desktop/src");
  for (const filePath of walkFiles(desktopDir, (p) => p.endsWith(".rs"))) {
    if (path.basename(filePath) === "tests.rs") {
      continue;
    }
    const rel = path.relative(repoRoot, filePath).replaceAll("\\", "/");
    const src = readFileSync(filePath, "utf8");
    const bypassHits = evaluateRustLineRules(
      "store-handle-boundary",
      rel,
      src,
      STORE_HANDLE_BYPASS_RULES,
    );
    const bypassLocations = new Set(bypassHits.map((h) => h.location));
    const importHits = evaluateRustLineRules(
      "store-handle-boundary",
      rel,
      src,
      DESKTOP_STORAGE_IMPORT_RULES,
    ).filter((h) => !bypassLocations.has(h.location));
    const combined = [...bypassHits, ...importHits].toSorted((a, b) => {
      const lineA = Number(a.location.split(":").at(-1) ?? 0);
      const lineB = Number(b.location.split(":").at(-1) ?? 0);
      return lineA - lineB;
    });
    violations.push(...combined);
  }
  return violations;
}

export function checkProtocolStoragePurity(repoRoot: string): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  const protocolDir = path.join(repoRoot, "crates/alolite-core/src/protocol");
  for (const filePath of walkFiles(protocolDir, (p) => p.endsWith(".rs"))) {
    const rel = path.relative(repoRoot, filePath);
    violations.push(
      ...evaluateRustLineRules(
        "protocol-storage-purity",
        rel,
        readFileSync(filePath, "utf8"),
        PROTOCOL_PURITY_RULES,
      ),
    );
  }
  const storageDir = path.join(repoRoot, "crates/alolite-core/src/storage");
  for (const filePath of walkFiles(storageDir, (p) => p.endsWith(".rs"))) {
    const rel = path.relative(repoRoot, filePath);
    violations.push(
      ...evaluateRustLineRules(
        "protocol-storage-purity",
        rel,
        readFileSync(filePath, "utf8"),
        STORAGE_PURITY_RULES,
      ),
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
    violations.push(
      ...evaluateRustLineRules(
        "tauri-command-blocking-read",
        rel,
        readFileSync(filePath, "utf8"),
        TAURI_COMMAND_BLOCKING_RULES,
      ),
    );
  }
  return violations;
}

export function checkAppPathsBoundary(repoRoot: string): ArchitectureViolation[] {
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
      const isDataDir = rel === "crates/alolite-core/src/common/data_dir.rs";
      violations.push(...evaluateAppPathsRules(rel, readFileSync(filePath, "utf8"), isDataDir));
    }
  }
  return violations;
}

export function evaluateCoreAsyncBlockingFs(
  relPath: string,
  source: string,
): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  const lines = stripCfgTestItems(source).split("\n");
  let braceDepth = 0;
  let asyncFnDepth: number | null = null;
  let spawnBlockingDepth: number | null = null;
  let pendingAsyncFn = false;

  for (let i = 0; i < lines.length; i += 1) {
    const trimmed = (lines[i] ?? "").trim();
    if (trimmed.startsWith("//")) {
      continue;
    }
    if (/\basync\s+fn\b/.test(trimmed)) {
      pendingAsyncFn = true;
    }
    const openCount = (trimmed.match(/\{/g) ?? []).length;
    const closeCount = (trimmed.match(/\}/g) ?? []).length;

    if (pendingAsyncFn && openCount > 0 && asyncFnDepth === null) {
      asyncFnDepth = braceDepth + 1;
      pendingAsyncFn = false;
    }
    if (
      asyncFnDepth !== null &&
      spawnBlockingDepth === null &&
      trimmed.includes("spawn_blocking") &&
      openCount > 0
    ) {
      spawnBlockingDepth = braceDepth + 1;
    }

    if (
      asyncFnDepth !== null &&
      spawnBlockingDepth === null &&
      !trimmed.includes("spawn_blocking") &&
      trimmed.includes("std::fs::")
    ) {
      violations.push({
        rule: "core-engine-async-blocking-fs",
        location: `${relPath}:${i + 1}`,
        message:
          "blocking `std::fs::` inside `async fn` in `core/`; move into `tokio::task::spawn_blocking`",
      });
    }

    braceDepth += openCount - closeCount;
    if (spawnBlockingDepth !== null && braceDepth < spawnBlockingDepth) {
      spawnBlockingDepth = null;
    }
    if (asyncFnDepth !== null && braceDepth < asyncFnDepth) {
      asyncFnDepth = null;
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

const TAKE_ONLY_RE = /^[a-zA-Z_][a-zA-Z0-9_.]*\.take\(\)$/;

export function evaluateDropCallSwallowing(
  relPath: string,
  source: string,
): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  const lines = stripCfgTestItems(source).split("\n");

  for (let i = 0; i < lines.length; i += 1) {
    const trimmed = (lines[i] ?? "").trim();
    if (trimmed.startsWith("//")) {
      continue;
    }

    const match = /\bdrop\s*\(/.exec(trimmed);
    if (!match) {
      continue;
    }

    let depth = 0;
    let started = false;
    let inner = "";
    for (let j = i; j < Math.min(lines.length, i + 15); j += 1) {
      const lineText = (lines[j] ?? "").replace(/\/\/.*$/, "");
      const startCol = j === i ? lineText.indexOf("drop") : 0;
      for (let k = Math.max(0, startCol); k < lineText.length; k += 1) {
        const ch = lineText[k];
        if (ch === "(") {
          if (started) {
            inner += ch;
          }
          depth += 1;
          started = true;
        } else if (ch === ")") {
          depth -= 1;
          if (depth === 0) {
            break;
          }
          if (started) {
            inner += ch;
          }
        } else if (started) {
          inner += ch;
        }
      }
      if (started && depth === 0) {
        break;
      }
      if (started) {
        inner += " ";
      }
    }

    const compact = inner.trim().replaceAll(/\s+/g, " ");
    if (!compact || TAKE_ONLY_RE.test(compact)) {
      continue;
    }
    if (compact.includes("(") || compact.includes(".await")) {
      violations.push({
        rule: "no-drop-call-swallow",
        location: `${relPath}:${i + 1}`,
        message:
          'do not use `drop(...)` to swallow a call\'s return value/Result; handle or log the error, or use `#[allow(clippy::let_underscore_must_use, reason = "...")] let _ = ...;` for best-effort cleanup',
      });
    }
  }

  return violations;
}

export function checkNoUnpooledStoreOpen(repoRoot: string): ArchitectureViolation[] {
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
      if (rel.startsWith("crates/alolite-core/src/storage/")) {
        continue;
      }
      violations.push(
        ...evaluateRustLineRules(
          "no-unpooled-store-open",
          rel,
          readFileSync(filePath, "utf8"),
          NO_UNPOOLED_STORE_OPEN_RULES,
        ),
      );
    }
  }
  return violations;
}

export function checkDropCallErrorSwallowing(repoRoot: string): ArchitectureViolation[] {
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
      violations.push(...evaluateDropCallSwallowing(rel, readFileSync(filePath, "utf8")));
    }
  }
  return violations;
}
const NO_DESKTOP_IN_CORE_RULES: readonly RustLineRule[] = [
  {
    pattern: "pub mod desktop_",
    regex: /\bpub(?:\([^)]*\))?\s+mod\s+desktop_\w*/,
    message:
      "`alolite-core` must not declare `pub mod desktop_*` (`ADR-0004`); keep desktop UI state in `crates/alolite-desktop/src/state/`",
  },
];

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
    violations.push(
      ...evaluateRustLineRules(
        "no-desktop-in-core",
        rel,
        readFileSync(filePath, "utf8"),
        NO_DESKTOP_IN_CORE_RULES,
      ),
    );
  }
  return violations;
}

const EVENT_SINK_DIRECT_WINDOW_RE =
  /\.(?:is_focused|is_visible|is_minimized)\s*\(\)|\.(?:set_text|set_checked)\s*\(/;

export function evaluateEventSinkNoDirectWindowQueries(
  relPath: string,
  source: string,
): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  const lines = stripCfgTestItems(source).split("\n");
  let braceDepth = 0;
  let coreEventSinkImplDepth: number | null = null;
  let pendingCoreEventSinkImpl = false;
  let sinkFnDepth: number | null = null;
  let pendingSinkFn = false;

  for (let i = 0; i < lines.length; i += 1) {
    const trimmed = (lines[i] ?? "").trim();
    if (trimmed.startsWith("//")) {
      continue;
    }

    if (/\bimpl\b[^{]*\bCoreEventSink\b/.test(trimmed)) {
      pendingCoreEventSinkImpl = true;
    }
    if (
      /\bfn\s+handle_core_event\b/.test(trimmed) ||
      (coreEventSinkImplDepth !== null && /\bfn\s+emit\b/.test(trimmed))
    ) {
      pendingSinkFn = true;
    }

    const openCount = (trimmed.match(/\{/g) ?? []).length;
    const closeCount = (trimmed.match(/\}/g) ?? []).length;

    if (pendingCoreEventSinkImpl && openCount > 0 && coreEventSinkImplDepth === null) {
      coreEventSinkImplDepth = braceDepth + 1;
      pendingCoreEventSinkImpl = false;
    }
    if (pendingSinkFn && openCount > 0 && sinkFnDepth === null) {
      sinkFnDepth = braceDepth + 1;
      pendingSinkFn = false;
    }

    if (sinkFnDepth !== null && EVENT_SINK_DIRECT_WINDOW_RE.test(trimmed)) {
      violations.push({
        rule: "event-sink-no-direct-window-queries",
        location: `${relPath}:${i + 1}`,
        message:
          "direct window/menu call (`.is_focused()`, `.is_visible()`, `.is_minimized()`, `.set_text(`, `.set_checked(`) inside `handle_core_event` / `CoreEventSink::emit` blocks `CoreEngine` threads; offload onto a background worker",
      });
    }

    braceDepth += openCount - closeCount;
    if (sinkFnDepth !== null && braceDepth < sinkFnDepth) {
      sinkFnDepth = null;
    }
    if (coreEventSinkImplDepth !== null && braceDepth < coreEventSinkImplDepth) {
      coreEventSinkImplDepth = null;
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

const HARDCODED_ZALO_URL_RE = /https?:\/\/[^"\s']*\b(?:zalo\.me|zaloapp\.com)\b/i;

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
  const prodOnly = stripCfgTestItems(source);
  const violations: ArchitectureViolation[] = [];
  const lines = prodOnly.split(/\r?\n/);
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i] ?? "";
    const trimmed = line.trim();
    if (trimmed.startsWith("//")) continue;
    const codePart = line.replace(/\s\/\/.*$/, "");
    if (HARDCODED_ZALO_URL_RE.test(codePart)) {
      violations.push({
        rule: "zalo-hosts-in-endpoints-only",
        location: `${normalized}:${i + 1}`,
        message:
          "Hardcoded Zalo URL outside `crates/alolite-core/src/protocol/endpoints.rs`. Centralize all Zalo hosts in `protocol/endpoints.rs`.",
      });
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

export function evaluateTypedTauriCommandErrors(
  relPath: string,
  source: string,
): ArchitectureViolation[] {
  const normalized = relPath.replaceAll("\\", "/");
  const lines = stripCfgTestItems(source).split(/\r?\n/);
  const violations: ArchitectureViolation[] = [];
  let inTauriCmd = false;
  let sigBuffer = "";
  let sigStartLine = 0;

  for (let i = 0; i < lines.length; i += 1) {
    const trimmed = (lines[i] ?? "").trim();
    if (trimmed.startsWith("//")) continue;
    if (/^#\[\s*tauri::command\b/.test(trimmed)) {
      inTauriCmd = true;
      sigBuffer = "";
      sigStartLine = i + 1;
      continue;
    }
    if (inTauriCmd) {
      sigBuffer += ` ${trimmed}`;
      if (trimmed.includes("{")) {
        const beforeBrace = sigBuffer.split("{")[0] ?? "";
        if (/->\s*Result<[\s\S]*,\s*String\s*>\s*$/.test(beforeBrace.trim())) {
          const fnName = /\bfn\s+([a-zA-Z0-9_]+)/.exec(beforeBrace)?.[1] ?? "<unknown>";
          violations.push({
            rule: "typed-tauri-command-errors",
            location: `${normalized}:${sigStartLine}`,
            message: `#[tauri::command] \`${fnName}\` returns \`Result<_, String>\`; return \`Result<_, CoreErrorDto>\` instead.`,
          });
        }
        inTauriCmd = false;
        sigBuffer = "";
      }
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

const VN_CLASSIFY_RE =
  /\.contains\(\s*"[^"]*(?:lỗi|thất bại|chưa đăng nhập|không hợp lệ|không tìm thấy|quá nhiều|mạng|kết nối|tài khoản business|đang gửi yêu cầu|chờ xác nhận|từ chối|hết hạn|mật khẩu|thành công|giải mã|không thể)[^"]*"\s*\)/i;

export function evaluateNoStringErrorClassification(
  relPath: string,
  source: string,
): ArchitectureViolation[] {
  const normalized = relPath.replaceAll("\\", "/");
  if (normalized.endsWith("/tests.rs") || normalized.endsWith("_tests.rs")) {
    return [];
  }
  const lines = stripCfgTestItems(source).split(/\r?\n/);
  const violations: ArchitectureViolation[] = [];
  for (let i = 0; i < lines.length; i += 1) {
    const trimmed = (lines[i] ?? "").trim();
    if (trimmed.startsWith("//")) continue;
    const codePart = trimmed.replace(/\s\/\/.*$/, "");
    if (VN_CLASSIFY_RE.test(codePart)) {
      violations.push({
        rule: "no-string-error-classification",
        location: `${normalized}:${i + 1}`,
        message:
          "Do not classify errors or sync stages via Vietnamese substring `.contains(...)`; use `TypedCoreError`, `CoreErrorCode`, or explicit stage enums.",
      });
    }
  }
  return violations;
}

export function checkNoStringErrorClassification(repoRoot: string): ArchitectureViolation[] {
  const dirs = [
    path.join(repoRoot, "crates/alolite-core/src/common"),
    path.join(repoRoot, "crates/alolite-core/src/core"),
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

const ERROR_CTOR_START_RE =
  /(?:\b(?:anyhow::)?(?:bail|anyhow)!\s*\(|\.(?:with_)?context\s*\(|\b(?:CoreErrorDto|TypedCoreError)::[a-z_]+\s*\(|\bErr\s*\()/;
const ERR_PATTERN_RE = /(?:\b(?:if|while)\s+let\s+Err\s*\(|\bErr\s*\(.*(?:=>|\bif\b))/;

// Zero-tolerance cap for Vietnamese literals inside backend error constructors.
// All legacy call sites have been migrated to TypedCoreError / CoreErrorReason / English diagnostics.
export const VIETNAMESE_ERROR_CONSTRUCTOR_RATCHET_MAX = 0;

export function evaluateVietnameseInErrorConstructors(
  relPath: string,
  source: string,
): ArchitectureViolation[] {
  const normalized = relPath.replaceAll("\\", "/");
  if (normalized.endsWith("/tests.rs") || normalized.endsWith("_tests.rs")) {
    return [];
  }
  const lines = stripCfgTestItems(source).split(/\r?\n/);
  const violations: ArchitectureViolation[] = [];
  for (let i = 0; i < lines.length; i += 1) {
    const trimmed = (lines[i] ?? "").trim();
    if (trimmed.startsWith("//")) continue;
    const codePart = trimmed.replace(/\s\/\/.*$/, "");
    const match = ERROR_CTOR_START_RE.exec(codePart);
    if (!match) continue;
    if (match[0].startsWith("Err") && ERR_PATTERN_RE.test(codePart)) continue;
    const tail = codePart.slice(match.index);
    const parts = [tail];
    if (!tail.includes(";") && !tail.endsWith("}")) {
      for (let k = 1; k <= 6 && i + k < lines.length; k += 1) {
        const next = (lines[i + k] ?? "").trim().replace(/\s\/\/.*$/, "");
        if (next === "}" || next.startsWith("}")) break;
        parts.push(next);
        if (next.includes(";")) break;
      }
    }
    const windowText = parts.join(" ");
    const quoted = [...windowText.matchAll(/"([^"\\]*(?:\\.[^"\\]*)*)"/g)].map((m) => m[1] ?? "");
    const vnLiteral = quoted.find((q) => VN_DIACRITIC_RE.test(q));
    if (vnLiteral) {
      violations.push({
        rule: "no-vietnamese-in-error-constructors",
        location: `${normalized}:${i + 1}`,
        message: `Backend error constructor embeds Vietnamese prose ("${vnLiteral.slice(0, 60)}"); use TypedCoreError / CoreErrorCode and map UI copy in frontend i18n.`,
      });
    }
  }
  return violations;
}

export function checkNoVietnameseInErrorConstructors(repoRoot: string): ArchitectureViolation[] {
  const targets = [
    path.join(repoRoot, "crates/alolite-core/src/common/error.rs"),
    path.join(repoRoot, "crates/alolite-core/src/protocol"),
    path.join(repoRoot, "crates/alolite-core/src/core"),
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
  const normalized = relPath.replaceAll("\\", "/");
  const lines = stripCfgTestItems(source).split(/\r?\n/);
  const violations: ArchitectureViolation[] = [];
  for (let i = 0; i < lines.length; i += 1) {
    const trimmed = (lines[i] ?? "").trim();
    if (trimmed.startsWith("//")) continue;
    const codePart = trimmed.replace(/\s\/\/.*$/, "");
    if (/\bCoreErrorDto::from_error\b/.test(codePart)) {
      violations.push({
        rule: "no-from-error-in-dispatch",
        location: `${normalized}:${i + 1}`,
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
