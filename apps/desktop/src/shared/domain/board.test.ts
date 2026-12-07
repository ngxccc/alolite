import { describe, expect, test } from "bun:test";
import type { ChatMessage } from "@/shared/types/ipc.generated";
import {
  canManageGroupBoardItem,
  canPinThreadMessage,
  canPinThreadMessages,
  canRsvpGroupReminder,
  canViewGroupBoardItem,
  extractPollIdFromBoardTopic,
  formatBoardErrorMessage,
  formatRepeatLabel,
  isMessagePinnedInThread,
  resolvePinnedBoardKind,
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

  test("enforces set_topic_only, message eligibility, and pinned matching", () => {
    const baseMsg = {
      id: "msg-100",
      client_message_id: "1796650000100",
      kind: "text",
      sender: "Ngọc",
      text: "Quan trọng",
      time: "21:00",
      is_outgoing: true,
      ts: 1796650000100,
      is_pinned: false,
      is_starred: false,
      is_recalled: false,
      delivery: "Read",
    } as ChatMessage;

    const restrictedGroup = {
      name: "Nhóm test",
      is_group: true,
      presentation: {
        ...groupThread.presentation,
        group_settings: {
          block_name: false,
          set_topic_only: true,
          lock_create_post: false,
          lock_create_poll: false,
          lock_send_msg: false,
          join_appr: false,
          sign_admin_msg: false,
          enable_msg_history: false,
          lock_view_member: false,
        },
      },
      pinned_messages: [baseMsg],
    };

    expect(canPinThreadMessages(restrictedGroup, "member-3")).toBe(false);
    expect(canPinThreadMessages(restrictedGroup, "admin-2")).toBe(true);
    expect(canPinThreadMessage(restrictedGroup, baseMsg, "admin-2")).toBe(true);
    expect(canPinThreadMessage(restrictedGroup, { ...baseMsg, id: "local_1" }, "admin-2")).toBe(
      false,
    );
    expect(canPinThreadMessage(restrictedGroup, { ...baseMsg, is_recalled: true }, "admin-2")).toBe(
      false,
    );
    expect(canPinThreadMessages({ ...restrictedGroup, name: "Cloud của tôi" }, "admin-2")).toBe(
      false,
    );
    expect(isMessagePinnedInThread(restrictedGroup, baseMsg)).toBe(true);
    expect(
      resolvePinnedBoardKind({
        ...baseMsg,
        wire_ref: { original_type: "board.note" },
      }),
    ).toBe("note");
    expect(
      resolvePinnedBoardKind({
        ...baseMsg,
        kind: "poll",
        poll_id: 42,
      }),
    ).toBe("poll");
    expect(
      extractPollIdFromBoardTopic({
        topic_id: "901",
        kind: "poll",
        raw_params_json: '{"pollId":901}',
      }),
    ).toBe(901);
  });
});
