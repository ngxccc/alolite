import type { GroupBoardThreadState, OneOnOneRemindersThreadState, BoardState } from "./types";
export type { GroupBoardThreadState, OneOnOneRemindersThreadState, BoardState } from "./types";
import { PERSONAL_TODOS_SCOPE } from "./constants";
export { PERSONAL_TODOS_SCOPE } from "./constants";
import { create } from "zustand";
import { immer } from "zustand/middleware/immer";
import type { PersonalTodo, ReminderResponses } from "@/shared/types/ipc.generated";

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

    resetBoard: () =>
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
      }),
  })),
);
