import { describe, expect, it } from "bun:test";
import { canManageGroupProfile, normalizeGroupName, validateGroupName } from "./group-profile";

describe("group-profile (#332)", () => {
  it("normalizes whitespace in group names", () => {
    expect(normalizeGroupName("  Nhóm   Dự Án  ")).toBe("Nhóm Dự Án");
  });

  it("rejects empty, oversized, and unchanged group names", () => {
    expect(validateGroupName("   ", "Team").valid).toBe(false);
    expect(validateGroupName("a".repeat(101), "Team").valid).toBe(false);
    expect(validateGroupName("  Team ", "Team").valid).toBe(false);
    expect(validateGroupName("  Team ", "Team").error).toBeNull();
    expect(validateGroupName("New Team", "Team")).toEqual({
      valid: true,
      normalized: "New Team",
      error: null,
    });
  });

  it("grants group profile edit only to owner and admin roles", () => {
    expect(canManageGroupProfile("owner")).toBe(true);
    expect(canManageGroupProfile("admin")).toBe(true);
    expect(canManageGroupProfile("member")).toBe(false);
  });
});
