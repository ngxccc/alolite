import type { PollStoreState } from "./types";
export type { PollStoreState } from "./types";
import { create } from "zustand";
import { getIpcClient } from "@/shared/api/ipc";
import type { PollDetail, PollRealtimeUpdate } from "@/shared/types/ipc.generated";

const inFlightPollDetails = new Set<number>();
let pollSessionEpoch = 0;

export function resetPollInFlightCache(): void {
  pollSessionEpoch += 1;
  inFlightPollDetails.clear();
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

  resetPolls: () => {
    resetPollInFlightCache();
    set({ ...initialState });
  },
}));

export async function fetchPollDetailOnce(pollId: number): Promise<void> {
  if (pollId <= 0 || inFlightPollDetails.has(pollId)) return;
  const epoch = pollSessionEpoch;
  inFlightPollDetails.add(pollId);
  usePollStore.getState().setLoading(pollId, true);
  try {
    await getIpcClient().getPollDetail(pollId);
  } catch {
    // PollActionFailed event handles error state; loading is cleared in finally.
  } finally {
    if (epoch === pollSessionEpoch) {
      inFlightPollDetails.delete(pollId);
      usePollStore.getState().setLoading(pollId, false);
    }
  }
}
