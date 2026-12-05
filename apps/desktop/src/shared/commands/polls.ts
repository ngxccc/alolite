import { getIpcClient } from "@/shared/api/ipc";
import type { CreatePollRequest } from "@/shared/types/ipc.generated";
import { usePollStore } from "@/stores/use-poll-store";

const inFlightPollDetails = new Set<number>();
let pollSessionEpoch = 0;

export function resetPollInFlightCache(): void {
  pollSessionEpoch += 1;
  inFlightPollDetails.clear();
}

export function createPoll(request: CreatePollRequest): Promise<void> {
  return getIpcClient().createPoll(request);
}

export function getPollDetail(pollId: number): Promise<void> {
  return getIpcClient().getPollDetail(pollId);
}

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

export function votePoll(pollId: number, optionIds: number[]): Promise<void> {
  return getIpcClient().votePoll(pollId, optionIds);
}

export function addPollOption(
  pollId: number,
  newOptions: string[],
  votedOptionIds?: number[],
): Promise<void> {
  return getIpcClient().addPollOption(pollId, newOptions, votedOptionIds);
}

export function sharePoll(pollId: number): Promise<void> {
  return getIpcClient().sharePoll(pollId);
}

export function lockPoll(pollId: number): Promise<void> {
  return getIpcClient().lockPoll(pollId);
}
