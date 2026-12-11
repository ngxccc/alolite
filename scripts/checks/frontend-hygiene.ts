import { existsSync, readFileSync } from "node:fs";
import path from "node:path";
import ts from "typescript";
import { parseRustFile } from "./rust-ast.ts";
import { type ArchitectureViolation, walkFiles } from "./shared.ts";
import {
  getModuleSpecifiers,
  getPropertyNameText,
  isExportedNode,
  lineOf,
  parseTsSource,
  walkTsAst,
} from "./ts-ast.ts";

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
  "forwardMessage",
  "deleteForMe",
  "deleteMessage",
  "downloadFile",
  "startCall",
  "startCallMicTest",
  "stopCallMicTest",
  "setCallDevices",
  "setCallAudioConfig",
] as const;

const FEATURE_SPECIFIER_RE = /^@\/features\/([^/]+)(?:\/|$)/;

export function evaluateCrossFeatureImports(
  filePath: string,
  source: string,
  ownFeature: string,
): ArchitectureViolation[] {
  const sf = parseTsSource(filePath, source);
  const violations: ArchitectureViolation[] = [];
  for (const { specifier, line } of getModuleSpecifiers(sf)) {
    const match = FEATURE_SPECIFIER_RE.exec(specifier);
    if (match?.[1] && match[1] !== ownFeature) {
      violations.push({
        rule: "cross-feature-component-import",
        location: `${filePath}:${line}`,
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

function findNamedObjectLiteral(
  sf: ts.SourceFile,
  varName: string,
): ts.ObjectLiteralExpression | null {
  let found: ts.ObjectLiteralExpression | null = null;
  walkTsAst(sf, (node) => {
    if (
      ts.isVariableDeclaration(node) &&
      ts.isIdentifier(node.name) &&
      node.name.text === varName &&
      node.initializer
    ) {
      let init: ts.Expression = node.initializer;
      while (
        ts.isAsExpression(init) ||
        ts.isSatisfiesExpression(init) ||
        ts.isParenthesizedExpression(init)
      ) {
        init = init.expression;
      }
      if (ts.isObjectLiteralExpression(init)) {
        found = init;
        return false;
      }
    }
  });
  return found;
}

function findFirstDispatchCall(
  node: ts.Node,
): "dispatchStrict" | "dispatchToast" | "dispatch" | null {
  let found: "dispatchStrict" | "dispatchToast" | "dispatch" | null = null;
  walkTsAst(node, (child) => {
    if (found) return false;
    if (ts.isCallExpression(child) && ts.isIdentifier(child.expression)) {
      const name = child.expression.text;
      if (name === "dispatchStrict" || name === "dispatchToast" || name === "dispatch") {
        found = name;
        return false;
      }
    }
  });
  return found;
}

function parseObjectMembersWithFragmentFallback(
  filePath: string,
  source: string,
  preferIpcBinding: boolean,
): {
  sf: ts.SourceFile;
  lineOffset: number;
  members: Map<string, { node: ts.ObjectLiteralElementLike; body: ts.Node }>;
} {
  const extract = (sf: ts.SourceFile, obj: ts.ObjectLiteralExpression) => {
    const map = new Map<string, { node: ts.ObjectLiteralElementLike; body: ts.Node }>();
    for (const prop of obj.properties) {
      if (ts.isPropertyAssignment(prop)) {
        const name = getPropertyNameText(prop.name);
        if (name) {
          map.set(name, { node: prop, body: prop.initializer });
        }
      } else if (ts.isMethodDeclaration(prop)) {
        const name = getPropertyNameText(prop.name);
        if (name && prop.body) {
          map.set(name, { node: prop, body: prop.body });
        }
      }
    }
    return map;
  };

  const sf = parseTsSource(filePath, source);
  const ipcObj = preferIpcBinding ? findNamedObjectLiteral(sf, "ipc") : null;
  if (ipcObj) {
    const members = extract(sf, ipcObj);
    if (members.size > 0) {
      return { sf, lineOffset: 0, members };
    }
  }

  const wrappedSf = parseTsSource(filePath, `const __fragment = {\n${source}\n};`);
  const wrappedObj = findNamedObjectLiteral(wrappedSf, "__fragment");
  if (wrappedObj) {
    return { sf: wrappedSf, lineOffset: -1, members: extract(wrappedSf, wrappedObj) };
  }
  return { sf, lineOffset: 0, members: new Map() };
}

export function evaluateIpcStrictDispatch(
  filePath: string,
  ipcSource: string,
): ArchitectureViolation[] {
  const { sf, lineOffset, members } = parseObjectMembersWithFragmentFallback(
    filePath,
    ipcSource,
    true,
  );
  const violations: ArchitectureViolation[] = [];
  for (const method of STRICT_DISPATCH_METHODS) {
    const entry = members.get(method);
    if (!entry) {
      violations.push({
        rule: "ipc-strict-dispatch",
        location: filePath,
        message: `expected method \`${method}\` not found in \`ipc.ts\``,
      });
      continue;
    }
    const callKind = findFirstDispatchCall(entry.body);
    if (callKind !== "dispatchStrict") {
      violations.push({
        rule: "ipc-strict-dispatch",
        location: `${filePath}:${lineOf(sf, entry.node) + lineOffset}`,
        message: `\`${method}\` must call \`dispatchStrict(\` instead of swallowed \`${callKind ?? "dispatch"}(\` so rollback/error callers receive \`CoreErrorDto\``,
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
  const { members } = parseObjectMembersWithFragmentFallback("ipc.ts", ipcSource, true);
  const methods = new Set<string>();
  for (const [name, entry] of members.entries()) {
    const callKind = findFirstDispatchCall(entry.body);
    if (callKind === "dispatch" || callKind === "dispatchToast") {
      methods.add(name);
    }
  }
  return methods;
}

function getCalleeMethodName(expr: ts.Expression): string | null {
  if (ts.isIdentifier(expr)) {
    return expr.text;
  }
  if (ts.isPropertyAccessExpression(expr)) {
    return expr.name.text;
  }
  return null;
}

function unwrapPromiseChainRootCall(expr: ts.Expression): ts.CallExpression | null {
  let current: ts.Expression = expr;
  while (ts.isParenthesizedExpression(current)) {
    current = current.expression;
  }
  while (
    ts.isCallExpression(current) &&
    ts.isPropertyAccessExpression(current.expression) &&
    (current.expression.name.text === "then" || current.expression.name.text === "finally")
  ) {
    current = current.expression.expression;
    while (ts.isParenthesizedExpression(current)) {
      current = current.expression;
    }
  }
  return ts.isCallExpression(current) ? current : null;
}

export function evaluateNoDeadIpcCatch(
  filePath: string,
  source: string,
  nonStrictMethods: ReadonlySet<string>,
): ArchitectureViolation[] {
  if (nonStrictMethods.size === 0) {
    return [];
  }
  const sf = parseTsSource(filePath, source);
  const violations: ArchitectureViolation[] = [];

  walkTsAst(sf, (node) => {
    // 1. Detect `.catch(...)` attached directly or via `.then()`/`.finally()` to a non-strict IPC call.
    if (
      ts.isCallExpression(node) &&
      ts.isPropertyAccessExpression(node.expression) &&
      node.expression.name.text === "catch"
    ) {
      const rootCall = unwrapPromiseChainRootCall(node.expression.expression);
      if (rootCall) {
        const name = getCalleeMethodName(rootCall.expression);
        if (name && nonStrictMethods.has(name)) {
          violations.push({
            rule: "no-dead-ipc-catch",
            location: `${filePath}:${lineOf(sf, rootCall)}`,
            message: `\`.catch(\` attached to non-strict IPC wrapper \`${name}\` is dead because \`dispatch(\` swallows errors; route \`${name}\` through \`dispatchStrict(\` in \`ipc.ts\``,
          });
        }
      }
    }

    // 2. Detect `try { await nonStrict(...); } catch { ... }` where all awaited expressions are non-strict IPC calls.
    if (ts.isTryStatement(node) && node.catchClause) {
      const awaitedCalls: Array<{ name: string | null; node: ts.AwaitExpression }> = [];
      walkTsAst(node.tryBlock, (inner) => {
        if (
          inner !== node.tryBlock &&
          (ts.isFunctionLike(inner) || (ts.isTryStatement(inner) && Boolean(inner.catchClause)))
        ) {
          return false;
        }
        if (ts.isAwaitExpression(inner)) {
          const rootCall = unwrapPromiseChainRootCall(inner.expression);
          const name = rootCall ? getCalleeMethodName(rootCall.expression) : null;
          awaitedCalls.push({ name, node: inner });
        }
      });
      if (
        awaitedCalls.length > 0 &&
        awaitedCalls.every((entry) => entry.name !== null && nonStrictMethods.has(entry.name))
      ) {
        const first = awaitedCalls[0];
        if (first && first.name) {
          violations.push({
            rule: "no-dead-ipc-catch",
            location: `${filePath}:${lineOf(sf, first.node)}`,
            message: `\`try/catch\` around non-strict IPC wrapper \`${first.name}\` is dead because \`dispatch(\` swallows errors; route \`${first.name}\` through \`dispatchStrict(\` in \`ipc.ts\``,
          });
        }
      }
    }
  });

  return violations;
}

function pascalToSnake(name: string): string {
  return name
    .replace(/([a-z0-9])([A-Z])/g, "$1_$2")
    .replace(/([A-Z]+)([A-Z][a-z])/g, "$1_$2")
    .toLowerCase();
}

function parseRustDeepLinkVariants(rustSource: string): Map<string, string[]> | null {
  const parsed = parseRustFile(rustSource);
  const enumNode = parsed.root.findAll({ rule: { kind: "enum_item" } }).find((node) => {
    const name = node.field("name")?.text();
    const isPub = node
      .children()
      .some((c) => c.kind() === "visibility_modifier" && c.text().startsWith("pub"));
    return name === "DeepLinkAction" && isPub;
  });
  if (!enumNode) {
    return null;
  }
  const body = enumNode.field("body");
  if (!body) {
    return null;
  }
  const variants = new Map<string, string[]>();
  for (const variant of body.children()) {
    if (variant.kind() !== "enum_variant") continue;
    const rawName = variant.field("name")?.text();
    if (!rawName) continue;
    const fields: string[] = [];
    const variantBody = variant.field("body");
    if (variantBody) {
      for (const fieldNode of variantBody.children()) {
        if (fieldNode.kind() !== "field_declaration") continue;
        const fieldName = fieldNode.field("name")?.text();
        if (fieldName) {
          fields.push(fieldName);
        }
      }
    }
    variants.set(pascalToSnake(rawName), fields.toSorted());
  }
  return variants;
}

function parseTsDeepLinkVariants(tsSource: string): Map<string, string[]> | null {
  const sf = parseTsSource("ipc.ts", tsSource);
  let targetDecl: ts.TypeAliasDeclaration | null = null;
  for (const stmt of sf.statements) {
    if (
      ts.isTypeAliasDeclaration(stmt) &&
      isExportedNode(stmt) &&
      stmt.name.text === "DeepLinkAction"
    ) {
      targetDecl = stmt;
      break;
    }
  }
  if (!targetDecl) {
    return null;
  }

  const members: ts.TypeNode[] = ts.isUnionTypeNode(targetDecl.type)
    ? [...targetDecl.type.types]
    : [targetDecl.type];

  const variants = new Map<string, string[]>();
  for (const member of members) {
    if (!ts.isTypeLiteralNode(member)) continue;
    let kind: string | null = null;
    const fields: string[] = [];
    for (const prop of member.members) {
      if (!ts.isPropertySignature(prop)) continue;
      const propName = getPropertyNameText(prop.name);
      if (!propName) continue;
      if (propName === "kind") {
        if (prop.type && ts.isLiteralTypeNode(prop.type) && ts.isStringLiteral(prop.type.literal)) {
          kind = prop.type.literal.text;
        }
      } else {
        fields.push(propName);
      }
    }
    if (kind) {
      variants.set(kind, fields.toSorted());
    }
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
  const tsRel = "apps/desktop/src/shared/api/ipc.types.ts";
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

const STORE_HOOK_NAMES = new Set([
  "useAuthStore",
  "useChatStore",
  "useContactsStore",
  "useMediaCacheStore",
  "usePickerCatalogStore",
  "useSettingsStore",
  "useUIStore",
  "useCallStore",
]);

export function evaluateNoCoarseStoreSelector(
  filePath: string,
  source: string,
): ArchitectureViolation[] {
  const sf = parseTsSource(filePath, source);
  const violations: ArchitectureViolation[] = [];

  walkTsAst(sf, (node) => {
    if (!ts.isCallExpression(node) || !ts.isIdentifier(node.expression)) {
      return;
    }
    const storeName = node.expression.text;
    if (!STORE_HOOK_NAMES.has(storeName)) {
      return;
    }
    const lineNum = lineOf(sf, node);
    if (node.arguments.length === 0) {
      violations.push({
        rule: "no-coarse-store-selector",
        location: `${filePath}:${lineNum}`,
        message: `bare \`${storeName}()\` call subscribes to the entire store; pass an atomic selector`,
      });
      return;
    }
    if (storeName === "useMediaCacheStore") {
      const selectorArg = node.arguments[0];
      if (!selectorArg) return;
      let hasWholeMediaCacheAccess = false;
      walkTsAst(selectorArg, (inner) => {
        if (hasWholeMediaCacheAccess) return false;
        if (ts.isPropertyAccessExpression(inner) && inner.name.text === "mediaCache") {
          let current: ts.Node = inner;
          let parent: ts.Node | undefined = inner.parent;
          while (
            parent &&
            (ts.isParenthesizedExpression(parent) || ts.isNonNullExpression(parent))
          ) {
            current = parent;
            parent = parent.parent;
          }
          const isIndexed =
            Boolean(parent) &&
            ts.isElementAccessExpression(parent) &&
            parent.expression === current;
          if (!isIndexed) {
            hasWholeMediaCacheAccess = true;
            return false;
          }
        }
      });
      if (hasWholeMediaCacheAccess) {
        violations.push({
          rule: "no-coarse-store-selector",
          location: `${filePath}:${lineNum}`,
          message:
            "whole-map `useMediaCacheStore((s) => s.mediaCache)` subscription re-renders on every cached asset; use `useMediaUrl(key)` or index `.mediaCache[key]`",
        });
      }
    }
  });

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
  const sf = parseTsSource(filePath, source);
  const violations: ArchitectureViolation[] = [];
  for (const { specifier, line } of getModuleSpecifiers(sf)) {
    const match = FEATURE_SPECIFIER_RE.exec(specifier);
    if (match?.[1]) {
      violations.push({
        rule: "no-layer-inversion",
        location: `${filePath}:${line}`,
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

const STORE_SPECIFIER_RE = /^(?:\.\/|@\/stores\/)(use-[a-z0-9-]+)(?:\.tsx?)?$/;

export function evaluateStoreImportCycles(
  storeFiles: ReadonlyMap<string, string>,
): ArchitectureViolation[] {
  const graph = new Map<string, string[]>();
  const locationByNode = new Map<string, string>();

  for (const [filePath, source] of storeFiles.entries()) {
    const node = normalizeStoreNodeName(filePath);
    locationByNode.set(node, filePath);
    const sf = parseTsSource(filePath, source);
    const deps = new Set<string>();
    for (const { specifier } of getModuleSpecifiers(sf)) {
      const match = STORE_SPECIFIER_RE.exec(specifier);
      if (match?.[1]) {
        deps.add(match[1]);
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

export function evaluateGroupThreadIdLookup(
  relPath: string,
  source: string,
): ArchitectureViolation[] {
  const normalized = relPath.replaceAll("\\", "/");
  if (
    normalized.endsWith("shared/domain/threads.ts") ||
    normalized.includes("shared/domain/threads/") ||
    /\.(test|spec)\.tsx?$/i.test(normalized)
  ) {
    return [];
  }
  const sf = parseTsSource(normalized, source);
  const violations: ArchitectureViolation[] = [];

  walkTsAst(sf, (node) => {
    // 1. `.replace(/^group_/, ...)`
    if (
      ts.isCallExpression(node) &&
      ts.isPropertyAccessExpression(node.expression) &&
      node.expression.name.text === "replace" &&
      node.arguments.length >= 1
    ) {
      const firstArg = node.arguments[0];
      if (
        firstArg &&
        ts.isRegularExpressionLiteral(firstArg) &&
        firstArg.text.startsWith("/^group_/")
      ) {
        violations.push({
          rule: "group-thread-id-ssot",
          location: `${normalized}:${lineOf(sf, node)}`,
          message:
            "Ad-hoc group thread prefix stripping or `group_${...}` lookup bypasses canonical `g<id>` keys. Use `resolveGroupThread()` from `@/shared/domain/threads`.",
        });
      }
      return;
    }

    // 2. `threadsById[`group_${...}`]`
    if (ts.isElementAccessExpression(node)) {
      const targetName = getCalleeMethodName(node.expression);
      if (
        targetName === "threadsById" &&
        ts.isTemplateExpression(node.argumentExpression) &&
        node.argumentExpression.head.text === "group_"
      ) {
        violations.push({
          rule: "group-thread-id-ssot",
          location: `${normalized}:${lineOf(sf, node)}`,
          message:
            "Ad-hoc group thread prefix stripping or `group_${...}` lookup bypasses canonical `g<id>` keys. Use `resolveGroupThread()` from `@/shared/domain/threads`.",
        });
      }
    }
  });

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
  const sf = parseTsSource("session-reset.ts", sessionResetSource);
  const importedSpecifiers = new Set(
    getModuleSpecifiers(sf).map(({ specifier }) => specifier.replace(/\.tsx?$/, "")),
  );
  const violations: ArchitectureViolation[] = [];
  for (const fileName of storeFileNames) {
    if (SESSION_RESET_EXEMPT_STORES.has(fileName)) continue;
    const stem = fileName.replace(/\.ts$/, "");
    if (!importedSpecifiers.has(`./${stem}`) && !importedSpecifiers.has(`@/stores/${stem}`)) {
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
  const sf = parseTsSource(normalized, source);
  const violations: ArchitectureViolation[] = [];
  for (const stmt of sf.statements) {
    if (!ts.isImportDeclaration(stmt) || !ts.isStringLiteral(stmt.moduleSpecifier)) {
      continue;
    }
    const specifier = stmt.moduleSpecifier.text;
    const line = sf.getLineAndCharacterOfPosition(stmt.getStart(sf)).line + 1;
    if (specifier === "@tauri-apps/api/core") {
      violations.push({
        rule: "no-direct-ipc-in-features",
        location: `${normalized}:${line}`,
        message:
          "Feature components must not import `@tauri-apps/api/core` directly. Use `getIpcClient()` from `@/shared/api/ipc`.",
      });
      continue;
    }
    if (specifier === "@/shared/api/ipc" && stmt.importClause?.namedBindings) {
      const nb = stmt.importClause.namedBindings;
      if (ts.isNamedImports(nb)) {
        for (const el of nb.elements) {
          const orig = el.propertyName ? el.propertyName.text : el.name.text;
          if (!el.isTypeOnly && !stmt.importClause.isTypeOnly && orig === "ipc") {
            violations.push({
              rule: "no-direct-ipc-in-features",
              location: `${normalized}:${line}`,
              message:
                "Feature components must not import the raw `ipc` singleton directly. Use `getIpcClient()` from `@/shared/api/ipc` so tests can inject mocks.",
            });
          }
        }
      }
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

export function evaluateNoRadixAsChild(relPath: string, source: string): ArchitectureViolation[] {
  const normalized = relPath.replaceAll("\\", "/");
  if (/\.(test|spec)\.tsx?$/i.test(normalized)) return [];
  const sf = parseTsSource(normalized, source);
  const violations: ArchitectureViolation[] = [];

  for (const { specifier, line } of getModuleSpecifiers(sf)) {
    if (specifier.startsWith("@radix-ui/")) {
      violations.push({
        rule: "no-radix-as-child",
        location: `${normalized}:${line}`,
        message:
          "Do not import `@radix-ui/*`. Use `@base-ui/react` primitives wrapped in `apps/desktop/src/shared/ui/`.",
      });
    }
  }

  walkTsAst(sf, (node) => {
    if (ts.isJsxAttribute(node) && ts.isIdentifier(node.name) && node.name.text === "asChild") {
      violations.push({
        rule: "no-radix-as-child",
        location: `${normalized}:${lineOf(sf, node)}`,
        message:
          "Do not use Radix `asChild`. Use Base UI `render={...}` prop on triggers and primitives.",
      });
    }
  });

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

const RAW_EMOJI_RE = /[\u{1F300}-\u{1FAFF}\u{2600}-\u{27BF}]/u;

export function evaluateNoRawUiEmojis(relPath: string, source: string): ArchitectureViolation[] {
  const normalized = relPath.replaceAll("\\", "/");
  if (!normalized.endsWith(".tsx") || /\.(test|spec)\.tsx$/i.test(normalized)) {
    return [];
  }
  const sf = parseTsSource(normalized, source);
  const violations: ArchitectureViolation[] = [];
  const reportedLines = new Set<number>();

  walkTsAst(sf, (node) => {
    if (ts.isJsxText(node) && !node.containsOnlyTriviaWhiteSpaces && RAW_EMOJI_RE.test(node.text)) {
      const lineNum = lineOf(sf, node);
      if (!reportedLines.has(lineNum)) {
        reportedLines.add(lineNum);
        violations.push({
          rule: "no-raw-ui-emojis",
          location: `${normalized}:${lineNum}`,
          message:
            "Avoid raw keyboard emojis in UI JSX text. Use `lucide-react` icons or local SVG assets instead.",
        });
      }
    }
  });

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
  const sf = parseTsSource(normalized, source);
  const violations: ArchitectureViolation[] = [];

  walkTsAst(sf, (node) => {
    if (
      ts.isCallExpression(node) &&
      ts.isPropertyAccessExpression(node.expression) &&
      node.expression.name.text === "replace" &&
      node.arguments.length >= 1
    ) {
      const firstArg = node.arguments[0];
      const matchesServerError =
        firstArg &&
        ((ts.isRegularExpressionLiteral(firstArg) && /server error/i.test(firstArg.text)) ||
          (ts.isStringLiteral(firstArg) && /server error/i.test(firstArg.text)));
      if (matchesServerError) {
        violations.push({
          rule: "frontend-error-code-usage",
          location: `${normalized}:${lineOf(sf, node)}`,
          message:
            "Do not regex-strip raw `server error` strings in `ipc.ts`; map structured `CoreErrorCode` via `VI_CORE_ERRORS`.",
        });
      }
    }
  });

  return violations;
}

export function checkFrontendErrorCodeUsage(repoRoot: string): ArchitectureViolation[] {
  const ipcPath = path.join(repoRoot, "apps/desktop/src/shared/api/ipc.ts");
  if (!existsSync(ipcPath)) return [];
  const rel = path.relative(repoRoot, ipcPath).replaceAll("\\", "/");
  return evaluateFrontendErrorCodeUsage(rel, readFileSync(ipcPath, "utf8"));
}

function collectExportedTypeNames(filePath: string, source: string): Set<string> {
  const sf = parseTsSource(filePath, source);
  const names = new Set<string>();
  for (const stmt of sf.statements) {
    if (
      (ts.isInterfaceDeclaration(stmt) || ts.isTypeAliasDeclaration(stmt)) &&
      isExportedNode(stmt)
    ) {
      names.add(stmt.name.text);
    }
  }
  return names;
}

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
  const sf = parseTsSource(normalized, source);
  const violations: ArchitectureViolation[] = [];
  for (const stmt of sf.statements) {
    if (
      (ts.isInterfaceDeclaration(stmt) || ts.isTypeAliasDeclaration(stmt)) &&
      isExportedNode(stmt)
    ) {
      const name = stmt.name.text;
      if (generatedTypes.has(name)) {
        violations.push({
          rule: "no-shadowed-generated-types",
          location: `${normalized}:${lineOf(sf, stmt)}`,
          message: `Exported type \`${name}\` shadows generated type in \`apps/desktop/src/shared/types/ipc.generated.ts\`. Import it from \`@/shared/types/ipc.generated\` instead.`,
        });
      }
    }
  }
  return violations;
}

export function checkNoShadowedGeneratedTypes(repoRoot: string): ArchitectureViolation[] {
  const srcDir = path.join(repoRoot, "apps/desktop/src");
  const genPath = path.join(srcDir, "shared/types/ipc.generated.ts");
  if (!existsSync(srcDir) || !existsSync(genPath)) return [];
  const generatedTypes = collectExportedTypeNames(
    "apps/desktop/src/shared/types/ipc.generated.ts",
    readFileSync(genPath, "utf8"),
  );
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

const BULK_THREAD_ACTIONS = new Set([
  "hydrateBootstrap",
  "setThreads",
  "mergeThreadsUpdate",
  "applyThreadSettings",
]);

export function evaluateNoImmerBulkThreadUpdate(
  relPath: string,
  source: string,
): ArchitectureViolation[] {
  const normalized = relPath.replaceAll("\\", "/");
  if (!normalized.endsWith("stores/use-chat-store.ts")) return [];

  const scan = (
    sf: ts.SourceFile,
    lineOffset: number,
  ): { foundAction: boolean; violations: ArchitectureViolation[] } => {
    let foundAction = false;
    const violations: ArchitectureViolation[] = [];
    walkTsAst(sf, (node) => {
      let actionName: string | null = null;
      let body: ts.Node | null = null;
      if (ts.isPropertyAssignment(node)) {
        const name = getPropertyNameText(node.name);
        if (name && BULK_THREAD_ACTIONS.has(name)) {
          actionName = name;
          body = node.initializer;
        }
      } else if (ts.isMethodDeclaration(node)) {
        const name = getPropertyNameText(node.name);
        if (name && BULK_THREAD_ACTIONS.has(name) && node.body) {
          actionName = name;
          body = node.body;
        }
      }
      if (!actionName || !body) {
        return;
      }
      foundAction = true;
      const currentAction = actionName;
      walkTsAst(body, (inner) => {
        if (
          ts.isCallExpression(inner) &&
          ts.isIdentifier(inner.expression) &&
          inner.expression.text === "set" &&
          inner.arguments.length >= 1
        ) {
          const firstArg = inner.arguments[0];
          if (firstArg && (ts.isArrowFunction(firstArg) || ts.isFunctionExpression(firstArg))) {
            violations.push({
              rule: "no-immer-bulk-thread-update",
              location: `${normalized}:${lineOf(sf, inner) + lineOffset}`,
              message: `\`${currentAction}\` must call plain \`set({ ... })\` to bypass Immer draft traversal on bulk \`threads\` / \`threadsById\` updates (\`UI-3\`).`,
            });
          }
        }
      });
      return false;
    });
    return { foundAction, violations };
  };

  const direct = scan(parseTsSource(normalized, source), 0);
  if (direct.foundAction) {
    return direct.violations;
  }
  return scan(parseTsSource(normalized, `const __fragment = {\n${source}\n};`), -1).violations;
}

export function checkNoImmerBulkThreadUpdate(repoRoot: string): ArchitectureViolation[] {
  const filePath = path.join(repoRoot, "apps/desktop/src/stores/use-chat-store.ts");
  if (!existsSync(filePath)) return [];
  const rel = path.relative(repoRoot, filePath);
  return evaluateNoImmerBulkThreadUpdate(rel, readFileSync(filePath, "utf8"));
}

const ANIMATE_BOUNCE_RE = /\banimate-bounce\b/;

export function evaluateNoHandrolledTypingDots(
  relPath: string,
  source: string,
): ArchitectureViolation[] {
  const normalized = relPath.replaceAll("\\", "/");
  if (!normalized.endsWith(".tsx") || /\.(test|spec)\.tsx$/i.test(normalized)) {
    return [];
  }
  const sf = parseTsSource(normalized, source);
  const violations: ArchitectureViolation[] = [];
  const reportedLines = new Set<number>();

  walkTsAst(sf, (node) => {
    if (
      (ts.isStringLiteral(node) ||
        ts.isNoSubstitutionTemplateLiteral(node) ||
        ts.isTemplateHead(node) ||
        ts.isTemplateMiddle(node) ||
        ts.isTemplateTail(node)) &&
      ANIMATE_BOUNCE_RE.test(node.text)
    ) {
      const lineNum = lineOf(sf, node);
      if (!reportedLines.has(lineNum)) {
        reportedLines.add(lineNum);
        violations.push({
          rule: "no-handrolled-typing-dots",
          location: `${normalized}:${lineNum}`,
          message:
            "Do not hand-roll `animate-bounce` dot markup in `features/`; compose `<TypingDots />` from `@/shared/ui/chat/chat-bubble` (`UI-2`).",
        });
      }
    }
  });

  return violations;
}

export function checkNoHandrolledTypingDots(repoRoot: string): ArchitectureViolation[] {
  const featuresDir = path.join(repoRoot, "apps/desktop/src/features");
  if (!existsSync(featuresDir)) return [];
  const violations: ArchitectureViolation[] = [];
  for (const filePath of walkFiles(
    featuresDir,
    (p) => p.endsWith(".tsx") && !/\.(test|spec)\.tsx$/i.test(p),
  )) {
    const rel = path.relative(repoRoot, filePath);
    violations.push(...evaluateNoHandrolledTypingDots(rel, readFileSync(filePath, "utf8")));
  }
  return violations;
}

export function evaluateNoDuplicateSharedUtils(
  relPath: string,
  source: string,
): ArchitectureViolation[] {
  const normalized = relPath.replaceAll("\\", "/");
  if (!/\.(ts|tsx)$/.test(normalized) || /\.(test|spec)\.(ts|tsx)$/i.test(normalized)) {
    return [];
  }
  const sf = parseTsSource(normalized, source);
  const violations: ArchitectureViolation[] = [];

  walkTsAst(sf, (node) => {
    if (normalized !== "apps/desktop/src/shared/utils/text.ts") {
      if (
        ts.isCallExpression(node) &&
        ts.isPropertyAccessExpression(node.expression) &&
        node.expression.name.text === "normalize" &&
        node.arguments.length === 1 &&
        ts.isStringLiteral(node.arguments[0]) &&
        node.arguments[0].text === "NFD"
      ) {
        violations.push({
          rule: "no-handrolled-vietnamese-folding",
          location: `${normalized}:${lineOf(sf, node)}`,
          message:
            'Do not hand-roll `.normalize("NFD")` diacritic folding; import `foldVnSearch` or `matchesVnQuery` from `@/shared/utils/text`.',
        });
      }
      if (
        (ts.isFunctionDeclaration(node) && node.name?.text === "stripVietnameseDiacritics") ||
        (ts.isVariableDeclaration(node) &&
          ts.isIdentifier(node.name) &&
          (node.name.text === "DIACRITIC_MAP" || node.name.text === "stripVietnameseDiacritics"))
      ) {
        violations.push({
          rule: "no-handrolled-vietnamese-folding",
          location: `${normalized}:${lineOf(sf, node)}`,
          message:
            "Do not re-implement Vietnamese diacritic helpers; import `foldVnSearch` or `matchesVnQuery` from `@/shared/utils/text`.",
        });
      }
    }

    if (normalized !== "apps/desktop/src/shared/lib/zoom.ts") {
      if (
        (ts.isFunctionDeclaration(node) && node.name?.text === "clampZoom") ||
        (ts.isVariableDeclaration(node) &&
          ts.isIdentifier(node.name) &&
          node.name.text === "clampZoom")
      ) {
        violations.push({
          rule: "no-duplicate-clamp-zoom",
          location: `${normalized}:${lineOf(sf, node)}`,
          message: "Do not re-implement `clampZoom`; import `clampZoom` from `@/shared/lib/zoom`.",
        });
      }
    }
  });

  return violations;
}

export function checkNoDuplicateSharedUtils(repoRoot: string): ArchitectureViolation[] {
  const srcDir = path.join(repoRoot, "apps/desktop/src");
  if (!existsSync(srcDir)) return [];
  const violations: ArchitectureViolation[] = [];
  for (const filePath of walkFiles(
    srcDir,
    (p) => /\.(ts|tsx)$/.test(p) && !/\.(test|spec)\.(ts|tsx)$/i.test(p),
  )) {
    const rel = path.relative(repoRoot, filePath).replaceAll("\\", "/");
    violations.push(...evaluateNoDuplicateSharedUtils(rel, readFileSync(filePath, "utf8")));
  }
  return violations;
}

export function evaluateNoMixedTypesOrConstantsInLogic(
  relPath: string,
  source: string,
): ArchitectureViolation[] {
  const normalized = relPath.replaceAll("\\", "/");
  if (
    !normalized.endsWith(".ts") ||
    /\.(test|spec)\.ts$/i.test(normalized) ||
    /(^|\/)(types|constants)\.ts$/.test(normalized) ||
    /\.(types|constants|generated)\.ts$/.test(normalized) ||
    /\/(types|constants)\//.test(normalized) ||
    normalized.startsWith("apps/desktop/src/shared/i18n/")
  ) {
    return [];
  }
  const sf = parseTsSource(normalized, source);
  const violations: ArchitectureViolation[] = [];

  for (const stmt of sf.statements) {
    const flags = ts.getCombinedModifierFlags(stmt as ts.Declaration);
    if ((flags & ts.ModifierFlags.Export) === 0) continue;

    if (ts.isInterfaceDeclaration(stmt) || ts.isTypeAliasDeclaration(stmt)) {
      violations.push({
        rule: "no-mixed-types-or-constants-in-logic",
        location: `${normalized}:${lineOf(sf, stmt)}`,
        message: `Move exported type \`${stmt.name.text}\` into a dedicated \`*.types.ts\` or \`types.ts\` file.`,
      });
    } else if (ts.isVariableStatement(stmt)) {
      for (const decl of stmt.declarationList.declarations) {
        if (ts.isIdentifier(decl.name) && /^[A-Z][A-Z0-9_]+$/.test(decl.name.text)) {
          violations.push({
            rule: "no-mixed-types-or-constants-in-logic",
            location: `${normalized}:${lineOf(sf, stmt)}`,
            message: `Move exported constant \`${decl.name.text}\` into a dedicated \`*.constants.ts\` or \`constants.ts\` file.`,
          });
        }
      }
    }
  }

  return violations;
}

export function checkNoMixedTypesOrConstantsInLogic(repoRoot: string): ArchitectureViolation[] {
  const srcDir = path.join(repoRoot, "apps/desktop/src");
  if (!existsSync(srcDir)) return [];
  const violations: ArchitectureViolation[] = [];
  for (const filePath of walkFiles(
    srcDir,
    (p) => p.endsWith(".ts") && !/\.(test|spec)\.ts$/i.test(p),
  )) {
    const rel = path.relative(repoRoot, filePath).replaceAll("\\", "/");
    if (
      rel.startsWith("apps/desktop/src/shared/") ||
      rel.startsWith("apps/desktop/src/stores/") ||
      /^apps\/desktop\/src\/features\/[^/]+\/utils\//.test(rel) ||
      rel === "apps/desktop/src/features/settings/account-privacy.ts"
    ) {
      violations.push(
        ...evaluateNoMixedTypesOrConstantsInLogic(rel, readFileSync(filePath, "utf8")),
      );
    }
  }
  return violations;
}
