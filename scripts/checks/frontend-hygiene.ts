import { existsSync, readFileSync } from "node:fs";
import path from "node:path";
import { type ArchitectureViolation, walkFiles } from "./shared.ts";

const STRICT_DISPATCH_METHODS = [
  "pinThread",
  "muteThread",
  "hideThread",
  "saveAutoreplyRules",
  "startCall",
  "startCallMicTest",
] as const;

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
