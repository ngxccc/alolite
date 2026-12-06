import { beforeEach, describe, expect, test } from "bun:test";
import type {
  BoardTopic,
  OneOnOneReminder,
  PersonalTodo,
  PinnedTopicEntry,
} from "@/shared/types/ipc.generated";
import { useBoardStore } from "./use-board-store";

const sampleNote: BoardTopic = {
  topic_id: "topic-1",
  group_id: "100",
  kind: "note",
  title: "Nội quy nhóm",
  creator_id: "user-1",
  editor_id: "user-1",
  color: -16777216,
  emoji: "",
  start_time: -1,
  duration: -1,
  repeat: "none",
  is_pinned: true,
  only_me: false,
  created_at: 1000,
  updated_at: 1000,
  accept_count: 0,
  reject_count: 0,
  my_response: 0,
  raw_params_json: null,
};

const samplePin: PinnedTopicEntry = {
  topic_id: "topic-1",
  kind: "note",
  title: "Nội quy nhóm",
  creator_id: "user-1",
  order: 0,
  created_at: 1000,
  raw_params_json: null,
};

const sampleOneOnOne: OneOnOneReminder = {
  reminder_id: "rem-1",
  thread_id: "peer-1",
  creator_id: "user-1",
  title: "Gọi điện trao đổi",
  color: -16245706,
  emoji: "",
  start_time: 1_760_000_000_000,
  end_time: -1,
  repeat: "weekly",
  created_at: 1000,
  updated_at: 1000,
  raw_object_data_json: null,
};

const sampleTodo: PersonalTodo = {
  todo_id: "todo-1",
  creator_id: "user-1",
  content: "Gửi báo giá",
  description: "Trước 17h",
  due_date: 1_760_000_000_000,
  status: 0,
  assignees: [],
  watchers: [],
  to_uid: "peer-1",
  updated_at: 1000,
  raw_extra_json: null,
};

describe("useBoardStore", () => {
  beforeEach(() => {
    useBoardStore.getState().resetBoard();
  });

  test("stores group board snapshot and clears loading/pending state", () => {
    const store = useBoardStore.getState();
    store.setLoading("g100", true);
    store.setPending("g100", true);
    store.setGroupBoardLoaded("g100", [sampleNote], [samplePin], 5, 1);

    const next = useBoardStore.getState();
    expect(next.groupBoardByThread.g100?.topics).toHaveLength(1);
    expect(next.groupBoardByThread.g100?.boardVersion).toBe(5);
    expect(next.loadingByScope.g100).toBeUndefined();
    expect(next.pendingByScope.g100).toBeUndefined();
  });

  test("records failures and resets cleanly on session reset", () => {
    const store = useBoardStore.getState();
    store.setPending("g100", true);
    store.recordActionFailure("g100", "Lỗi mạng");
    expect(useBoardStore.getState().lastErrorByScope.g100).toBe("Lỗi mạng");
    expect(useBoardStore.getState().pendingByScope.g100).toBeUndefined();

    useBoardStore.getState().resetBoard();
    expect(useBoardStore.getState().groupBoardByThread).toEqual({});
    expect(useBoardStore.getState().lastErrorByScope).toEqual({});
  });

  test("stores 1:1 reminders and personal todos and resets cleanly", () => {
    const store = useBoardStore.getState();
    store.setLoading("peer-1", true);
    store.setOneOnOneRemindersLoaded("peer-1", [sampleOneOnOne]);
    store.setPersonalTodosLoaded([sampleTodo], "scroll-9");

    const next = useBoardStore.getState();
    expect(next.oneOnOneRemindersByThread["peer-1"]?.reminders).toHaveLength(1);
    expect(next.oneOnOneRemindersByThread["peer-1"]?.loaded).toBe(true);
    expect(next.personalTodos).toHaveLength(1);
    expect(next.personalTodosLoaded).toBe(true);
    expect(next.personalTodosScrollId).toBe("scroll-9");
    expect(next.loadingByScope["peer-1"]).toBeUndefined();

    useBoardStore.getState().resetBoard();
    expect(useBoardStore.getState().oneOnOneRemindersByThread).toEqual({});
    expect(useBoardStore.getState().personalTodos).toEqual([]);
    expect(useBoardStore.getState().personalTodosLoaded).toBe(false);
    expect(useBoardStore.getState().personalTodosScrollId).toBe("");
  });
});
