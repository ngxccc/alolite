import { existsSync, readFileSync } from "node:fs";
import path from "node:path";
import { type ArchitectureViolation, walkFiles } from "./shared.ts";

const STRICT_DISPATCH_METHODS = [
  "pinThread",
  "muteThread",
  "hideThread",
  "setHiddenChatPin",
  "resetHiddenChatPin",
  "verifyHiddenChatPin",
  "deleteThread",
  "lookupPhone",
  "setContactAlias",
  "saveAutoreplyRules",
  "startCall",
  "startCallMicTest",
  "stopCallMicTest",
] as const;

export function evaluateCrossFeatureImports(
  filePath: string,
  source: string,
  ownFeature: string,
): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  const lines = stripCommentsPreservingLines(source).split("\n");
  const importRe = /from\s+["']@\/features\/([^/"']+)(?:\/|["'])/;
  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i] ?? "";
    const match = importRe.exec(line);
    if (match && match[1] && match[1] !== ownFeature) {
      violations.push({
        rule: "cross-feature-component-import",
        location: `${filePath}:${i + 1}`,
        message: `feature \`${ownFeature}\` imports \`@/features/${match[1]}\` (\`UI-3\`); move shared UI/domain logic to \`apps/desktop/src/shared/\``,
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
    const callMatch = /\b(dispatchStrict|dispatchToast|dispatch)\(/.exec(rest);
    if (!callMatch || callMatch[1] !== "dispatchStrict") {
      const lineNum = ipcSource.slice(0, idx).split("\n").length;
      violations.push({
        rule: "ipc-strict-dispatch",
        location: `${filePath}:${lineNum}`,
        message: `\`${method}\` must call \`dispatchStrict(\` instead of swallowed \`${callMatch?.[1] ?? "dispatch"}(\` so rollback/error callers receive \`CoreErrorDto\``,
      });
    }
  }
  return violations;
}

/**
 * Extracts IPC wrapper method names from `export const ipc = { ... }` that delegate
 * to swallowed `dispatch(` or `dispatchToast(` rather than rejecting `dispatchStrict(`.
 */
export function extractNonStrictIpcMethods(ipcSource: string): Set<string> {
  const methods = new Set<string>();
  const startMatch = /export\s+const\s+ipc\s*=\s*\{/.exec(ipcSource);
  const body = startMatch ? ipcSource.slice(startMatch.index + startMatch[0].length) : ipcSource;
  const endIdx = body.indexOf("\n};");
  const objectBody = endIdx === -1 ? body : body.slice(0, endIdx);

  const matches: Array<{ name: string; index: number }> = [];
  let braceDepth = 0;
  let parenDepth = 0;
  let bracketDepth = 0;
  let quote: string | null = null;
  let expectingProp = true;

  for (let i = 0; i < objectBody.length; i += 1) {
    const ch = objectBody[i];
    if (quote) {
      if (ch === "\\") {
        i += 1;
      } else if (ch === quote) {
        quote = null;
      }
      continue;
    }
    if (ch === "'" || ch === '"' || ch === "`") {
      quote = ch;
      continue;
    }
    if (ch === "/" && objectBody[i + 1] === "/") {
      const nl = objectBody.indexOf("\n", i);
      if (nl === -1) break;
      i = nl;
      continue;
    }
    if (ch === "/" && objectBody[i + 1] === "*") {
      const close = objectBody.indexOf("*/", i + 2);
      if (close === -1) break;
      i = close + 1;
      continue;
    }

    if (braceDepth === 0 && parenDepth === 0 && bracketDepth === 0) {
      if (ch === ",") {
        expectingProp = true;
        continue;
      }
      if (expectingProp && /[a-zA-Z_$]/.test(ch ?? "")) {
        const propMatch = /^([a-zA-Z0-9_$]+)\s*:/.exec(objectBody.slice(i));
        if (propMatch?.[1]) {
          matches.push({ name: propMatch[1], index: i });
          expectingProp = false;
          i += propMatch[0].length - 1;
          continue;
        }
      }
    }

    if (ch === "{") braceDepth += 1;
    else if (ch === "}") braceDepth = Math.max(0, braceDepth - 1);
    else if (ch === "(") parenDepth += 1;
    else if (ch === ")") parenDepth = Math.max(0, parenDepth - 1);
    else if (ch === "[") bracketDepth += 1;
    else if (ch === "]") bracketDepth = Math.max(0, bracketDepth - 1);
  }

  for (let i = 0; i < matches.length; i += 1) {
    const cur = matches[i];
    if (!cur) continue;
    const next = matches[i + 1];
    const slice = objectBody.slice(cur.index, next ? next.index : objectBody.length);
    const callMatch = /\b(dispatchStrict|dispatchToast|dispatch)\(/.exec(slice);
    if (callMatch && (callMatch[1] === "dispatch" || callMatch[1] === "dispatchToast")) {
      methods.add(cur.name);
    }
  }
  return methods;
}

function findMatchingParen(source: string, openParenIdx: number): number {
  let depth = 0;
  let quote: string | null = null;
  for (let i = openParenIdx; i < source.length; i += 1) {
    const ch = source[i];
    if (quote) {
      if (ch === "\\") {
        i += 1;
      } else if (ch === quote) {
        quote = null;
      }
      continue;
    }
    if (ch === "'" || ch === '"' || ch === "`") {
      quote = ch;
      continue;
    }
    if (ch === "/" && source[i + 1] === "/") {
      const nl = source.indexOf("\n", i);
      if (nl === -1) return -1;
      i = nl;
      continue;
    }
    if (ch === "/" && source[i + 1] === "*") {
      const close = source.indexOf("*/", i + 2);
      if (close === -1) return -1;
      i = close + 1;
      continue;
    }
    if (ch === "(") {
      depth += 1;
    } else if (ch === ")") {
      depth -= 1;
      if (depth === 0) {
        return i;
      }
    }
  }
  return -1;
}

export function evaluateNoDeadIpcCatch(
  filePath: string,
  source: string,
  nonStrictMethods: ReadonlySet<string>,
): ArchitectureViolation[] {
  if (nonStrictMethods.size === 0) {
    return [];
  }
  const violations: ArchitectureViolation[] = [];
  const callRe = /\b([a-zA-Z0-9_]+)\s*\(/g;

  for (const m of source.matchAll(callRe)) {
    const name = m[1];
    const matchIdx = m.index;
    if (!name || matchIdx === undefined || !nonStrictMethods.has(name)) {
      continue;
    }
    // Skip function declarations like `export function foo(`
    const prefix = source.slice(Math.max(0, matchIdx - 24), matchIdx);
    if (/\bfunction\s+$/.test(prefix)) {
      continue;
    }
    const openIdx = matchIdx + m[0].length - 1;
    let cursor = findMatchingParen(source, openIdx);
    if (cursor === -1) {
      continue;
    }

    // Follow chained `.then(...)` / `.finally(...)` calls to detect `.catch(`.
    while (cursor < source.length) {
      const tail = source.slice(cursor + 1);
      const catchMatch = /^\s*\.catch\s*\(/.exec(tail);
      if (catchMatch) {
        const lineNum = source.slice(0, matchIdx).split("\n").length;
        violations.push({
          rule: "no-dead-ipc-catch",
          location: `${filePath}:${lineNum}`,
          message: `\`.catch(\` attached to non-strict IPC wrapper \`${name}\` is dead because \`dispatch(\` swallows errors; route \`${name}\` through \`dispatchStrict(\` in \`ipc.ts\``,
        });
        break;
      }
      const chainMatch = /^\s*\.(?:then|finally)\s*\(/.exec(tail);
      if (!chainMatch) {
        break;
      }
      const nextOpen = cursor + 1 + chainMatch[0].length - 1;
      const nextClose = findMatchingParen(source, nextOpen);
      if (nextClose === -1) {
        break;
      }
      cursor = nextClose;
    }
  }

  return violations;
}

function pascalToSnake(name: string): string {
  return name
    .replace(/([a-z0-9])([A-Z])/g, "$1_$2")
    .replace(/([A-Z]+)([A-Z][a-z])/g, "$1_$2")
    .toLowerCase();
}

function parseRustDeepLinkVariants(rustSource: string): Map<string, string[]> | null {
  const startMatch = /pub\s+enum\s+DeepLinkAction\s*\{/.exec(rustSource);
  if (!startMatch) {
    return null;
  }
  const startIdx = startMatch.index + startMatch[0].length;
  let depth = 1;
  let endIdx = -1;
  for (let i = startIdx; i < rustSource.length; i += 1) {
    const ch = rustSource[i];
    if (ch === "{") depth += 1;
    else if (ch === "}") {
      depth -= 1;
      if (depth === 0) {
        endIdx = i;
        break;
      }
    }
  }
  if (endIdx === -1) {
    return null;
  }
  const body = rustSource.slice(startIdx, endIdx);
  const variants = new Map<string, string[]>();
  const variantRe = /^\s*([A-Z][A-Za-z0-9_]*)\s*(?:\{([\s\S]*?)\})?\s*,/gm;
  for (const m of body.matchAll(variantRe)) {
    const rawName = m[1];
    if (!rawName) continue;
    const fieldsBlock = m[2] ?? "";
    const fields: string[] = [];
    for (const fm of fieldsBlock.matchAll(/([a-zA-Z_][a-zA-Z0-9_]*)\s*:/g)) {
      if (fm[1]) {
        fields.push(fm[1]);
      }
    }
    variants.set(pascalToSnake(rawName), fields.toSorted());
  }
  return variants;
}

function parseTsDeepLinkVariants(tsSource: string): Map<string, string[]> | null {
  const startMatch = /export\s+type\s+DeepLinkAction\s*=/.exec(tsSource);
  if (!startMatch) {
    return null;
  }
  const startIdx = startMatch.index + startMatch[0].length;
  let depth = 0;
  let endIdx = -1;
  for (let i = startIdx; i < tsSource.length; i += 1) {
    const ch = tsSource[i];
    if (ch === "{") depth += 1;
    else if (ch === "}") depth -= 1;
    else if (ch === ";" && depth === 0) {
      endIdx = i;
      break;
    }
  }
  if (endIdx === -1) {
    return null;
  }
  const body = tsSource.slice(startIdx, endIdx);
  const variants = new Map<string, string[]>();
  const memberRe = /\{([^}]*)\}/g;
  for (const m of body.matchAll(memberRe)) {
    const inner = m[1] ?? "";
    const kindMatch = /\bkind\s*:\s*["']([^"']+)["']/.exec(inner);
    if (!kindMatch || !kindMatch[1]) continue;
    const kind = kindMatch[1];
    const fields: string[] = [];
    for (const fm of inner.matchAll(/\b([a-zA-Z_][a-zA-Z0-9_]*)\s*\??\s*:/g)) {
      if (fm[1] && fm[1] !== "kind") {
        fields.push(fm[1]);
      }
    }
    variants.set(kind, fields.toSorted());
  }
  return variants;
}

export function evaluateDeepLinkActionContract(
  rustPath: string,
  rustSource: string,
  tsPath: string,
  tsSource: string,
): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  const rustVariants = parseRustDeepLinkVariants(rustSource);
  if (!rustVariants || rustVariants.size === 0) {
    return [
      {
        rule: "deep-link-action-contract",
        location: rustPath,
        message: "could not parse `pub enum DeepLinkAction` in `deep_link.rs`",
      },
    ];
  }
  const tsVariants = parseTsDeepLinkVariants(tsSource);
  if (!tsVariants || tsVariants.size === 0) {
    return [
      {
        rule: "deep-link-action-contract",
        location: tsPath,
        message: "could not parse `export type DeepLinkAction` in `ipc.ts`",
      },
    ];
  }

  for (const [kind, rustFields] of rustVariants.entries()) {
    const tsFields = tsVariants.get(kind);
    if (!tsFields) {
      violations.push({
        rule: "deep-link-action-contract",
        location: tsPath,
        message: `\`DeepLinkAction\` variant \`${kind}\` from \`${rustPath}\` is missing in \`${tsPath}\``,
      });
      continue;
    }
    if (rustFields.join(",") !== tsFields.join(",")) {
      violations.push({
        rule: "deep-link-action-contract",
        location: tsPath,
        message: `\`DeepLinkAction\` variant \`${kind}\` fields drift: Rust=[${rustFields.join(", ")}] vs TS=[${tsFields.join(", ")}]`,
      });
    }
  }

  for (const kind of tsVariants.keys()) {
    if (!rustVariants.has(kind)) {
      violations.push({
        rule: "deep-link-action-contract",
        location: tsPath,
        message: `\`DeepLinkAction\` variant \`${kind}\` in \`${tsPath}\` does not exist in \`${rustPath}\``,
      });
    }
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

export function checkNoDeadIpcCatch(repoRoot: string): ArchitectureViolation[] {
  const ipcPath = path.join(repoRoot, "apps/desktop/src/shared/api/ipc.ts");
  const srcDir = path.join(repoRoot, "apps/desktop/src");
  if (!existsSync(ipcPath) || !existsSync(srcDir)) {
    return [];
  }
  const nonStrictMethods = extractNonStrictIpcMethods(readFileSync(ipcPath, "utf8"));
  const violations: ArchitectureViolation[] = [];
  for (const filePath of walkFiles(
    srcDir,
    (p) => (p.endsWith(".ts") || p.endsWith(".tsx")) && !/\.(test|spec)\.[^.]+$/i.test(p),
  )) {
    const rel = path.relative(repoRoot, filePath);
    violations.push(
      ...evaluateNoDeadIpcCatch(rel, readFileSync(filePath, "utf8"), nonStrictMethods),
    );
  }
  return violations;
}

export function checkDeepLinkActionContract(repoRoot: string): ArchitectureViolation[] {
  const rustRel = "crates/alolite-desktop/src/deep_link.rs";
  const tsRel = "apps/desktop/src/shared/api/ipc.ts";
  const rustPath = path.join(repoRoot, rustRel);
  const tsPath = path.join(repoRoot, tsRel);
  if (!existsSync(rustPath) || !existsSync(tsPath)) {
    return [];
  }
  return evaluateDeepLinkActionContract(
    rustRel,
    readFileSync(rustPath, "utf8"),
    tsRel,
    readFileSync(tsPath, "utf8"),
  );
}

function stripCommentsPreservingLines(source: string): string {
  let out = "";
  let quote: string | null = null;
  for (let i = 0; i < source.length; i += 1) {
    const ch = source[i] ?? "";
    if (quote) {
      out += ch;
      if (ch === "\\") {
        const next = source[i + 1] ?? "";
        out += next;
        i += 1;
      } else if (ch === quote) {
        quote = null;
      }
      continue;
    }
    if (ch === "'" || ch === '"' || ch === "`") {
      quote = ch;
      out += ch;
      continue;
    }
    if (ch === "/" && source[i + 1] === "/") {
      const nl = source.indexOf("\n", i);
      if (nl === -1) {
        out += " ".repeat(source.length - i);
        break;
      }
      out += " ".repeat(nl - i) + "\n";
      i = nl;
      continue;
    }
    if (ch === "/" && source[i + 1] === "*") {
      const close = source.indexOf("*/", i + 2);
      const end = close === -1 ? source.length : close + 2;
      for (let j = i; j < end; j += 1) {
        out += source[j] === "\n" ? "\n" : " ";
      }
      if (close === -1) break;
      i = close + 1;
      continue;
    }
    out += ch;
  }
  return out;
}

export function evaluateNoCoarseStoreSelector(
  filePath: string,
  source: string,
): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  const stripped = stripCommentsPreservingLines(source);
  const storeCallRe =
    /\b(use(?:Auth|Chat|Contacts|MediaCache|PickerCatalog|Settings|UI|Call)Store)\s*\(/g;

  for (const m of stripped.matchAll(storeCallRe)) {
    const storeName = m[1];
    const matchIdx = m.index;
    if (!storeName || matchIdx === undefined) {
      continue;
    }
    if (matchIdx > 0 && stripped[matchIdx - 1] === ".") {
      continue;
    }
    const openIdx = matchIdx + m[0].length - 1;
    const closeIdx = findMatchingParen(stripped, openIdx);
    if (closeIdx === -1) {
      continue;
    }
    const arg = stripped.slice(openIdx + 1, closeIdx);
    const lineNum = stripped.slice(0, matchIdx).split("\n").length;

    if (arg.trim() === "") {
      violations.push({
        rule: "no-coarse-store-selector",
        location: `${filePath}:${lineNum}`,
        message: `bare \`${storeName}()\` call subscribes to the entire store; pass an atomic selector`,
      });
      continue;
    }

    if (storeName === "useMediaCacheStore" && /\.mediaCache\b(?!\s*(?:\?\.)?\[)/.test(arg)) {
      violations.push({
        rule: "no-coarse-store-selector",
        location: `${filePath}:${lineNum}`,
        message:
          "whole-map `useMediaCacheStore((s) => s.mediaCache)` subscription re-renders on every cached asset; use `useMediaUrl(key)` or index `.mediaCache[key]`",
      });
    }
  }

  return violations;
}

export function checkNoCoarseStoreSelector(repoRoot: string): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  const roots = [
    path.join(repoRoot, "apps/desktop/src/app"),
    path.join(repoRoot, "apps/desktop/src/features"),
    path.join(repoRoot, "apps/desktop/src/shared"),
  ];
  for (const dir of roots) {
    if (!existsSync(dir)) {
      continue;
    }
    for (const filePath of walkFiles(
      dir,
      (p) => (p.endsWith(".ts") || p.endsWith(".tsx")) && !/\.(test|spec)\.[^.]+$/i.test(p),
    )) {
      const rel = path.relative(repoRoot, filePath);
      violations.push(...evaluateNoCoarseStoreSelector(rel, readFileSync(filePath, "utf8")));
    }
  }
  return violations;
}

export function evaluateFrontendLayerInversions(
  filePath: string,
  source: string,
): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  const lines = stripCommentsPreservingLines(source).split("\n");
  const featureImportRe = /from\s+["']@\/features\/([^/"']+)(?:\/|["'])/;
  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i] ?? "";
    const match = featureImportRe.exec(line);
    if (match && match[1]) {
      violations.push({
        rule: "no-layer-inversion",
        location: `${filePath}:${i + 1}`,
        message: `lower layer imports \`@/features/${match[1]}\`; promote shared domain/UI logic to \`apps/desktop/src/shared/\``,
      });
    }
  }
  return violations;
}

export function checkFrontendLayerInversions(repoRoot: string): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  const roots = [
    path.join(repoRoot, "apps/desktop/src/shared"),
    path.join(repoRoot, "apps/desktop/src/stores"),
  ];
  for (const dir of roots) {
    if (!existsSync(dir)) {
      continue;
    }
    for (const filePath of walkFiles(dir, (p) => p.endsWith(".ts") || p.endsWith(".tsx"))) {
      const rel = path.relative(repoRoot, filePath);
      violations.push(...evaluateFrontendLayerInversions(rel, readFileSync(filePath, "utf8")));
    }
  }
  return violations;
}

function normalizeStoreNodeName(filePathOrName: string): string {
  const base = path.basename(filePathOrName);
  return base.replace(/\.tsx?$/, "");
}

export function evaluateStoreImportCycles(
  storeFiles: ReadonlyMap<string, string>,
): ArchitectureViolation[] {
  const graph = new Map<string, string[]>();
  const locationByNode = new Map<string, string>();
  const storeImportRe = /from\s+["'](?:\.\/|@\/stores\/)(use-[a-z0-9-]+)(?:\.tsx?)?["']/g;

  for (const [filePath, source] of storeFiles.entries()) {
    const node = normalizeStoreNodeName(filePath);
    locationByNode.set(node, filePath);
    const stripped = stripCommentsPreservingLines(source);
    const deps = new Set<string>();
    for (const match of stripped.matchAll(storeImportRe)) {
      const target = match[1];
      if (target) {
        deps.add(target);
      }
    }
    graph.set(node, Array.from(deps).toSorted());
  }

  const state = new Map<string, 0 | 1 | 2>();
  const stack: string[] = [];
  const reportedCycles = new Set<string>();
  const violations: ArchitectureViolation[] = [];

  const dfs = (node: string): void => {
    state.set(node, 1);
    stack.push(node);

    for (const next of graph.get(node) ?? []) {
      if (!graph.has(next)) {
        continue;
      }
      const nextState = state.get(next) ?? 0;
      if (nextState === 1) {
        const startIdx = stack.indexOf(next);
        const cycleNodes = stack.slice(startIdx);
        const minNode = [...cycleNodes].toSorted()[0] ?? cycleNodes[0] ?? next;
        const rotIdx = cycleNodes.indexOf(minNode);
        const canonical = [...cycleNodes.slice(rotIdx), ...cycleNodes.slice(0, rotIdx)];
        const signature = canonical.join("->");
        if (!reportedCycles.has(signature)) {
          reportedCycles.add(signature);
          const chain = [...canonical, canonical[0]].join(" -> ");
          violations.push({
            rule: "no-store-import-cycle",
            location: locationByNode.get(minNode) ?? minNode,
            message: `circular store import detected: ${chain}`,
          });
        }
      } else if (nextState === 0) {
        dfs(next);
      }
    }

    stack.pop();
    state.set(node, 2);
  };

  for (const node of Array.from(graph.keys()).toSorted()) {
    if ((state.get(node) ?? 0) === 0) {
      dfs(node);
    }
  }

  return violations;
}

export function checkStoreImportCycles(repoRoot: string): ArchitectureViolation[] {
  const storesDir = path.join(repoRoot, "apps/desktop/src/stores");
  if (!existsSync(storesDir)) {
    return [];
  }
  const storeFiles = new Map<string, string>();
  for (const filePath of walkFiles(
    storesDir,
    (p) => /^use-[a-z0-9-]+\.ts$/.test(path.basename(p)) && !/\.(test|spec)\.ts$/i.test(p),
  )) {
    const rel = path.relative(repoRoot, filePath);
    storeFiles.set(rel, readFileSync(filePath, "utf8"));
  }
  return evaluateStoreImportCycles(storeFiles);
}

const AD_HOC_GROUP_THREAD_LOOKUP_RE = /\.replace\(\s*\/\^group_\/|threadsById\[\s*`group_\$\{/;

export function evaluateGroupThreadIdLookup(
  relPath: string,
  source: string,
): ArchitectureViolation[] {
  const normalized = relPath.replaceAll("\\", "/");
  if (normalized.endsWith("shared/domain/threads.ts") || /\.(test|spec)\.tsx?$/i.test(normalized)) {
    return [];
  }
  const violations: ArchitectureViolation[] = [];
  const lines = source.split(/\r?\n/);
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i] ?? "";
    const trimmed = line.trim();
    if (trimmed.startsWith("//") || trimmed.startsWith("*")) continue;
    if (AD_HOC_GROUP_THREAD_LOOKUP_RE.test(line)) {
      violations.push({
        rule: "group-thread-id-ssot",
        location: `${normalized}:${i + 1}`,
        message:
          "Ad-hoc group thread prefix stripping or `group_${...}` lookup bypasses canonical `g<id>` keys. Use `resolveGroupThread()` from `@/shared/domain/threads`.",
      });
    }
  }
  return violations;
}

export function checkGroupThreadIdLookup(repoRoot: string): ArchitectureViolation[] {
  const srcDir = path.join(repoRoot, "apps/desktop/src");
  if (!existsSync(srcDir)) return [];
  const violations: ArchitectureViolation[] = [];
  for (const filePath of walkFiles(
    srcDir,
    (p) => /\.tsx?$/.test(p) && !/\.(test|spec)\.tsx?$/i.test(p),
  )) {
    const rel = path.relative(repoRoot, filePath);
    violations.push(...evaluateGroupThreadIdLookup(rel, readFileSync(filePath, "utf8")));
  }
  return violations;
}

const SESSION_RESET_EXEMPT_STORES = new Set(["use-auth-store.ts"]);

export function evaluateSessionResetStoreCoverage(
  storeFileNames: readonly string[],
  sessionResetSource: string,
): ArchitectureViolation[] {
  const violations: ArchitectureViolation[] = [];
  for (const fileName of storeFileNames) {
    if (SESSION_RESET_EXEMPT_STORES.has(fileName)) continue;
    const stem = fileName.replace(/\.ts$/, "");
    const importRe = new RegExp(`["']\\./${stem}["']`);
    if (!importRe.test(sessionResetSource)) {
      violations.push({
        rule: "session-reset-store-coverage",
        location: `apps/desktop/src/stores/${fileName}`,
        message: `Store \`${fileName}\` is not wired into \`apps/desktop/src/stores/session-reset.ts\`. Reset all account-scoped state in \`resetAccountSession()\` to prevent cross-account leaks.`,
      });
    }
  }
  return violations;
}

export function checkSessionResetStoreCoverage(repoRoot: string): ArchitectureViolation[] {
  const storesDir = path.join(repoRoot, "apps/desktop/src/stores");
  const resetPath = path.join(storesDir, "session-reset.ts");
  if (!existsSync(storesDir) || !existsSync(resetPath)) return [];
  const storeFiles = walkFiles(
    storesDir,
    (p) => /^use-[a-z0-9-]+\.ts$/.test(path.basename(p)) && !/\.(test|spec)\.ts$/i.test(p),
  ).map((p) => path.basename(p));
  return evaluateSessionResetStoreCoverage(storeFiles, readFileSync(resetPath, "utf8"));
}

const DIRECT_IPC_IMPORT_RE = /\bfrom\s+["']@\/shared\/api\/ipc["']/;

export function evaluateNoDirectIpcInFeatures(
  relPath: string,
  source: string,
): ArchitectureViolation[] {
  const normalized = relPath.replaceAll("\\", "/");
  if (
    !normalized.startsWith("apps/desktop/src/features/") ||
    /\.(test|spec)\.tsx?$/i.test(normalized)
  ) {
    return [];
  }
  const violations: ArchitectureViolation[] = [];
  const lines = source.split(/\r?\n/);
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i] ?? "";
    const trimmed = line.trim();
    if (trimmed.startsWith("//") || trimmed.startsWith("*")) continue;
    if (DIRECT_IPC_IMPORT_RE.test(line)) {
      violations.push({
        rule: "no-direct-ipc-in-features",
        location: `${normalized}:${i + 1}`,
        message:
          "Feature components must not import `@/shared/api/ipc` directly. Import command dispatchers and `formatIpcError` from `@/shared/commands`.",
      });
    }
  }
  return violations;
}

export function checkNoDirectIpcInFeatures(repoRoot: string): ArchitectureViolation[] {
  const featuresDir = path.join(repoRoot, "apps/desktop/src/features");
  if (!existsSync(featuresDir)) return [];
  const violations: ArchitectureViolation[] = [];
  for (const filePath of walkFiles(
    featuresDir,
    (p) => /\.tsx?$/.test(p) && !/\.(test|spec)\.tsx?$/i.test(p),
  )) {
    const rel = path.relative(repoRoot, filePath);
    violations.push(...evaluateNoDirectIpcInFeatures(rel, readFileSync(filePath, "utf8")));
  }
  return violations;
}

const RADIX_IMPORT_RE = /\bfrom\s+["']@radix-ui\//;
const AS_CHILD_PROP_RE = /\basChild(?:=|\s|\/>|>)/;

export function evaluateNoRadixAsChild(relPath: string, source: string): ArchitectureViolation[] {
  const normalized = relPath.replaceAll("\\", "/");
  if (/\.(test|spec)\.tsx?$/i.test(normalized)) return [];
  const violations: ArchitectureViolation[] = [];
  const lines = source.split(/\r?\n/);
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i] ?? "";
    const trimmed = line.trim();
    if (trimmed.startsWith("//") || trimmed.startsWith("*")) continue;
    if (RADIX_IMPORT_RE.test(line)) {
      violations.push({
        rule: "no-radix-as-child",
        location: `${normalized}:${i + 1}`,
        message:
          "Do not import `@radix-ui/*`. Use `@base-ui/react` primitives wrapped in `apps/desktop/src/shared/ui/`.",
      });
    }
    if (AS_CHILD_PROP_RE.test(line)) {
      violations.push({
        rule: "no-radix-as-child",
        location: `${normalized}:${i + 1}`,
        message:
          "Do not use Radix `asChild`. Use Base UI `render={...}` prop on triggers and primitives.",
      });
    }
  }
  return violations;
}

export function checkNoRadixAsChild(repoRoot: string): ArchitectureViolation[] {
  const srcDir = path.join(repoRoot, "apps/desktop/src");
  if (!existsSync(srcDir)) return [];
  const violations: ArchitectureViolation[] = [];
  for (const filePath of walkFiles(
    srcDir,
    (p) => /\.tsx?$/.test(p) && !/\.(test|spec)\.tsx?$/i.test(p),
  )) {
    const rel = path.relative(repoRoot, filePath);
    violations.push(...evaluateNoRadixAsChild(rel, readFileSync(filePath, "utf8")));
  }
  return violations;
}

const JSX_TEXT_SEGMENT_RE = />([^<>{}]+)</g;
const RAW_EMOJI_RE = /[\u{1F300}-\u{1FAFF}\u{2600}-\u{27BF}]/u;

export function evaluateNoRawUiEmojis(relPath: string, source: string): ArchitectureViolation[] {
  const normalized = relPath.replaceAll("\\", "/");
  if (!normalized.endsWith(".tsx") || /\.(test|spec)\.tsx$/i.test(normalized)) {
    return [];
  }
  const violations: ArchitectureViolation[] = [];
  const lines = source.split(/\r?\n/);
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i] ?? "";
    const trimmed = line.trim();
    if (trimmed.startsWith("//") || trimmed.startsWith("*")) continue;
    for (const match of line.matchAll(JSX_TEXT_SEGMENT_RE)) {
      const text = match[1] ?? "";
      if (RAW_EMOJI_RE.test(text)) {
        violations.push({
          rule: "no-raw-ui-emojis",
          location: `${normalized}:${i + 1}`,
          message:
            "Avoid raw keyboard emojis in UI JSX text. Use `lucide-react` icons or local SVG assets instead.",
        });
        break;
      }
    }
  }
  return violations;
}

export function checkNoRawUiEmojis(repoRoot: string): ArchitectureViolation[] {
  const featuresDir = path.join(repoRoot, "apps/desktop/src/features");
  if (!existsSync(featuresDir)) return [];
  const violations: ArchitectureViolation[] = [];
  for (const filePath of walkFiles(
    featuresDir,
    (p) => p.endsWith(".tsx") && !/\.(test|spec)\.tsx$/i.test(p),
  )) {
    const rel = path.relative(repoRoot, filePath);
    violations.push(...evaluateNoRawUiEmojis(rel, readFileSync(filePath, "utf8")));
  }
  return violations;
}

export function evaluateFrontendErrorCodeUsage(
  relPath: string,
  source: string,
): ArchitectureViolation[] {
  const normalized = relPath.replaceAll("\\", "/");
  const lines = source.split(/\r?\n/);
  const violations: ArchitectureViolation[] = [];
  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i] ?? "";
    const trimmed = line.trim();
    if (trimmed.startsWith("//") || trimmed.startsWith("*")) continue;
    if (/server error/i.test(line) && /\.replace\(/.test(line)) {
      violations.push({
        rule: "frontend-error-code-usage",
        location: `${normalized}:${i + 1}`,
        message:
          "Do not regex-strip raw `server error` strings in `ipc.ts`; map structured `CoreErrorCode` via `VI_CORE_ERRORS`.",
      });
    }
  }
  return violations;
}

export function checkFrontendErrorCodeUsage(repoRoot: string): ArchitectureViolation[] {
  const ipcPath = path.join(repoRoot, "apps/desktop/src/shared/api/ipc.ts");
  if (!existsSync(ipcPath)) return [];
  const rel = path.relative(repoRoot, ipcPath).replaceAll("\\", "/");
  return evaluateFrontendErrorCodeUsage(rel, readFileSync(ipcPath, "utf8"));
}

const EXPORTED_TYPE_DECL_RE = /^\s*export\s+(?:interface|type)\s+([A-Z][A-Za-z0-9_]*)\b/;

export function evaluateNoShadowedGeneratedTypes(
  relPath: string,
  source: string,
  generatedTypes: ReadonlySet<string>,
): ArchitectureViolation[] {
  const normalized = relPath.replaceAll("\\", "/");
  if (
    normalized.endsWith("shared/types/ipc.generated.ts") ||
    /\.(test|spec)\.tsx?$/i.test(normalized)
  ) {
    return [];
  }
  const violations: ArchitectureViolation[] = [];
  const lines = source.split(/\r?\n/);
  for (let i = 0; i < lines.length; i += 1) {
    const m = EXPORTED_TYPE_DECL_RE.exec(lines[i] ?? "");
    const name = m?.[1];
    if (name && generatedTypes.has(name)) {
      violations.push({
        rule: "no-shadowed-generated-types",
        location: `${normalized}:${i + 1}`,
        message: `Exported type \`${name}\` shadows generated type in \`apps/desktop/src/shared/types/ipc.generated.ts\`. Import it from \`@/shared/types/ipc.generated\` instead.`,
      });
    }
  }
  return violations;
}

export function checkNoShadowedGeneratedTypes(repoRoot: string): ArchitectureViolation[] {
  const srcDir = path.join(repoRoot, "apps/desktop/src");
  const genPath = path.join(srcDir, "shared/types/ipc.generated.ts");
  if (!existsSync(srcDir) || !existsSync(genPath)) return [];
  const generatedTypes = new Set<string>();
  for (const line of readFileSync(genPath, "utf8").split(/\r?\n/)) {
    const m = EXPORTED_TYPE_DECL_RE.exec(line);
    if (m?.[1]) generatedTypes.add(m[1]);
  }
  const violations: ArchitectureViolation[] = [];
  for (const filePath of walkFiles(
    srcDir,
    (p) => /\.tsx?$/.test(p) && !/\.(test|spec)\.tsx?$/i.test(p),
  )) {
    const rel = path.relative(repoRoot, filePath).replaceAll("\\", "/");
    violations.push(
      ...evaluateNoShadowedGeneratedTypes(rel, readFileSync(filePath, "utf8"), generatedTypes),
    );
  }
  return violations;
}
