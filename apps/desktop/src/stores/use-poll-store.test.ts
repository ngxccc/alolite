import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { getIpcClient, resetIpcClient, setIpcClient } from "@/shared/api/ipc";
import type { PollDetail, Thread } from "@/shared/types/ipc.generated";
import { dispatchCoreEvent } from "./core-event-router";
import { resetAccountSession } from "./session-reset";
import { useChatStore } from "./use-chat-store";
import { fetchPollDetailOnce, resetPollInFlightCache, usePollStore } from "./use-poll-store";

function makePoll(overrides: Partial<PollDetail> = {}): PollDetail {
  return {
    poll_id: 7001,
    group_id: "555",
    creator: "u1",
    question: "Đi ăn ở đâu?",
    options: [
      { option_id: 1, content: "Phở", votes: 1, voted: true, voters: ["u1"] },
      { option_id: 2, content: "Bún bò", votes: 0, voted: false, voters: [] },
    ],
    allow_multi_choices: false,
    allow_add_new_option: true,
    is_anonymous: false,
    is_hide_vote_preview: false,
    is_closed: false,
    poll_type: 0,
    created_time: 1_760_000_000_000,
    expired_time: 0,
    total_votes: 1,
    ...overrides,
  };
}

function makeGroupThread(id: string): Thread {
  return {
    id,
    name: "Team Dev",
    preview: "",
    time: "",
    avatar: null,
    phone: null,
    is_group: true,
    messages: [],
    pinned_messages: [],
    unread: {
      last_seen_id: null,
      unread_ids: [],
      mention_ids: [],
      muted: false,
      muted_until: null,
      marked_unread: false,
      last_seen_react_id: null,
      unread_reaction: null,
    },
    presentation: {
      members: [],
      member_count: 3,
      last_message_ts: 0,
      last_message_id: "",
      last_sender: "",
      last_sender_id: "",
      last_outgoing: false,
      pinned: false,
      muted: false,
      hidden: false,
      archived: false,
      creator_id: "u1",
      admin_ids: [],
    },
  };
}

describe("usePollStore & CoreEvent poll routing (QC-3)", () => {
  beforeEach(() => {
    resetAccountSession();
    resetPollInFlightCache();
  });

  afterEach(() => {
    resetIpcClient();
    resetPollInFlightCache();
  });

  test("routes PollCreated onto canonical g<id> group thread, deduplicates server echo, and handles PollLocked", () => {
    useChatStore.getState().setThreads([makeGroupThread("g555")]);
    const poll = makePoll({ group_id: "555" });

    dispatchCoreEvent({ type: "PollCreated", payload: { poll } });
    expect(usePollStore.getState().pollsById[7001]?.question).toBe("Đi ăn ở đâu?");
    expect(useChatStore.getState().threadsById.g555?.messages).toHaveLength(1);
    expect(useChatStore.getState().threadsById.g555?.messages[0]?.poll_id).toBe(7001);

    // Server echo arrives with real msg_id and same poll_id — must replace optimistic row without duplicating.
    const serverEcho = makeGroupThread("g555");
    serverEcho.messages = [
      {
        id: "999888",
        kind: "poll",
        poll_id: 7001,
        sender: "Tôi",
        text: "[Bình chọn]",
        time: "12:01",
        is_outgoing: true,
        ts: 1_760_000_001_000,
      },
    ];
    useChatStore.getState().mergeThreadsUpdate([serverEcho]);
    const msgs = useChatStore.getState().threadsById.g555?.messages ?? [];
    expect(msgs).toHaveLength(1);
    expect(msgs[0]?.id).toBe("999888");

    dispatchCoreEvent({ type: "PollLocked", payload: { poll_id: 7001 } });
    expect(usePollStore.getState().pollsById[7001]?.is_closed).toBe(true);
  });

  test("reverse-order PollCreated preserves already-arrived server MSG_POLL id", () => {
    const thread = makeGroupThread("g555");
    thread.messages = [
      {
        id: "999888",
        kind: "poll",
        poll_id: 7001,
        sender: "Tôi",
        text: "[Bình chọn]",
        time: "12:01",
        is_outgoing: true,
        ts: 1_760_000_001_000,
      },
    ];
    useChatStore.getState().setThreads([thread]);

    dispatchCoreEvent({ type: "PollCreated", payload: { poll: makePoll({ group_id: "555" }) } });
    const msgs = useChatStore.getState().threadsById.g555?.messages ?? [];
    expect(msgs).toHaveLength(1);
    expect(msgs[0]?.id).toBe("999888");
  });

  test("routes PollDetailLoaded, PollUpdated, PollShared, and PollRealtimeUpdated with embedded detail or ended", () => {
    const basePoll = makePoll({ poll_id: 7010 });
    dispatchCoreEvent({ type: "PollDetailLoaded", payload: { poll: basePoll } });
    expect(usePollStore.getState().pollsById[7010]?.total_votes).toBe(1);

    const updatedPoll = makePoll({ poll_id: 7010, total_votes: 2 });
    dispatchCoreEvent({ type: "PollUpdated", payload: { poll: updatedPoll } });
    expect(usePollStore.getState().pollsById[7010]?.total_votes).toBe(2);

    // Local pending mutation must not be prematurely cleared by a third-party PollRealtimeUpdated.
    usePollStore.getState().setPending(7010, true);
    const realtimePoll = makePoll({ poll_id: 7010, total_votes: 3 });
    dispatchCoreEvent({
      type: "PollRealtimeUpdated",
      payload: {
        update: {
          poll_id: 7010,
          group_id: "555",
          question: realtimePoll.question,
          action: "voted",
          detail: realtimePoll,
        },
      },
    });
    expect(usePollStore.getState().pollsById[7010]?.total_votes).toBe(3);
    expect(usePollStore.getState().pendingById[7010]).toBe(true);

    dispatchCoreEvent({
      type: "PollRealtimeUpdated",
      payload: {
        update: {
          poll_id: 7010,
          group_id: "555",
          question: realtimePoll.question,
          action: "ended",
          detail: null,
        },
      },
    });
    expect(usePollStore.getState().pollsById[7010]?.is_closed).toBe(true);

    dispatchCoreEvent({ type: "PollShared", payload: { poll_id: 7010 } });
    expect(usePollStore.getState().pendingById[7010]).toBe(false);
  });

  test("PollRealtimeUpdated deduplicates in-flight GetPollDetail and respects resetAccountSession epoch", async () => {
    let calls = 0;
    const first = Promise.withResolvers<void>();
    const second = Promise.withResolvers<void>();
    setIpcClient({
      ...getIpcClient(),
      getPollDetail: () => {
        calls += 1;
        return calls === 1 ? first.promise : second.promise;
      },
    });

    dispatchCoreEvent({
      type: "PollRealtimeUpdated",
      payload: {
        update: {
          poll_id: 7002,
          group_id: "555",
          question: "Test?",
          action: "voted",
          detail: null,
        },
      },
    });
    const p2 = fetchPollDetailOnce(7002);
    expect(calls).toBe(1);
    expect(usePollStore.getState().activityById[7002]?.action).toBe("voted");

    // Account switch resets epoch; a new fetch for the same pollId starts cleanly and is not clobbered by old settlement.
    resetAccountSession();
    const pAccountB = fetchPollDetailOnce(7002);
    expect(calls).toBe(2);
    expect(usePollStore.getState().loadingById[7002]).toBe(true);

    first.resolve();
    await p2;
    expect(usePollStore.getState().loadingById[7002]).toBe(true);

    second.resolve();
    await pAccountB;
    expect(usePollStore.getState().loadingById[7002]).toBe(false);
  });

  test("PollActionFailed records error for poll_id, ignores null poll_id in store, and resetAccountSession wipes store", () => {
    usePollStore.getState().upsertPoll(makePoll());
    usePollStore.getState().setPending(7001, true);

    dispatchCoreEvent({
      type: "PollActionFailed",
      payload: { action: "create_poll", poll_id: null, error: "Lỗi tạo bình chọn" },
    });
    expect(usePollStore.getState().pendingById[7001]).toBe(true);

    dispatchCoreEvent({
      type: "PollActionFailed",
      payload: { action: "vote_poll", poll_id: 7001, error: "Bình chọn đã kết thúc" },
    });
    expect(usePollStore.getState().pendingById[7001]).toBe(false);
    expect(usePollStore.getState().errorById[7001]).toBe("Bình chọn đã kết thúc");

    resetAccountSession();
    expect(usePollStore.getState().pollsById).toEqual({});
    expect(usePollStore.getState().errorById).toEqual({});
  });

  test("fetchPollDetailOnce deduplicates concurrent fetches and clears loading on rejection", async () => {
    let resolveDetail!: () => void;
    let callCount = 0;
    const base = getIpcClient();
    setIpcClient({
      ...base,
      getPollDetail: () => {
        callCount += 1;
        return new Promise<void>((res) => {
          resolveDetail = res;
        });
      },
    });

    const p1 = fetchPollDetailOnce(77);
    const p2 = fetchPollDetailOnce(77);
    expect(callCount).toBe(1);
    expect(usePollStore.getState().loadingById[77]).toBe(true);
    resolveDetail();
    await Promise.all([p1, p2]);
    expect(usePollStore.getState().loadingById[77]).toBe(false);

    setIpcClient({
      ...base,
      getPollDetail: () => Promise.reject(new Error("poll failed")),
    });
    await fetchPollDetailOnce(78);
    expect(usePollStore.getState().loadingById[78]).toBe(false);
  });
});
