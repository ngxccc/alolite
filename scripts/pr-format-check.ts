#!/usr/bin/env bun
import { readFileSync } from "node:fs";

export const REQUIRED_SECTIONS = ["Summary", "Context", "Evidence", "Checklist"] as const;
export const MAX_TITLE_LENGTH = 72;

const ALLOWED_TYPES = [
  "feat",
  "fix",
  "perf",
  "refactor",
  "docs",
  "test",
  "task",
  "ci",
  "chore",
  "build",
  "style",
  "core",
  "security",
] as const;

const EXEMPT_AUTHORS = new Set(["dependabot[bot]", "renovate[bot]", "github-actions[bot]"]);

const CONVENTIONAL_TITLE_RE = new RegExp(
  `^(?:${ALLOWED_TYPES.join("|")})(?:\\([a-z0-9._/,-]+\\))?!?: \\S`,
);

const CONTEXT_REF_RE = /(?:resolves|closes|fixes|relates to)\s*:?\s*#\d+/i;
const CONTEXT_EMPTY_REF_RE = /(?:resolves|closes|fixes|relates to)\s*:\s*#\s*$/i;
const CONTEXT_NONE_RE = /^(?:[-*]\s*)?none\b/i;
const CHECKBOX_CHECKED_RE = /^\s*[-*]\s+\[[xX]\]\s+\S/;
const CHECKBOX_UNCHECKED_RE = /^\s*[-*]\s+\[\s\]/;

export interface PrFormatInput {
  title: string;
  body: string;
  author?: string;
  headRef?: string;
}

export interface PrFormatResult {
  ok: boolean;
  exempt: boolean;
  exemptReason?: string;
  errors: string[];
}

function stripHtmlComments(text: string): string {
  const chunks: string[] = [];
  let cursor = 0;
  while (cursor < text.length) {
    const start = text.indexOf("<!--", cursor);
    if (start === -1) {
      chunks.push(text.slice(cursor));
      break;
    }
    chunks.push(text.slice(cursor, start));
    const end = text.indexOf("-->", start + 4);
    if (end === -1) {
      break;
    }
    cursor = end + 3;
  }
  return chunks.join("");
}

function parseH2Sections(body: string): Array<{ heading: string; content: string }> {
  const normalized = body.replace(/\r\n/g, "\n");
  const lines = normalized.split("\n");
  const sections: Array<{ heading: string; lines: string[] }> = [];
  let inFence = false;
  let current: { heading: string; lines: string[] } | null = null;

  for (const line of lines) {
    if (/^\s*```/.test(line)) {
      inFence = !inFence;
      if (current) {
        current.lines.push(line);
      }
      continue;
    }

    if (!inFence) {
      const headingMatch = /^##\s+(.+?)\s*$/.exec(line);
      if (headingMatch) {
        current = { heading: headingMatch[1] ?? "", lines: [] };
        sections.push(current);
        continue;
      }
    }

    if (current) {
      current.lines.push(line);
    }
  }

  return sections.map((section) => ({
    heading: section.heading,
    content: section.lines.join("\n"),
  }));
}

export function isExemptPr(input: Pick<PrFormatInput, "title" | "author" | "headRef">): {
  exempt: boolean;
  reason?: string;
} {
  const author = (input.author ?? "").trim().toLowerCase();
  if (author && EXEMPT_AUTHORS.has(author)) {
    return { exempt: true, reason: `bot author (${author})` };
  }
  const title = input.title.trim();
  if (title.startsWith("chore(release):")) {
    return { exempt: true, reason: "release PR title" };
  }
  const headRef = (input.headRef ?? "").trim();
  if (headRef.startsWith("chore/release-")) {
    return { exempt: true, reason: "release PR branch" };
  }
  return { exempt: false };
}

function validateTitle(title: string): string[] {
  const errors: string[] = [];
  const trimmed = title.trim();
  if (!trimmed) {
    errors.push("PR title is empty.");
    return errors;
  }
  if (!CONVENTIONAL_TITLE_RE.test(trimmed)) {
    errors.push(
      `PR title must follow Conventional Commits (<type>(<scope>): <summary> or <type>: <summary>). Got: "${trimmed}"`,
    );
  }
  if (trimmed.length > MAX_TITLE_LENGTH) {
    errors.push(
      `PR title exceeds ${MAX_TITLE_LENGTH} characters (length: ${trimmed.length}): "${trimmed}"`,
    );
  }
  if (trimmed.endsWith(".")) {
    errors.push("PR title must not end with a trailing period.");
  }
  return errors;
}

function validateContextSection(content: string): string[] {
  const cleaned = stripHtmlComments(content);
  const nonEmptyLines = cleaned
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line.length > 0);

  if (nonEmptyLines.length === 0) {
    return [
      "## Context section is empty. Provide an issue reference (e.g. `Resolves: #123`) or `None`.",
    ];
  }

  const hasValidRef = nonEmptyLines.some((line) => CONTEXT_REF_RE.test(line));
  const hasNone = nonEmptyLines.some((line) => CONTEXT_NONE_RE.test(line));
  const hasUnfilledPlaceholder = nonEmptyLines.some((line) => CONTEXT_EMPTY_REF_RE.test(line));

  const errors: string[] = [];
  if (hasUnfilledPlaceholder) {
    errors.push(
      "## Context contains an unfilled issue placeholder (e.g. `Resolves: #`). Fill in the issue number or remove unused lines.",
    );
  }
  if (!hasValidRef && !hasNone) {
    errors.push(
      "## Context must include `Resolves: #<id>`, `Closes: #<id>`, `Fixes: #<id>`, `Relates to: #<id>`, or `None`.",
    );
  }
  return errors;
}

function validateChecklistSection(content: string): string[] {
  const cleaned = stripHtmlComments(content);
  const lines = cleaned.split("\n");
  let checkedCount = 0;
  let uncheckedCount = 0;

  for (const line of lines) {
    if (CHECKBOX_CHECKED_RE.test(line)) {
      checkedCount += 1;
    } else if (CHECKBOX_UNCHECKED_RE.test(line)) {
      uncheckedCount += 1;
    }
  }

  const errors: string[] = [];
  if (checkedCount === 0 && uncheckedCount === 0) {
    errors.push("## Checklist must contain checked Markdown checklist items (`- [x] ...`).");
  } else if (uncheckedCount > 0) {
    errors.push(
      `## Checklist has ${uncheckedCount} unchecked item(s). Every checklist item must be checked (\`- [x]\`).`,
    );
  }
  return errors;
}

export function validatePrFormat(input: PrFormatInput): PrFormatResult {
  const exemption = isExemptPr(input);
  if (exemption.exempt) {
    return {
      ok: true,
      exempt: true,
      exemptReason: exemption.reason,
      errors: [],
    };
  }

  const errors: string[] = [];
  errors.push(...validateTitle(input.title));

  const sections = parseH2Sections(input.body);
  const actualHeadings = sections.map((s) => s.heading);
  const expectedHeadings = [...REQUIRED_SECTIONS];

  const missing = expectedHeadings.filter((h) => !actualHeadings.includes(h));
  const extra = actualHeadings.filter(
    (h) => !expectedHeadings.includes(h as (typeof REQUIRED_SECTIONS)[number]),
  );

  if (missing.length > 0) {
    errors.push(
      `PR body is missing required section(s) from .github/PULL_REQUEST_TEMPLATE.md: ${missing.map((h) => `## ${h}`).join(", ")}.`,
    );
  }
  if (extra.length > 0) {
    errors.push(
      `PR body contains unexpected \`##\` section(s): ${extra.map((h) => `## ${h}`).join(", ")}. Use only: ${expectedHeadings.map((h) => `## ${h}`).join(", ")}.`,
    );
  }
  if (
    missing.length === 0 &&
    extra.length === 0 &&
    (actualHeadings.length !== expectedHeadings.length ||
      actualHeadings.some((h, idx) => h !== expectedHeadings[idx]))
  ) {
    errors.push(
      `PR body sections must appear once in order: ${expectedHeadings.map((h) => `## ${h}`).join(" -> ")}.`,
    );
  }

  const byHeading = new Map(sections.map((s) => [s.heading, s.content]));

  const summaryContent = byHeading.get("Summary");
  if (summaryContent !== undefined && stripHtmlComments(summaryContent).trim().length === 0) {
    errors.push("## Summary section is empty.");
  }

  const contextContent = byHeading.get("Context");
  if (contextContent !== undefined) {
    errors.push(...validateContextSection(contextContent));
  }

  const evidenceContent = byHeading.get("Evidence");
  if (evidenceContent !== undefined && stripHtmlComments(evidenceContent).trim().length === 0) {
    errors.push("## Evidence section is empty.");
  }

  const checklistContent = byHeading.get("Checklist");
  if (checklistContent !== undefined) {
    errors.push(...validateChecklistSection(checklistContent));
  }

  return {
    ok: errors.length === 0,
    exempt: false,
    errors,
  };
}

function parseCliArgs(argv: readonly string[]): {
  title?: string;
  bodyFile?: string;
  author?: string;
  headRef?: string;
} {
  const parsed: { title?: string; bodyFile?: string; author?: string; headRef?: string } = {};
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--title" && argv[i + 1] !== undefined) {
      parsed.title = argv[i + 1];
      i += 1;
    } else if (arg === "--body-file" && argv[i + 1] !== undefined) {
      parsed.bodyFile = argv[i + 1];
      i += 1;
    } else if (arg === "--author" && argv[i + 1] !== undefined) {
      parsed.author = argv[i + 1];
      i += 1;
    } else if (arg === "--head-ref" && argv[i + 1] !== undefined) {
      parsed.headRef = argv[i + 1];
      i += 1;
    }
  }
  return parsed;
}

if (import.meta.main) {
  const args = parseCliArgs(process.argv.slice(2));
  const title = args.title ?? process.env.PR_TITLE ?? "";
  const body = args.bodyFile ? readFileSync(args.bodyFile, "utf8") : (process.env.PR_BODY ?? "");
  const author = args.author ?? process.env.PR_AUTHOR ?? "";
  const headRef = args.headRef ?? process.env.PR_HEAD_REF ?? "";

  const result = validatePrFormat({ title, body, author, headRef });

  if (result.exempt) {
    console.log(`PR format check skipped (${result.exemptReason}).`);
    process.exit(0);
  }

  if (!result.ok) {
    for (const err of result.errors) {
      console.error(`::error::${err}`);
    }
    console.error(
      "\nPR must follow .github/PULL_REQUEST_TEMPLATE.md (## Summary, ## Context, ## Evidence, ## Checklist).",
    );
    process.exit(1);
  }

  console.log("PR format check passed.");
}
