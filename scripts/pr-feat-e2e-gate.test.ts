import { describe, expect, test } from "bun:test";
import { evaluateFeatE2eGate, getChangedFiles } from "./pr-feat-e2e-gate.ts";

describe("pr-feat-e2e-gate", () => {
  test("skips non-feat PRs cleanly", () => {
    const res = evaluateFeatE2eGate({
      prTitle: "refactor(core): split messaging engine",
      prBody: "",
      changedFiles: ["crates/alolite-core/src/core/engine/messaging/mod.rs"],
    });
    expect(res.applicable).toBe(false);
    expect(res.ok).toBe(true);
  });

  test("fails when a feat PR touches Rust and Desktop prod code without E2E tests (e.g. PR #458)", () => {
    const res = evaluateFeatE2eGate({
      prTitle: "feat(call): group voice/video call scaffolding",
      prBody: "## Summary\nAdds group call modules.",
      changedFiles: [
        "crates/alolite-protocol/src/call/group.rs",
        "crates/alolite-protocol/src/call/group_tests.rs",
        "crates/alolite-core/src/core/engine/call/group_sfu.rs",
        "apps/desktop/src/features/call/components/group-call-grid.tsx",
      ],
    });
    expect(res.applicable).toBe(true);
    expect(res.ok).toBe(false);
    expect(res.requiresRustE2e).toBe(true);
    expect(res.requiresDesktopE2e).toBe(true);
    expect(res.missingTiers).toHaveLength(2);
  });

  test("passes when a Rust feat PR includes Tier 1 core_e2e coverage", () => {
    const res = evaluateFeatE2eGate({
      prTitle: "feat(messaging): add pin topic sync",
      prBody: "",
      changedFiles: [
        "crates/alolite-core/src/core/engine/board.rs",
        "crates/alolite-core/tests/core_e2e/main.rs",
      ],
    });
    expect(res.ok).toBe(true);
    expect(res.missingTiers).toHaveLength(0);
  });

  test("passes when a Desktop feat PR includes Tier 2 Playwright E2E coverage", () => {
    const res = evaluateFeatE2eGate({
      prTitle: "feat(desktop): add group call participant grid",
      prBody: "",
      changedFiles: [
        "apps/desktop/src/features/call/components/group-call-grid.tsx",
        "apps/desktop/test/e2e/group-call-grid.spec.ts",
      ],
    });
    expect(res.ok).toBe(true);
    expect(res.missingTiers).toHaveLength(0);
  });

  test("allows explicit E2E-Exempt justification (>= 10 chars) and rejects blank/short exemptions", () => {
    const shortExempt = evaluateFeatE2eGate({
      prTitle: "feat(call): wip scaffolding",
      prBody: "E2E-Exempt: wip",
      changedFiles: ["crates/alolite-protocol/src/call/group.rs"],
    });
    expect(shortExempt.ok).toBe(false);

    const validExempt = evaluateFeatE2eGate({
      prTitle: "feat(call): wip scaffolding",
      prBody: "E2E-Exempt: WIP scaffolding without IPC entrypoint; E2E tracked in follow-up PR.",
      changedFiles: ["crates/alolite-protocol/src/call/group.rs"],
    });
    expect(validExempt.ok).toBe(true);
    expect(validExempt.exemptReason).toContain("WIP scaffolding");
  });

  test("ignores E2E-Exempt lines inside HTML comments", () => {
    const commentedExempt = evaluateFeatE2eGate({
      prTitle: "feat(call): add video stats",
      prBody: "<!--\nE2E-Exempt: Template placeholder that should never bypass the gate\n-->",
      changedFiles: ["crates/alolite-core/src/core/engine/call/mod.rs"],
    });
    expect(commentedExempt.ok).toBe(false);
    expect(commentedExempt.exemptReason).toBeNull();
  });

  test("fails closed when --base is missing or git diff fails", () => {
    expect(() => getChangedFiles("", "HEAD", process.cwd())).toThrow(/Missing required --base/);
    expect(() =>
      getChangedFiles("0000000000000000000000000000000000000000", "HEAD", process.cwd()),
    ).toThrow(/git diff failed/);
  });
});
