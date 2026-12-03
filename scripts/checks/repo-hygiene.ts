import { existsSync, readFileSync } from "node:fs";
import path from "node:path";
import { type ArchitectureViolation, isRecord, walkFiles } from "./shared.ts";

const LIFECYCLE_HOOK_SCRIPTS = ["prepare", "preinstall", "postinstall", "prepublishOnly"] as const;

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
