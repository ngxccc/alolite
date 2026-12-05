import { create } from "zustand";
import type { PollDetail, PollRealtimeUpdate } from "@/shared/types/ipc.generated";

export interface PollStoreState {
  pollsById: Record<number, PollDetail>;
  loadingById: Record<number, boolean>;
  pendingById: Record<number, boolean>;
  activityById: Record<number, PollRealtimeUpdate>;
  errorById: Record<number, string | null>;

  upsertPoll: (poll: PollDetail) => void;
  applyRealtimeUpdate: (update: PollRealtimeUpdate) => void;
  markPollLocked: (pollId: number) => void;
  setLoading: (pollId: number, loading: boolean) => void;
  setPending: (pollId: number, pending: boolean) => void;
  recordActionFailure: (pollId: number | null, error: string) => void;
  resetPolls: () => void;
}

const initialState = {
  pollsById: {} as Record<number, PollDetail>,
  loadingById: {} as Record<number, boolean>,
  pendingById: {} as Record<number, boolean>,
  activityById: {} as Record<number, PollRealtimeUpdate>,
  errorById: {} as Record<number, string | null>,
};

export const usePollStore = create<PollStoreState>((set) => ({
  ...initialState,

  upsertPoll: (poll) =>
    set((state) => ({
      pollsById: { ...state.pollsById, [poll.poll_id]: poll },
      loadingById: { ...state.loadingById, [poll.poll_id]: false },
      errorById: { ...state.errorById, [poll.poll_id]: null },
    })),

  applyRealtimeUpdate: (update) =>
    set((state) => {
      const nextPolls = { ...state.pollsById };
      const nextLoading = { ...state.loadingById };
      const nextError = { ...state.errorById };

      if (update.detail) {
        nextPolls[update.poll_id] = update.detail;
        nextLoading[update.poll_id] = false;
        nextError[update.poll_id] = null;
      } else if (update.action === "ended" && nextPolls[update.poll_id]) {
        nextPolls[update.poll_id] = { ...nextPolls[update.poll_id]!, is_closed: true };
      }

      return {
        pollsById: nextPolls,
        loadingById: nextLoading,
        errorById: nextError,
        activityById: { ...state.activityById, [update.poll_id]: update },
      };
    }),

  markPollLocked: (pollId) =>
    set((state) => {
      const existing = state.pollsById[pollId];
      return {
        pollsById: existing
          ? { ...state.pollsById, [pollId]: { ...existing, is_closed: true } }
          : state.pollsById,
        errorById: { ...state.errorById, [pollId]: null },
      };
    }),

  setLoading: (pollId, loading) =>
    set((state) => ({
      loadingById: { ...state.loadingById, [pollId]: loading },
    })),

  setPending: (pollId, pending) =>
    set((state) => ({
      pendingById: { ...state.pendingById, [pollId]: pending },
    })),

  recordActionFailure: (pollId, error) =>
    set((state) => {
      if (pollId == null) return state;
      return {
        loadingById: { ...state.loadingById, [pollId]: false },
        pendingById: { ...state.pendingById, [pollId]: false },
        errorById: { ...state.errorById, [pollId]: error },
      };
    }),

  resetPolls: () => set({ ...initialState }),
}));
