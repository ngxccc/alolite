import { describe, expect, it } from "bun:test";
import { validatePrFormat } from "./pr-format-check.ts";

const VALID_BODY = `## Summary

- Tighten PR format validation against the repository template.

## Context

- Resolves: #550

## Evidence

- \`bun run test:scripts\` passed.

## Checklist

- [x] \`cargo test\` passes locally.
- [x] No proprietary binaries, secrets, or generated files are committed.
- [x] No RE code violates Clean-Room & IP guidelines.
- [x] Documentation updated if introducing new features, flags, or configuration options.
`;

describe("validatePrFormat", () => {
  it("passes a concise PR matching the 4 template sections with all checklist items checked", () => {
    const res = validatePrFormat({
      title: "ci(pr): enforce pull request format check",
      body: VALID_BODY,
      author: "ngxccc",
      headRef: "ci/enforce-pr-format-lint",
    });
    expect(res.ok).toBe(true);
    expect(res.exempt).toBe(false);
    expect(res.errors).toEqual([]);
  });

  it("allows comma-separated scopes and standalone None context", () => {
    const res = validatePrFormat({
      title: "fix(ui,linux): keep image viewer transform single-sourced",
      body: VALID_BODY.replace("- Resolves: #550", "- None"),
    });
    expect(res.ok).toBe(true);
  });

  it("ignores ## headings inside fenced code blocks in Evidence", () => {
    const bodyWithFence = VALID_BODY.replace(
      "- `bun run test:scripts` passed.",
      "```md\n## Not A Section\n```\n- `bun run test:scripts` passed.",
    );
    const res = validatePrFormat({
      title: "docs(ci): document pr format lint",
      body: bodyWithFence,
    });
    expect(res.ok).toBe(true);
  });

  it("exempts bot and release PRs", () => {
    expect(
      validatePrFormat({
        title: "Bump foo from 1.0 to 2.0",
        body: "",
        author: "dependabot[bot]",
      }).exempt,
    ).toBe(true);

    expect(
      validatePrFormat({
        title: "chore(release): v0.6.4",
        body: "",
        headRef: "chore/release-v0.6.4",
      }).exempt,
    ).toBe(true);
  });

  it("rejects invalid PR titles, >72 chars, and trailing periods", () => {
    const badPrefix = validatePrFormat({
      title: "Update image viewer",
      body: VALID_BODY,
    });
    expect(badPrefix.ok).toBe(false);
    expect(badPrefix.errors.some((e) => e.includes("Conventional Commits"))).toBe(true);

    const tooLong = validatePrFormat({
      title: "feat(ui): " + "a".repeat(65),
      body: VALID_BODY,
    });
    expect(tooLong.ok).toBe(false);
    expect(tooLong.errors.some((e) => e.includes("exceeds 72"))).toBe(true);

    const trailingPeriod = validatePrFormat({
      title: "fix(ui): remove trailing period.",
      body: VALID_BODY,
    });
    expect(trailingPeriod.ok).toBe(false);
    expect(trailingPeriod.errors.some((e) => e.includes("trailing period"))).toBe(true);
  });

  it("rejects extra, missing, or out-of-order ## headings", () => {
    const extraHeading = validatePrFormat({
      title: "fix(ui): tweak modal",
      body: VALID_BODY.replace("## Evidence", "## Changes\n\n- Foo\n\n## Evidence"),
    });
    expect(extraHeading.ok).toBe(false);
    expect(extraHeading.errors.some((e) => e.includes("unexpected `##` section"))).toBe(true);

    const wrongOrder = validatePrFormat({
      title: "fix(ui): tweak modal",
      body: `## Context\n\n- None\n\n## Summary\n\n- Short\n\n## Evidence\n\n- ok\n\n## Checklist\n\n- [x] done\n`,
    });
    expect(wrongOrder.ok).toBe(false);
    expect(wrongOrder.errors.some((e) => e.includes("in order"))).toBe(true);
  });

  it("rejects unfilled template placeholders in Context and empty Summary/Evidence", () => {
    const unfilled = validatePrFormat({
      title: "fix(ui): tweak modal",
      body: `## Summary\n\n<!-- placeholder -->\n\n## Context\n\n- Resolves: #\n- None\n\n## Evidence\n\n<!-- paste logs -->\n\n## Checklist\n\n- [x] done\n`,
    });
    expect(unfilled.ok).toBe(false);
    expect(unfilled.errors.some((e) => e.includes("## Summary section is empty"))).toBe(true);
    expect(unfilled.errors.some((e) => e.includes("unfilled issue placeholder"))).toBe(true);
    expect(unfilled.errors.some((e) => e.includes("## Evidence section is empty"))).toBe(true);
  });

  it("rejects any unchecked item in ## Checklist", () => {
    const unchecked = validatePrFormat({
      title: "fix(ui): tweak modal",
      body: VALID_BODY.replace("- [x] `cargo test`", "- [ ] `cargo test`"),
    });
    expect(unchecked.ok).toBe(false);
    expect(unchecked.errors.some((e) => e.includes("1 unchecked item"))).toBe(true);
  });
});
