import { describe, expect, it } from "bun:test";
import path from "node:path";
import { runAllArchitectureChecks } from "./check-architecture.ts";

const REPO_ROOT = path.resolve(import.meta.dir, "..");

describe("check-architecture guardrails", () => {
  it("passes cleanly on the live repository", () => {
    expect(runAllArchitectureChecks(REPO_ROOT)).toEqual([]);
  }, 20_000);
});
