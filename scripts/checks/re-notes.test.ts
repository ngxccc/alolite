import { describe, expect, it } from "bun:test";
import path from "node:path";
import { evaluateReNotesCleanRoom, evaluateReNotesIndexCoverage } from "./re-notes.ts";

const REPO_ROOT = path.resolve(import.meta.dir, "../..");

describe("re-notes clean-room guardrails", () => {
  it("enforces clean-room IP, secret, language, placement, and path rules on re-notes/", () => {
    expect(evaluateReNotesCleanRoom(REPO_ROOT, "re-notes/03-diary.md", "# Old Diary").length).toBe(
      1,
    );

    const dirtySpec = [
      "Bad First Line",
      "```js",
      "setAppCookie(zpw_sek);",
      "```",
      "See compact-app-pc.cfeba43a9a8e4e40dda3.js @15107307 and ev_11f283c23d.",
      "zpw_sek=abcdefghijklmnopqrstuvwx",
      "Contact +84987654321 and read `crates/alolite-core/src/missing.rs`.",
      "Ghi chú tiếng Việt chưa dịch.",
    ].join("\n");

    const redHits = evaluateReNotesCleanRoom(REPO_ROOT, "re-notes/specs/sample-spec.md", dirtySpec);
    expect(redHits.some((h) => h.message.includes("level-1 Markdown"))).toBe(true);
    expect(redHits.some((h) => h.message.includes("Clean-Room Compliance Notice"))).toBe(true);
    expect(redHits.some((h) => h.message.includes("forbidden code fence language `js`"))).toBe(
      true,
    );
    expect(redHits.some((h) => h.message.includes("bundle chunk hash"))).toBe(true);
    expect(redHits.some((h) => h.message.includes("offset"))).toBe(true);
    expect(redHits.some((h) => h.message.includes("evidence ID"))).toBe(true);
    expect(redHits.some((h) => h.message.includes("zpw_sek"))).toBe(true);
    expect(redHits.some((h) => h.message.includes("phone number"))).toBe(true);
    expect(redHits.some((h) => h.message.includes("Vietnamese prose"))).toBe(true);
    expect(redHits.some((h) => h.message.includes("does not exist on disk"))).toBe(true);

    const cleanSpec = [
      "# Sample Clean-Room Spec",
      "",
      "Domain: `sample-spec`",
      "Last verified: 2026-12-02",
      "Status: Ground-Truth Verified",
      "Evidence tags: **[O]** Observed in wire traffic.",
      "",
      "> **Clean-Room Compliance Notice (`docs/standards/compliance-and-ip.md`):** Wire schemas only.",
      "",
      'Placeholder phone `+84901234567`, quoted server string `"zpw_sek bị thiếu hoặc không đúng"`.',
      "Implemented in `crates/alolite-core/src/protocol/wire.rs`.",
    ].join("\n");

    expect(evaluateReNotesCleanRoom(REPO_ROOT, "re-notes/specs/sample-spec.md", cleanSpec)).toEqual(
      [],
    );
  });

  it("catches unindexed re-notes/specs/*.md files in re-notes/README.md", () => {
    const missingHits = evaluateReNotesIndexCoverage(
      "# Index\n- [Auth](specs/auth-and-session.md)\n",
      ["specs/auth-and-session.md", "specs/orphan.md"],
    );
    expect(missingHits.length).toBe(1);
    expect(missingHits[0]?.message).toContain("specs/orphan.md");
  });
});
