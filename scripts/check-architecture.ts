#!/usr/bin/env bun
/**
 * Deterministic, rerunnable polyglot architecture guardrail check for `alolite`.
 *
 * Enforces:
 *   1. `StoreHandle` boundary (`INV-3`, `INV-6`)
 *   2. `protocol/` vs `storage/` purity (`INV-5`, `ADR-0002`)
 *   3. Tauri command non-blocking reads (`INV-3`)
 *   4. Acyclic feature-UI imports (`UI-3`)
 *   5. Bun single-lockfile & devDependency deduplication (`ADR-0009`)
 *   6. Strict `IpcClient` dispatch contract (`ADR-0010`, `UI-4`)
 */
import { existsSync, readdirSync, readFileSync } from "node:fs";
import path from "node:path";

export interface ArchitectureViolation {
  readonly rule: string;
  readonly location: string;
  readonly message: string;
}

export interface RustLineRule {
  readonly pattern: string;
  readonly message: string;
}

const REPO_ROOT = path.resolve(import.meta.dir, "..");

const STORE_HANDLE_BYPASS_RULES: readonly RustLineRule[] = [
  "MessageStore::open",
  "db_path_for_account",
  "load_threads_cache",
  "save_threads_cache",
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

const TAURI_COMMAND_BLOCKING_RULES: readonly RustLineRule[] = [
  "load_autoreply_rules",
  "MessageStore::open",
  "std::fs::read_to_string",
  "std::fs::read(",
].map((pattern) => ({
  pattern,
  message: `blocking read \`${pattern}\` on Tauri command thread (\`INV-3\`); read cached state on \`CoreEngine\` or offload to \`spawn_blocking\``,
}));

const STRICT_DISPATCH_METHODS = [
  "pinThread",
  "muteThread",
  "hideThread",
  "saveAutoreplyRules",
  "startCall",
  "startCallMicTest",
] as const;

function walkFiles(dir: string, predicate: (filePath: string) => boolean): string[] {
  if (!existsSync(dir)) {
    return [];
  }
  const results: string[] = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const fullPath = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      results.push(...walkFiles(fullPath, predicate));
    } else if (entry.isFile() && predicate(fullPath)) {
      results.push(fullPath);
    }
  }
  return results.toSorted();
}

export function evaluateRustLineRules(
  rule: string,
  filePath: string,
  source: string,
  rules: readonly RustLineRule[],
): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  const lines = source.split("\n");
  for (let i = 0; i < lines.length; i += 1) {
    const trimmed = (lines[i] ?? "").trim();
    if (trimmed.startsWith("//")) {
      continue;
    }
    if (trimmed.startsWith("#[cfg(test)]")) {
      break;
    }
    for (const r of rules) {
      if (trimmed.includes(r.pattern)) {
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

export function evaluateCrossFeatureImports(
  filePath: string,
  source: string,
  ownFeature: string,
): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  const lines = source.split("\n");
  const importRe = /from\s+["']@\/features\/([^/"']+)\/components\//;
  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i] ?? "";
    const match = importRe.exec(line);
    if (match && match[1] && match[1] !== ownFeature) {
      violations.push({
        rule: "cross-feature-component-import",
        location: `${filePath}:${i + 1}`,
        message: `feature \`${ownFeature}\` imports \`@/features/${match[1]}/components/\` (\`UI-3\`); move shared UI/helpers to \`apps/desktop/src/shared/\``,
      });
    }
  }
  return violations;
}

export function evaluateWorkspaceManifests(
  rootPkgJson: string,
  desktopPkgJson: string,
  hasDesktopLockfile: boolean,
): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  if (hasDesktopLockfile) {
    violations.push({
      rule: "bun-workspace-hygiene",
      location: "apps/desktop/bun.lock",
      message: "delete `apps/desktop/bun.lock`; use the single root `bun.lock` (`ADR-0009`)",
    });
  }
  const rootPkg = JSON.parse(rootPkgJson) as { devDependencies?: Record<string, string> };
  const desktopPkg = JSON.parse(desktopPkgJson) as { devDependencies?: Record<string, string> };
  const rootDev = rootPkg.devDependencies ?? {};
  const desktopDev = desktopPkg.devDependencies ?? {};
  for (const dep of Object.keys(desktopDev).toSorted()) {
    if (Object.hasOwn(rootDev, dep)) {
      violations.push({
        rule: "bun-workspace-hygiene",
        location: "apps/desktop/package.json",
        message: `duplicate devDependency \`${dep}\` is already declared in root \`package.json\` (\`ADR-0009\`)`,
      });
    }
  }
  return violations;
}

export function evaluateIpcStrictDispatch(
  filePath: string,
  ipcSource: string,
): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  for (const method of STRICT_DISPATCH_METHODS) {
    const idx = ipcSource.indexOf(`${method}:`);
    if (idx === -1) {
      violations.push({
        rule: "ipc-strict-dispatch",
        location: filePath,
        message: `expected method \`${method}\` not found in \`ipc.ts\``,
      });
      continue;
    }
    const rest = ipcSource.slice(idx);
    const callMatch = /\b(dispatchStrict|dispatch)\(/.exec(rest);
    if (!callMatch || callMatch[1] !== "dispatchStrict") {
      const lineNum = ipcSource.slice(0, idx).split("\n").length;
      violations.push({
        rule: "ipc-strict-dispatch",
        location: `${filePath}:${lineNum}`,
        message: `\`${method}\` must call \`dispatchStrict(\` instead of swallowed \`dispatch(\` so rollback/error callers receive \`CoreErrorDto\``,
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
    if (base === "store_handle.rs" || base === "tests.rs") {
      continue;
    }
    const rel = path.relative(repoRoot, filePath);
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
  const commandsPath = path.join(repoRoot, "crates/alolite-desktop/src/commands.rs");
  if (!existsSync(commandsPath)) {
    return [];
  }
  return evaluateRustLineRules(
    "tauri-command-blocking-read",
    "crates/alolite-desktop/src/commands.rs",
    readFileSync(commandsPath, "utf8"),
    TAURI_COMMAND_BLOCKING_RULES,
  );
}

export function checkCrossFeatureComponentImports(repoRoot: string): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  const featuresDir = path.join(repoRoot, "apps/desktop/src/features");
  for (const filePath of walkFiles(
    featuresDir,
    (p) => (p.endsWith(".ts") || p.endsWith(".tsx")) && !/\.(test|spec)\.[^.]+$/i.test(p),
  )) {
    const rel = path.relative(repoRoot, filePath);
    const relFromFeatures = path.relative(featuresDir, filePath);
    const ownFeature = relFromFeatures.split(path.sep)[0] ?? "";
    if (!ownFeature) {
      continue;
    }
    violations.push(
      ...evaluateCrossFeatureImports(rel, readFileSync(filePath, "utf8"), ownFeature),
    );
  }
  return violations;
}

export function checkBunWorkspaceHygiene(repoRoot: string): ArchitectureViolation[] {
  const rootPkgPath = path.join(repoRoot, "package.json");
  const desktopPkgPath = path.join(repoRoot, "apps/desktop/package.json");
  if (!existsSync(rootPkgPath) || !existsSync(desktopPkgPath)) {
    return [];
  }
  const hasDesktopLockfile =
    existsSync(path.join(repoRoot, "apps/desktop/bun.lock")) ||
    existsSync(path.join(repoRoot, "apps/desktop/bun.lockb"));
  return evaluateWorkspaceManifests(
    readFileSync(rootPkgPath, "utf8"),
    readFileSync(desktopPkgPath, "utf8"),
    hasDesktopLockfile,
  );
}

export function checkIpcStrictDispatchContract(repoRoot: string): ArchitectureViolation[] {
  const ipcPath = path.join(repoRoot, "apps/desktop/src/shared/api/ipc.ts");
  if (!existsSync(ipcPath)) {
    return [];
  }
  return evaluateIpcStrictDispatch(
    "apps/desktop/src/shared/api/ipc.ts",
    readFileSync(ipcPath, "utf8"),
  );
}

export function runAllArchitectureChecks(repoRoot: string): ArchitectureViolation[] {
  return [
    ...checkStoreHandleBoundary(repoRoot),
    ...checkProtocolStoragePurity(repoRoot),
    ...checkTauriCommandBlockingReads(repoRoot),
    ...checkCrossFeatureComponentImports(repoRoot),
    ...checkBunWorkspaceHygiene(repoRoot),
    ...checkIpcStrictDispatchContract(repoRoot),
  ];
}

if (import.meta.main) {
  const violations = runAllArchitectureChecks(REPO_ROOT);
  if (violations.length > 0) {
    console.error(`❌ Architecture guardrails failed (${violations.length} violation(s)):`);
    for (const v of violations) {
      console.error(`  [${v.rule}] ${v.location}: ${v.message}`);
    }
    process.exit(1);
  }
  console.log("✓ Architecture guardrails passed (6 rules verified).");
}
