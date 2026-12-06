import { getIpcClient } from "@/shared/api/ipc";
import type {
  ListGroupBoardRequest,
  SaveGroupTopicRequest,
  UpdateGroupPinsRequest,
} from "@/shared/types/ipc.generated";
import { useBoardStore } from "@/stores/use-board-store";

const inFlightBoardLoads = new Set<string>();
let boardSessionEpoch = 0;

export function resetBoardInFlightCache(): void {
  boardSessionEpoch += 1;
  inFlightBoardLoads.clear();
}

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
