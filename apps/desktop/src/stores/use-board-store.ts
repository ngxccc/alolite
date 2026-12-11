import type { GroupBoardThreadState, OneOnOneRemindersThreadState, BoardState } from "./types";
export type { GroupBoardThreadState, OneOnOneRemindersThreadState, BoardState } from "./types";
import { PERSONAL_TODOS_SCOPE } from "./constants";
export { PERSONAL_TODOS_SCOPE } from "./constants";
import { create } from "zustand";
import { immer } from "zustand/middleware/immer";
import { getIpcClient } from "@/shared/api/ipc";
import { formatBoardErrorMessage } from "@/shared/domain/board";
import type {
  ChatMessage,
  ListGroupBoardRequest,
  PersonalTodo,
  ReminderResponses,
  SaveGroupTopicRequest,
  SaveOneOnOneReminderRequest,
  SavePersonalTodoRequest,
  UpdateGroupPinsRequest,
} from "@/shared/types/ipc.generated";
import { useUIStore } from "./use-ui-store";

const inFlightBoardLoads = new Set<string>();
let boardSessionEpoch = 0;

export function resetBoardInFlightCache(): void {
  boardSessionEpoch += 1;
  inFlightBoardLoads.clear();
}

const initialState = {
  groupBoardByThread: {} as Record<string, GroupBoardThreadState>,
  oneOnOneRemindersByThread: {} as Record<string, OneOnOneRemindersThreadState>,
  personalTodos: [] as PersonalTodo[],
  personalTodosLoaded: false,
  personalTodosScrollId: "",
  personalTodosDisabled: false,
  reminderResponsesByEvent: {} as Record<string, ReminderResponses>,
  loadingByScope: {} as Record<string, boolean>,
  pendingByScope: {} as Record<string, boolean>,
  lastErrorByScope: {} as Record<string, string | null>,
};

export const useBoardStore = create<BoardState>()(
  immer((set) => ({
    ...initialState,

    setGroupBoardLoaded: (threadId, topics, pinnedTopics, boardVersion, totalCount) =>
      set((state) => {
        state.groupBoardByThread[threadId] = {
          topics,
          pinnedTopics,
          boardVersion,
          totalCount,
          loaded: true,
        };
        delete state.loadingByScope[threadId];
        delete state.pendingByScope[threadId];
        state.lastErrorByScope[threadId] = null;
      }),

    mergeGroupReminders: (threadId, reminders) =>
      set((state) => {
        const existing = state.groupBoardByThread[threadId] ?? {
          topics: [],
          pinnedTopics: [],
          boardVersion: 0,
          totalCount: 0,
          loaded: true,
        };
        const nonReminders = existing.topics.filter((t) => t.kind !== "reminder");
        const merged = [...nonReminders, ...reminders];
        state.groupBoardByThread[threadId] = {
          ...existing,
          topics: merged,
          totalCount: Math.max(existing.totalCount, merged.length),
          loaded: true,
        };
        delete state.loadingByScope[threadId];
        delete state.pendingByScope[threadId];
        state.lastErrorByScope[threadId] = null;
      }),

    setReminderResponses: (responses) =>
      set((state) => {
        state.reminderResponsesByEvent[responses.event_id] = responses;
        delete state.loadingByScope[responses.event_id];
      }),

    setOneOnOneRemindersLoaded: (threadId, reminders) =>
      set((state) => {
        state.oneOnOneRemindersByThread[threadId] = {
          reminders,
          loaded: true,
        };
        delete state.loadingByScope[threadId];
        delete state.pendingByScope[threadId];
        state.lastErrorByScope[threadId] = null;
      }),

    setPersonalTodosLoaded: (todos, scrollId, featureDisabled = false) =>
      set((state) => {
        state.personalTodos = todos;
        state.personalTodosLoaded = true;
        state.personalTodosScrollId = scrollId;
        state.personalTodosDisabled = featureDisabled;
        delete state.loadingByScope[PERSONAL_TODOS_SCOPE];
        delete state.pendingByScope[PERSONAL_TODOS_SCOPE];
        state.lastErrorByScope[PERSONAL_TODOS_SCOPE] = null;
      }),

    setLoading: (scopeId, loading) =>
      set((state) => {
        if (loading) {
          state.loadingByScope[scopeId] = true;
        } else {
          delete state.loadingByScope[scopeId];
        }
      }),

    setPending: (scopeId, pending) =>
      set((state) => {
        if (pending) {
          state.pendingByScope[scopeId] = true;
          state.lastErrorByScope[scopeId] = null;
        } else {
          delete state.pendingByScope[scopeId];
        }
      }),

    recordActionFailure: (scopeId, error) =>
      set((state) => {
        if (scopeId) {
          delete state.loadingByScope[scopeId];
          delete state.pendingByScope[scopeId];
          state.lastErrorByScope[scopeId] = error;
        }
      }),

    clearError: (scopeId) =>
      set((state) => {
        state.lastErrorByScope[scopeId] = null;
      }),

    resetBoard: () => {
      resetBoardInFlightCache();
      set((state) => {
        state.groupBoardByThread = {};
        state.oneOnOneRemindersByThread = {};
        state.personalTodos = [];
        state.personalTodosLoaded = false;
        state.personalTodosScrollId = "";
        state.personalTodosDisabled = false;
        state.reminderResponsesByEvent = {};
        state.loadingByScope = {};
        state.pendingByScope = {};
        state.lastErrorByScope = {};
      });
    },
  })),
);

export async function fetchGroupBoardOnce(
  groupId: string,
  options: { page?: number; count?: number; force?: boolean } = {},
): Promise<void> {
  const key = `group_board:${groupId}`;
  if (!groupId.trim() || (!options.force && inFlightBoardLoads.has(key))) return;
  const epoch = boardSessionEpoch;
  inFlightBoardLoads.add(key);
  useBoardStore.getState().setLoading(groupId, true);
  try {
    const request: ListGroupBoardRequest = {
      group_id: groupId,
      board_type: 0,
      page: options.page ?? 1,
      count: options.count ?? 20,
    };
    await getIpcClient().listGroupBoard(request);
  } catch {
  } finally {
    if (epoch === boardSessionEpoch) {
      inFlightBoardLoads.delete(key);
      useBoardStore.getState().setLoading(groupId, false);
    }
  }
}

export async function listGroupReminders(request: ListGroupBoardRequest): Promise<void> {
  const epoch = boardSessionEpoch;
  useBoardStore.getState().setLoading(request.group_id, true);
  try {
    await getIpcClient().listGroupReminders(request);
  } finally {
    if (epoch === boardSessionEpoch) {
      useBoardStore.getState().setLoading(request.group_id, false);
    }
  }
}

export async function saveGroupTopic(request: SaveGroupTopicRequest): Promise<void> {
  const epoch = boardSessionEpoch;
  useBoardStore.getState().setPending(request.group_id, true);
  try {
    await getIpcClient().saveGroupTopic(request);
  } finally {
    if (epoch === boardSessionEpoch) {
      useBoardStore.getState().setPending(request.group_id, false);
    }
  }
}

export async function removeGroupTopic(groupId: string, topicId: string): Promise<void> {
  const epoch = boardSessionEpoch;
  useBoardStore.getState().setPending(groupId, true);
  try {
    await getIpcClient().removeGroupTopic(groupId, topicId);
  } finally {
    if (epoch === boardSessionEpoch) {
      useBoardStore.getState().setPending(groupId, false);
    }
  }
}

export async function updateGroupPins(request: UpdateGroupPinsRequest): Promise<void> {
  const epoch = boardSessionEpoch;
  useBoardStore.getState().setPending(request.group_id, true);
  try {
    await getIpcClient().updateGroupPins(request);
  } finally {
    if (epoch === boardSessionEpoch) {
      useBoardStore.getState().setPending(request.group_id, false);
    }
  }
}

export async function fetchReminderResponses(eventId: string): Promise<void> {
  const key = `rsvp:${eventId}`;
  if (!eventId.trim() || inFlightBoardLoads.has(key)) return;
  const epoch = boardSessionEpoch;
  inFlightBoardLoads.add(key);
  useBoardStore.getState().setLoading(eventId, true);
  try {
    await getIpcClient().listReminderResponses(eventId);
  } catch {
  } finally {
    if (epoch === boardSessionEpoch) {
      inFlightBoardLoads.delete(key);
      useBoardStore.getState().setLoading(eventId, false);
    }
  }
}

export async function respondToReminder(
  groupId: string,
  eventId: string,
  responseType: 1 | 2,
): Promise<void> {
  const epoch = boardSessionEpoch;
  useBoardStore.getState().setPending(groupId, true);
  try {
    await getIpcClient().respondToReminder(groupId, eventId, responseType);
  } finally {
    if (epoch === boardSessionEpoch) {
      useBoardStore.getState().setPending(groupId, false);
    }
  }
}

export async function pinMessage(
  threadId: string,
  isGroup: boolean,
  msg: ChatMessage,
): Promise<void> {
  const epoch = boardSessionEpoch;
  useBoardStore.getState().setPending(threadId, true);
  try {
    await getIpcClient().pinMessage(threadId, isGroup, msg);
    useUIStore.getState().showToast("Đã ghim tin nhắn", "info");
  } catch (err) {
    const raw = err instanceof Error ? err.message : String(err);
    useUIStore.getState().showToast(formatBoardErrorMessage(raw), "error");
    throw err;
  } finally {
    if (epoch === boardSessionEpoch) {
      useBoardStore.getState().setPending(threadId, false);
    }
  }
}

export async function unpinMessage(
  threadId: string,
  isGroup: boolean,
  msg: ChatMessage,
): Promise<void> {
  const epoch = boardSessionEpoch;
  useBoardStore.getState().setPending(threadId, true);
  try {
    await getIpcClient().unpinMessage(threadId, isGroup, msg);
    useUIStore.getState().showToast("Đã bỏ ghim tin nhắn", "info");
  } catch (err) {
    const raw = err instanceof Error ? err.message : String(err);
    useUIStore.getState().showToast(formatBoardErrorMessage(raw), "error");
    throw err;
  } finally {
    if (epoch === boardSessionEpoch) {
      useBoardStore.getState().setPending(threadId, false);
    }
  }
}

export async function fetchOneOnOneRemindersOnce(
  threadId: string,
  options: { force?: boolean } = {},
): Promise<void> {
  const key = `oneone_reminders:${threadId}`;
  if (!threadId.trim() || (!options.force && inFlightBoardLoads.has(key))) return;
  const epoch = boardSessionEpoch;
  inFlightBoardLoads.add(key);
  useBoardStore.getState().setLoading(threadId, true);
  try {
    await getIpcClient().listOneOnOneReminders(threadId);
  } catch {
  } finally {
    if (epoch === boardSessionEpoch) {
      inFlightBoardLoads.delete(key);
      useBoardStore.getState().setLoading(threadId, false);
    }
  }
}

export async function saveOneOnOneReminder(request: SaveOneOnOneReminderRequest): Promise<void> {
  const epoch = boardSessionEpoch;
  useBoardStore.getState().setPending(request.thread_id, true);
  try {
    await getIpcClient().saveOneOnOneReminder(request);
  } finally {
    if (epoch === boardSessionEpoch) {
      useBoardStore.getState().setPending(request.thread_id, false);
    }
  }
}

export async function removeOneOnOneReminder(threadId: string, reminderId: string): Promise<void> {
  const epoch = boardSessionEpoch;
  useBoardStore.getState().setPending(threadId, true);
  try {
    await getIpcClient().removeOneOnOneReminder(threadId, reminderId);
  } finally {
    if (epoch === boardSessionEpoch) {
      useBoardStore.getState().setPending(threadId, false);
    }
  }
}

export async function fetchPersonalTodosOnce(options: { force?: boolean } = {}): Promise<void> {
  const key = "personal_todos";
  if (!options.force && inFlightBoardLoads.has(key)) return;
  const epoch = boardSessionEpoch;
  inFlightBoardLoads.add(key);
  useBoardStore.getState().setLoading(PERSONAL_TODOS_SCOPE, true);
  try {
    await getIpcClient().listPersonalTodos();
  } catch {
  } finally {
    if (epoch === boardSessionEpoch) {
      inFlightBoardLoads.delete(key);
      useBoardStore.getState().setLoading(PERSONAL_TODOS_SCOPE, false);
    }
  }
}

export async function savePersonalTodo(request: SavePersonalTodoRequest): Promise<void> {
  const epoch = boardSessionEpoch;
  useBoardStore.getState().setPending(PERSONAL_TODOS_SCOPE, true);
  try {
    await getIpcClient().savePersonalTodo(request);
  } finally {
    if (epoch === boardSessionEpoch) {
      useBoardStore.getState().setPending(PERSONAL_TODOS_SCOPE, false);
    }
  }
}

export async function updatePersonalTodoStatus(taskId: string, status: number): Promise<void> {
  const epoch = boardSessionEpoch;
  useBoardStore.getState().setPending(PERSONAL_TODOS_SCOPE, true);
  try {
    await getIpcClient().updatePersonalTodoStatus(taskId, status);
  } finally {
    if (epoch === boardSessionEpoch) {
      useBoardStore.getState().setPending(PERSONAL_TODOS_SCOPE, false);
    }
  }
}

export async function deletePersonalTodo(taskId: string): Promise<void> {
  const epoch = boardSessionEpoch;
  useBoardStore.getState().setPending(PERSONAL_TODOS_SCOPE, true);
  try {
    await getIpcClient().deletePersonalTodo(taskId);
  } finally {
    if (epoch === boardSessionEpoch) {
      useBoardStore.getState().setPending(PERSONAL_TODOS_SCOPE, false);
    }
  }
}
