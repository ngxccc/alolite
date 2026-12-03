import { existsSync, readFileSync } from "node:fs";
import path from "node:path";
import { type ArchitectureViolation, VN_DIACRITIC_RE, walkFiles } from "./shared.ts";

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
    if (VN_DIACRITIC_RE.test(proseWithoutLiterals)) {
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
