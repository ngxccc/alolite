import { describe, expect, test } from "bun:test";
import {
  canManageGroupBoardItem,
  canRsvpGroupReminder,
  canViewGroupBoardItem,
  formatBoardErrorMessage,
  formatRepeatLabel,
} from "./board";

const groupThread = {
  presentation: {
    members: [],
    member_count: 5,
    last_message_ts: 0,
    last_message_id: "",
    last_sender: "",
    last_sender_id: "",
    last_outgoing: false,
    pinned: false,
    muted: false,
    hidden: false,
    archived: false,
    creator_id: "owner-1",
    admin_ids: ["admin-2"],
  },
};

describe("group board domain permissions", () => {
  test("onlyMe reminder is private to creator and disables RSVP", () => {
    const item = { kind: "reminder" as const, creator_id: "member-3", only_me: true };

    expect(canViewGroupBoardItem(item, "member-3")).toBe(true);
    expect(canViewGroupBoardItem(item, "owner-1")).toBe(false);
    expect(canManageGroupBoardItem(item, { currentUserUin: "member-3", thread: groupThread })).toBe(
      true,
    );
    expect(canManageGroupBoardItem(item, { currentUserUin: "owner-1", thread: groupThread })).toBe(
      false,
    );
    expect(canRsvpGroupReminder(item)).toBe(false);
  });

  test("shared group topic allows creator, owner, and admin to manage and members to RSVP", () => {
    const item = { kind: "reminder" as const, creator_id: "member-3", only_me: false };

    expect(canManageGroupBoardItem(item, { currentUserUin: "member-3", thread: groupThread })).toBe(
      true,
    );
    expect(canManageGroupBoardItem(item, { currentUserUin: "owner-1", thread: groupThread })).toBe(
      true,
    );
    expect(canManageGroupBoardItem(item, { currentUserUin: "admin-2", thread: groupThread })).toBe(
      true,
    );
    expect(canManageGroupBoardItem(item, { currentUserUin: "member-9", thread: groupThread })).toBe(
      false,
    );
    expect(canRsvpGroupReminder(item)).toBe(true);
    expect(canRsvpGroupReminder({ kind: "note", only_me: false })).toBe(false);
  });

  test("formats repeat labels and error codes in Vietnamese", () => {
    expect(formatRepeatLabel("none")).toBe("Không lặp lại");
    expect(formatRepeatLabel("daily")).toBe("Hằng ngày");
    expect(formatRepeatLabel("weekly")).toBe("Hằng tuần");
    expect(formatRepeatLabel("monthly")).toBe("Hằng tháng");
    expect(formatRepeatLabel({ unknown: 99 })).toBe("Tùy chỉnh");
    expect(formatBoardErrorMessage("error_code=161")).toContain("không có quyền");
  });
});
