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
 *   7. `.github` YAML hygiene, cross-platform scripts, `AGENTS.md` doc links
 *   8. Clean-room `re-notes/` compliance & index coverage
 *   9. `AppPaths` injection & zero `set_current_dir` / raw relative storage literals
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
  readonly regex?: RegExp;
  readonly message: string;
}

const REPO_ROOT = path.resolve(import.meta.dir, "..");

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

const STRICT_DISPATCH_METHODS = [
  "pinThread",
  "muteThread",
  "hideThread",
  "saveAutoreplyRules",
  "startCall",
  "startCallMicTest",
] as const;

function walkFiles(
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

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function collectAnyGlobNegations(value: unknown): string[] {
  if (Array.isArray(value)) {
    return value.flatMap(collectAnyGlobNegations);
  }
  if (!isRecord(value)) {
    return [];
  }
  const negations: string[] = [];
  for (const [key, nested] of Object.entries(value)) {
    if (key === "any-glob-to-any-file") {
      const globs = typeof nested === "string" ? [nested] : Array.isArray(nested) ? nested : [];
      for (const glob of globs) {
        if (typeof glob === "string" && glob.trim().startsWith("!")) {
          negations.push(glob);
        }
      }
    } else {
      negations.push(...collectAnyGlobNegations(nested));
    }
  }
  return negations;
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

const LIFECYCLE_HOOK_SCRIPTS = ["prepare", "preinstall", "postinstall", "prepublishOnly"] as const;

export function evaluateGithubYamlHygiene(
  location: string,
  source: string,
): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  let parsed: unknown;
  try {
    parsed = Bun.YAML.parse(source);
  } catch (error) {
    violations.push({
      rule: "github-yaml-hygiene",
      location,
      message: `invalid YAML: ${error instanceof Error ? error.message : String(error)}`,
    });
    return violations;
  }

  const normalizedLoc = location.replaceAll("\\", "/");
  if (
    (normalizedLoc.endsWith("/labeler.yml") ||
      normalizedLoc.endsWith("/labeler.yaml") ||
      normalizedLoc === "labeler.yml" ||
      normalizedLoc === "labeler.yaml") &&
    isRecord(parsed)
  ) {
    for (const [label, rules] of Object.entries(parsed)) {
      for (const glob of collectAnyGlobNegations(rules)) {
        violations.push({
          rule: "github-yaml-hygiene",
          location,
          message: `label "${label}" uses negated glob "${glob}" inside \`any-glob-to-any-file\` (negation matches other files; use \`all-globs-to-any-file\`)`,
        });
      }
    }
  }

  if (normalizedLoc.startsWith(".github/actions/")) {
    const lines = source.split(/\r?\n/);
    for (let i = 0; i < lines.length; i += 1) {
      const line = lines[i] ?? "";
      if (line.trim().startsWith("#")) {
        continue;
      }
      if (line.includes("GITHUB_ENV") && line.includes("$(command -v")) {
        const context = lines.slice(Math.max(0, i - 2), i + 1).join("\n");
        if (!/\bRUNNER_OS\b|runner\.os/.test(context)) {
          violations.push({
            rule: "github-yaml-hygiene",
            location: `${location}:${i + 1}`,
            message:
              "`$(command -v ...)` written to `GITHUB_ENV` without a `RUNNER_OS` guard produces POSIX paths that fail on Windows runners",
          });
        }
      }
    }
  }

  return violations;
}

export function checkGithubYamlHygiene(repoRoot: string): ArchitectureViolation[] {
  const githubDir = path.join(repoRoot, ".github");
  const violations: ArchitectureViolation[] = [];
  for (const filePath of walkFiles(githubDir, (p) => p.endsWith(".yml") || p.endsWith(".yaml"))) {
    const rel = path.relative(repoRoot, filePath);
    violations.push(...evaluateGithubYamlHygiene(rel, readFileSync(filePath, "utf8")));
  }
  return violations;
}

export function evaluateCrossPlatformPackageScripts(
  location: string,
  source: string,
): ArchitectureViolation[] {
  let parsed: unknown;
  try {
    parsed = JSON.parse(source);
  } catch (error) {
    return [
      {
        rule: "cross-platform-package-scripts",
        location,
        message: `invalid JSON: ${error instanceof Error ? error.message : String(error)}`,
      },
    ];
  }
  if (!isRecord(parsed) || !isRecord(parsed.scripts)) {
    return [];
  }
  const violations: ArchitectureViolation[] = [];
  for (const hook of LIFECYCLE_HOOK_SCRIPTS) {
    const cmd = parsed.scripts[hook];
    if (typeof cmd === "string" && /(?:^|\s)\.\/\S*\.sh(?:\s|$|["'])/.test(cmd)) {
      violations.push({
        rule: "cross-platform-package-scripts",
        location,
        message: `lifecycle hook \`scripts.${hook}\` invokes POSIX \`./*.sh\` (${cmd}); use a \`bun scripts/*.ts\` script so \`bun install\` works on Windows`,
      });
    }
  }
  return violations;
}

export function checkCrossPlatformPackageScripts(repoRoot: string): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  for (const rel of ["package.json", "apps/desktop/package.json"]) {
    const pkgPath = path.join(repoRoot, rel);
    if (existsSync(pkgPath)) {
      violations.push(...evaluateCrossPlatformPackageScripts(rel, readFileSync(pkgPath, "utf8")));
    }
  }
  return violations;
}

export function evaluateAgentsDocPointers(
  repoRoot: string,
  location: string,
  source: string,
): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  const pattern = /`((?:docs|re-notes)\/[^`\s]+?\.md)`/g;
  for (const match of source.matchAll(pattern)) {
    const docPath = match[1];
    if (!docPath || /[*{}<>]/.test(docPath)) {
      continue;
    }
    if (!existsSync(path.join(repoRoot, docPath))) {
      violations.push({
        rule: "agents-doc-pointers",
        location,
        message: `referenced doc \`${docPath}\` does not exist on disk`,
      });
    }
  }
  return violations;
}

export function checkAgentsDocPointers(repoRoot: string): ArchitectureViolation[] {
  const agentsPath = path.join(repoRoot, "AGENTS.md");
  if (!existsSync(agentsPath)) {
    return [];
  }
  return evaluateAgentsDocPointers(repoRoot, "AGENTS.md", readFileSync(agentsPath, "utf8"));
}

const RE_NOTES_FORBIDDEN_FENCES = new Set([
  "js",
  "javascript",
  "ts",
  "typescript",
  "c",
  "cpp",
  "c++",
  "wat",
  "powershell",
  "ps1",
]);

const RE_NOTES_CONTENT_RULES: readonly { readonly regex: RegExp; readonly message: string }[] = [
  {
    regex:
      /\b(?:compact-app-pc|login-startup|shared-worker|trust-worker|sync-v2-sub-worker|zd-worker|default-login[^\s`]*|main-startup|trusted_device_protocol_bg|libzproto_(?:backup_)?wasm_bg)[.-][0-9a-f]{8,}\.(?:js|wasm)\b/i,
    message: "proprietary bundle chunk hash is forbidden in public `re-notes/`",
  },
  {
    regex: /@\s*(?:0x[0-9a-f]{5,}|\d{6,})\b|__TEXT,__text/i,
    message:
      "proprietary binary offset or Mach-O section marker is forbidden in public `re-notes/`",
  },
  {
    regex: /\$zelectron|\bsetAppCookie\b|\bstatic decryptResp\b|\bev_[0-9a-f]{8,}\b/i,
    message:
      "verbatim runtime symbol or internal REA evidence ID is forbidden in public `re-notes/`",
  },
  {
    regex: /\bzalo-for-linux\b|\bAIza[0-9A-Za-z_-]{20,}\b|\bZLOG_MODULE_KEY\b/,
    message: "unrelated third-party project/key reference is forbidden in public `re-notes/`",
  },
  {
    regex: /\b[0-9a-f]{64}\b/,
    message:
      "raw 64-hex binary digest or key vector must not live in `re-notes/`; place test vectors in `crates/alolite-core/tests/fixtures/`",
  },
  {
    regex: /\bzpw_(?:sek|enk)\s*[:=]\s*["']?[A-Za-z0-9+/=._-]{20,}/,
    message: "potential live `zpw_sek`/`zpw_enk` secret literal detected",
  },
  {
    regex: /Authorization:\s*Bearer\s+[A-Za-z0-9._-]{20,}/i,
    message: "potential live Bearer token detected",
  },
  {
    regex: /-----BEGIN\s+(?:RSA\s+|EC\s+|OPENSSH\s+)?PRIVATE\s+KEY-----/,
    message: "private PEM key block is forbidden in repository documentation",
  },
  {
    regex:
      /\bzalo-rust\b|`src\/(?:qr|chat|session|crypto|param_cipher|store|gui|tui|media|call)\.rs\b/,
    message:
      "obsolete pre-workspace `zalo-rust`/`src/*.rs` path; update to `crates/alolite-core/...`",
  },
];

const RE_NOTES_VN_DIACRITIC_RE =
  /[àáạảãâầấậẩẫăằắặẳẵèéẹẻẽêềếệểễìíịỉĩòóọỏõôồốộổỗơờớợởỡùúụủũưừứựửữỳýỵỷỹđÀÁẠẢÃÂẦẤẬẨẪĂẰẮẶẲẴÈÉẸẺẼÊỀẾỆỂỄÌÍỊỈĨÒÓỌỎÕÔỒỐỘỔỖƠỜỚỢỞỠÙÚỤỦŨƯỪỨỰỬỮỲÝỴỶỸĐ]/;

const ALLOWED_PLACEHOLDER_PHONES = new Set(["84901234567", "0901234567"]);

export function evaluateReNotesCleanRoom(
  repoRoot: string,
  location: string,
  source: string,
): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  const normalized = location.replaceAll("\\", "/");
  const isReadme = normalized === "re-notes/README.md";
  const isSpec = /^re-notes\/specs\/[a-z0-9-]+\.md$/.test(normalized);
  if (!isReadme && !isSpec) {
    violations.push({
      rule: "re-notes-clean-room",
      location,
      message:
        "public `re-notes/` files must be `re-notes/README.md` or `re-notes/specs/<kebab-name>.md` (keep raw working files in `re-notes/local/`)",
    });
    return violations;
  }

  const lines = source.split(/\r?\n/);
  if (isSpec) {
    const headerLines = lines.filter((line) => line.trim().length > 0).slice(0, 10);
    const headerText = headerLines.join("\n");
    if (!(headerLines[0] ?? "").startsWith("# ")) {
      violations.push({
        rule: "re-notes-clean-room",
        location: `${location}:1`,
        message: "spec must start with a level-1 Markdown heading (`# <Title>`)",
      });
    }
    const requiredHeaderMarkers: readonly [RegExp, string][] = [
      [/^Domain:\s+`?[a-z0-9-]+`?$/m, "missing canonical `Domain: <slug>` header"],
      [
        /^Last verified:\s+\d{4}-\d{2}-\d{2}$/m,
        "missing canonical `Last verified: YYYY-MM-DD` header",
      ],
      [/^Status:\s+.+$/m, "missing canonical `Status:` header"],
      [
        /^Evidence tags:.*\[[OVIU]\]/m,
        "missing `Evidence tags:` with `[O]`/`[V]`/`[I]`/`[U]` tags",
      ],
      [
        /Clean-Room Compliance Notice.*docs\/standards\/compliance-and-ip\.md/,
        "missing `Clean-Room Compliance Notice (`docs/standards/compliance-and-ip.md`)` header",
      ],
    ];
    for (const [markerRe, msg] of requiredHeaderMarkers) {
      if (!markerRe.test(headerText)) {
        violations.push({ rule: "re-notes-clean-room", location, message: msg });
      }
    }
  }

  let inFence = false;
  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i] ?? "";
    const trimmed = line.trim();
    if (trimmed.startsWith("```")) {
      if (!inFence) {
        inFence = true;
        const lang = trimmed.slice(3).trim().split(/\s+/)[0]?.toLowerCase() ?? "";
        if (RE_NOTES_FORBIDDEN_FENCES.has(lang)) {
          violations.push({
            rule: "re-notes-clean-room",
            location: `${location}:${i + 1}`,
            message: `forbidden code fence language \`${lang}\`; document wire schemas or pseudocode instead (\`docs/standards/compliance-and-ip.md\`)`,
          });
        }
      } else {
        inFence = false;
      }
    }

    for (const rule of RE_NOTES_CONTENT_RULES) {
      if (rule.regex.test(line)) {
        violations.push({
          rule: "re-notes-clean-room",
          location: `${location}:${i + 1}`,
          message: rule.message,
        });
      }
    }

    for (const phoneMatch of line.matchAll(/(?<!\d)(?:\+?84|0)[35789]\d{8}(?!\d)/g)) {
      const digits = phoneMatch[0].replace(/\D/g, "");
      if (!ALLOWED_PLACEHOLDER_PHONES.has(digits)) {
        violations.push({
          rule: "re-notes-clean-room",
          location: `${location}:${i + 1}`,
          message: `non-placeholder phone number \`${phoneMatch[0]}\` is forbidden; use synthetic placeholder \`+84901234567\``,
        });
      }
    }

    const proseWithoutLiterals = line.replace(/"[^"]*"/g, "").replace(/`[^`]*`/g, "");
    if (RE_NOTES_VN_DIACRITIC_RE.test(proseWithoutLiterals)) {
      violations.push({
        rule: "re-notes-clean-room",
        location: `${location}:${i + 1}`,
        message:
          "unquoted Vietnamese prose detected; keep `re-notes/` prose in English (quote wire strings explicitly)",
      });
    }

    for (const pathMatch of line.matchAll(
      /`((?:crates|apps|docs|scripts|re-notes)\/[^`\s*{}<>]+)`/g,
    )) {
      const refPath = pathMatch[1];
      if (!refPath || /[*{}<>]/.test(refPath) || refPath.startsWith("re-notes/local/")) {
        continue;
      }
      if (!existsSync(path.join(repoRoot, refPath))) {
        violations.push({
          rule: "re-notes-clean-room",
          location: `${location}:${i + 1}`,
          message: `referenced repo path \`${refPath}\` does not exist on disk`,
        });
      }
    }
  }

  return violations;
}

export function evaluateReNotesIndexCoverage(
  readmeSource: string,
  specRelativePaths: readonly string[],
): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  for (const specRel of specRelativePaths) {
    const normalized = specRel.replaceAll("\\", "/");
    if (!readmeSource.includes(normalized)) {
      violations.push({
        rule: "re-notes-clean-room",
        location: "re-notes/README.md",
        message: `spec \`re-notes/${normalized}\` is missing from the Specification Catalog index`,
      });
    }
  }
  return violations;
}

export function checkReNotesCleanRoom(repoRoot: string): ArchitectureViolation[] {
  const reNotesDir = path.join(repoRoot, "re-notes");
  if (!existsSync(reNotesDir)) {
    return [];
  }
  const violations: ArchitectureViolation[] = [];
  const mdFiles = walkFiles(reNotesDir, (p) => p.endsWith(".md"), new Set(["local"]));
  const specRelativePaths: string[] = [];

  for (const filePath of mdFiles) {
    const rel = path.relative(repoRoot, filePath).replaceAll("\\", "/");
    violations.push(...evaluateReNotesCleanRoom(repoRoot, rel, readFileSync(filePath, "utf8")));
    if (rel.startsWith("re-notes/specs/")) {
      specRelativePaths.push(path.relative(reNotesDir, filePath).replaceAll("\\", "/"));
    }
  }

  const readmePath = path.join(reNotesDir, "README.md");
  if (!existsSync(readmePath)) {
    violations.push({
      rule: "re-notes-clean-room",
      location: "re-notes/README.md",
      message: "missing `re-notes/README.md` specification index",
    });
  } else {
    violations.push(
      ...evaluateReNotesIndexCoverage(readFileSync(readmePath, "utf8"), specRelativePaths),
    );
  }

  return violations;
}

const RAW_RELATIVE_STORAGE_LITERAL_RE =
  /(?:^|[^\w/])(?:r#*)?"(?:session\.json|device\.json|threads_cache\.json|zalo_history\.db|app_settings\.json|autoreply_rules\.json|custom_stickers\.json|qr\.png|crash\.log|call-debug\.log|sync_v2_message\.bin|sync_v2_session\.bin|sync_v2_keys\.json|(?:stickers_cache|accounts|dump)(?:\/[^"]*)?)"#?/;

export function evaluateAppPathsRules(
  relPath: string,
  source: string,
  allowRelativeStorageLiterals: boolean,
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

export function runAllArchitectureChecks(repoRoot: string): ArchitectureViolation[] {
  return [
    ...checkStoreHandleBoundary(repoRoot),
    ...checkProtocolStoragePurity(repoRoot),
    ...checkTauriCommandBlockingReads(repoRoot),
    ...checkAppPathsBoundary(repoRoot),
    ...checkCrossFeatureComponentImports(repoRoot),
    ...checkBunWorkspaceHygiene(repoRoot),
    ...checkIpcStrictDispatchContract(repoRoot),
    ...checkGithubYamlHygiene(repoRoot),
    ...checkCrossPlatformPackageScripts(repoRoot),
    ...checkAgentsDocPointers(repoRoot),
    ...checkReNotesCleanRoom(repoRoot),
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
  console.log("✓ Architecture guardrails passed (11 rules verified).");
}
