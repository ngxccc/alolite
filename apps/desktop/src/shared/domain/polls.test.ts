import { describe, expect, test } from "bun:test";
import type { ChatMessage, PollDetail, PollRealtimeUpdate } from "@/shared/types/ipc.generated";
import { classifyMessageBubble } from "./messages";
import {
  calculateOptionPercent,
  canLockPoll,
  canViewPollVoters,
  computeNextVoteSelection,
  computePollActivityCollapseMap,
  formatPollActivityPillText,
  extractPollIdFromMessage,
  formatPollActivityLabel,
  formatPollErrorMessage,
  formatPollExpiry,
  isPollExpired,
  isPollVoteLocked,
  resolvePrimaryPollMessageKeys,
  haveSamePollSelection,
  shouldHidePollResults,
  toggleOptionInSelection,
  validateCreatePollDraft,
} from "./polls";

function makePoll(overrides: Partial<PollDetail> = {}): PollDetail {
  return {
    poll_id: 5001,
    group_id: "9001",
    creator: "user-creator",
    question: "Trưa nay ăn gì?",
    options: [
      { option_id: 1, content: "Phở", votes: 2, voted: true, voters: ["u1", "u2"] },
      { option_id: 2, content: "Cơm tấm", votes: 1, voted: false, voters: ["u3"] },
    ],
    allow_multi_choices: false,
    allow_add_new_option: true,
    is_anonymous: false,
    is_hide_vote_preview: false,
    is_closed: false,
    poll_type: 0,
    created_time: 1_760_000_000_000,
    expired_time: 0,
    total_votes: 3,
    ...overrides,
  };
}

function makeMessage(overrides: Partial<ChatMessage> = {}): ChatMessage {
  return {
    id: "m1",
    sender: "An",
    text: "[Bình chọn]",
    time: "12:00",
    is_outgoing: false,
    ts: 1_760_000_000_000,
    ...overrides,
  };
}

describe("poll domain rules (QC-1, QC-2)", () => {
  test("extractPollIdFromMessage reads direct poll_id and legacy wire params without hijacking text", () => {
    expect(extractPollIdFromMessage(makeMessage({ kind: "poll", poll_id: 8801 }))).toBe(8801);
    expect(
      extractPollIdFromMessage(
        makeMessage({
          kind: "unknown",
          wire_ref: {
            fields: {
              params: '{"pollId": 8802, "title": "Lunch?"}',
            },
          },
        }),
      ),
    ).toBe(8802);
    expect(
      extractPollIdFromMessage(
        makeMessage({
          kind: "poll",
          wire_ref: { fields: { params: '{"pollId": "123abc"}' } },
        }),
      ),
    ).toBeNull();
    // Plain text messages containing JSON with pollId must NOT be hijacked into poll cards.
    expect(
      extractPollIdFromMessage(
        makeMessage({
          kind: "text",
          text: '{"pollId": 9999}',
          wire_ref: { fields: { content: '{"pollId": 9999}' } },
        }),
      ),
    ).toBeNull();
  });

  test("classifyMessageBubble classifies poll messages with direct or legacy pollId", () => {
    expect(classifyMessageBubble(makeMessage({ kind: "poll", poll_id: 8801 }))).toEqual({
      kind: "poll",
      pollId: 8801,
    });
    expect(
      classifyMessageBubble(
        makeMessage({
          kind: "unknown",
          wire_ref: { fields: { params: '{"pollId": "8803"}' } },
        }),
      ),
    ).toEqual({ kind: "poll", pollId: 8803 });
  });

  test("validateCreatePollDraft enforces non-empty question and 2..=30 options", () => {
    expect(validateCreatePollDraft("  ", ["A", "B"])).not.toBeNull();
    expect(validateCreatePollDraft("Chọn ngày?", ["A", "   "])).not.toBeNull();
    expect(
      validateCreatePollDraft(
        "Đúng 30?",
        Array.from({ length: 30 }, (_, i) => `Opt ${i + 1}`),
      ),
    ).toBeNull();
    expect(
      validateCreatePollDraft(
        "Quá nhiều?",
        Array.from({ length: 31 }, (_, i) => `Opt ${i + 1}`),
      ),
    ).not.toBeNull();
    expect(validateCreatePollDraft("Chọn ngày?", ["Thứ 6", "Thứ 7"])).toBeNull();
  });

  test("computeNextVoteSelection handles single-choice unvote and multi-choice toggle", () => {
    const single = makePoll({ allow_multi_choices: false });
    expect(computeNextVoteSelection(single, 1)).toEqual([]);
    expect(computeNextVoteSelection(single, 2)).toEqual([2]);

    const multi = makePoll({ allow_multi_choices: true });
    expect(computeNextVoteSelection(multi, 2)).toEqual([1, 2]);
    expect(computeNextVoteSelection(multi, 1)).toEqual([]);

    const batch = toggleOptionInSelection([1], 2);
    expect(batch).toEqual([1, 2]);
    expect(haveSamePollSelection(batch, [2, 1])).toBe(true);
    expect(haveSamePollSelection(batch, [1])).toBe(false);
  });

  test("canViewPollVoters enforces non-zero votes, non-anonymous, and visible preview", () => {
    expect(canViewPollVoters(makePoll())).toBe(true);
    expect(canViewPollVoters(makePoll({ total_votes: 0 }))).toBe(false);
    expect(canViewPollVoters(makePoll({ is_anonymous: true }))).toBe(false);
    // When is_hide_vote_preview is true, voters remain hidden before voting and become visible after voting.
    expect(
      canViewPollVoters(
        makePoll({
          is_hide_vote_preview: true,
          options: [
            { option_id: 1, content: "Phở", votes: 1, voted: false, voters: ["u2"] },
            { option_id: 2, content: "Cơm tấm", votes: 0, voted: false, voters: [] },
          ],
        }),
      ),
    ).toBe(false);
    expect(canViewPollVoters(makePoll({ is_hide_vote_preview: true }))).toBe(true);
  });

  test("canLockPoll allows creator, group owner, or group admin when open and unexpired", () => {
    const threadMeta = {
      presentation: {
        members: [],
        member_count: null,
        last_message_ts: 0,
        last_message_id: "",
        last_sender: "",
        last_sender_id: "",
        last_outgoing: false,
        pinned: false,
        muted: false,
        hidden: false,
        archived: false,
        creator_id: "group-owner",
        admin_ids: ["group-admin"],
      },
    };
    const openPoll = makePoll();
    expect(canLockPoll(openPoll, "user-creator", threadMeta)).toBe(true);
    expect(canLockPoll(openPoll, "group-owner", threadMeta)).toBe(true);
    expect(canLockPoll(openPoll, "group-admin", threadMeta)).toBe(true);
    expect(canLockPoll(openPoll, "regular-member", threadMeta)).toBe(false);
    expect(canLockPoll(makePoll({ is_closed: true }), "user-creator", threadMeta)).toBe(false);
    expect(
      canLockPoll(
        makePoll({ expired_time: 1_700_000_000_000 }),
        "user-creator",
        threadMeta,
        1_750_000_000_000,
      ),
    ).toBe(false);
  });

  test("formatPollActivityLabel, isPollExpired, formatPollExpiry, and calculateOptionPercent", () => {
    const sample = (action: PollRealtimeUpdate["action"]): PollRealtimeUpdate => ({
      poll_id: 1,
      group_id: "g1",
      question: null,
      action,
      detail: null,
    });
    expect(formatPollActivityLabel(sample("created"))).toBe("Vừa tạo bình chọn mới");
    expect(formatPollActivityLabel(sample("voted"))).toBe("Vừa có lượt bình chọn mới");
    expect(formatPollActivityLabel(sample("option_added"))).toBe("Vừa thêm phương án mới");
    expect(formatPollActivityLabel(sample("ended"))).toBe("Bình chọn đã bị khóa");
    expect(formatPollActivityLabel(sample("updated"))).toBe("Bình chọn vừa được cập nhật");

    const nowMs = Date.UTC(2026, 11, 5, 0, 0);
    const futureSec = Math.floor(Date.UTC(2026, 11, 10, 12, 30) / 1000);
    expect(isPollExpired({ expired_time: 0 }, nowMs)).toBe(false);
    expect(isPollExpired({ expired_time: futureSec }, nowMs)).toBe(false);
    expect(isPollExpired({ expired_time: nowMs - 1000 }, nowMs)).toBe(true);

    expect(formatPollExpiry(0, nowMs)).toBeNull();
    expect(formatPollExpiry(nowMs - 1000, nowMs)).toBe("Đã hết hạn");
    expect(formatPollExpiry(futureSec, nowMs)).toContain("Kết thúc lúc");

    expect(calculateOptionPercent(0, 0)).toBe(0);
    expect(calculateOptionPercent(2, 3)).toBe(67);
  });

  test("shouldHidePollResults hides only before user votes or poll closes", () => {
    const unvotedHidden = makePoll({
      is_hide_vote_preview: true,
      options: [
        { option_id: 1, content: "A", votes: 1, voted: false, voters: [] },
        { option_id: 2, content: "B", votes: 0, voted: false, voters: [] },
      ],
    });
    expect(shouldHidePollResults(unvotedHidden)).toBe(true);
    expect(shouldHidePollResults({ ...unvotedHidden, is_closed: true })).toBe(false);
    expect(shouldHidePollResults(makePoll({ is_hide_vote_preview: true }))).toBe(false);
  });

  test("isPollVoteLocked locks closed, expired, and already-voted anonymous polls", () => {
    expect(isPollVoteLocked(makePoll({ is_anonymous: true }))).toBe(true);
    expect(
      isPollVoteLocked(
        makePoll({
          is_anonymous: true,
          options: [
            { option_id: 1, content: "A", votes: 0, voted: false, voters: [] },
            { option_id: 2, content: "B", votes: 0, voted: false, voters: [] },
          ],
        }),
      ),
    ).toBe(false);
    expect(isPollVoteLocked(makePoll({ is_anonymous: false }))).toBe(false);
  });

  test("resolvePrimaryPollMessageKeys selects at most one card per poll_id and formatPollErrorMessage maps error codes", () => {
    const msgs = [
      makeMessage({ id: "m1", kind: "poll", poll_id: 5001, text: "hi" }),
      makeMessage({ id: "m2", kind: "poll", poll_id: 5001, text: "You voted in the poll: hi" }),
      makeMessage({ id: "m3", kind: "poll", poll_id: 5002, text: "other" }),
    ];
    const primary = resolvePrimaryPollMessageKeys(msgs);
    expect(primary.get(5001)).toBe("m1");
    expect(primary.get(5002)).toBe("m3");

    expect(formatPollErrorMessage("polls::vote_poll: error_code=112 (Lỗi không xác định)")).toBe(
      "Không thể thay đổi lựa chọn trong bình chọn này.",
    );
    expect(formatPollErrorMessage("polls::create_poll: error_code=166 (Không đủ quyền.)")).toBe(
      "Bạn không đủ quyền thực hiện thao tác này trong nhóm.",
    );
    expect(
      formatPollErrorMessage(
        "error sending request for url (https://tt-group-wpa.chat.zalo.me/api/poll/detail?params=secret)",
      ),
    ).toBe("Không thể kết nối máy chủ bình chọn. Vui lòng thử lại.");
  });

  test("computePollActivityCollapseMap collapses consecutive same-day poll updates into one summary pill", () => {
    const msgs = [
      makeMessage({ id: "p1", kind: "poll", poll_id: 5001, ts: 1_760_000_000_000 }),
      makeMessage({
        id: "a1",
        kind: "poll",
        poll_id: 5001,
        is_outgoing: true,
        ts: 1_760_000_010_000,
      }),
      makeMessage({
        id: "a2",
        kind: "poll",
        poll_id: 5001,
        is_outgoing: true,
        ts: 1_760_000_020_000,
      }),
      makeMessage({
        id: "a3",
        kind: "poll",
        poll_id: 5001,
        is_outgoing: true,
        ts: 1_760_000_030_000,
      }),
    ];
    const primary = resolvePrimaryPollMessageKeys(msgs);
    const { hiddenKeys, summaryByKey } = computePollActivityCollapseMap(
      msgs,
      primary,
      () => "2026-12-06",
    );
    expect(Array.from(hiddenKeys)).toEqual(["a1", "a2"]);
    expect(summaryByKey.get("a3")).toEqual({ count: 3, multipleActors: false });
    expect(formatPollActivityPillText("Bạn", "updated", "f", 3, false)).toBe(
      "Bạn đã cập nhật bình chọn: f (3 lượt)",
    );
    expect(formatPollActivityPillText("Bạn", "updated", "f", 3, true)).toBe(
      "Có 3 hoạt động trong bình chọn: f",
    );
  });
});
