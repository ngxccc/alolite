import type { PeerPresenceView } from "./presence.types";
export type { PeerPresenceView } from "./presence.types";
import { PEER_PRESENCE_REFRESH_TTL_MS } from "./presence.constants";
export { PEER_PRESENCE_REFRESH_TTL_MS } from "./presence.constants";
import type { FriendshipStatus } from "@/shared/types/ipc.generated";

/**
 * Resolves peer presence display for 1:1 chats without fabricating an "online" fallback
 * when presence is hidden, disabled, or not yet fetched.
 */
export function resolvePeerPresence(options: {
  onlineInfo: [boolean, string] | undefined;
  friendStatus: FriendshipStatus | undefined;
  showOnlineStatus: boolean;
}): PeerPresenceView {
  const { onlineInfo, friendStatus, showOnlineStatus } = options;

  if (!showOnlineStatus) {
    return {
      isOnline: false,
      label: friendStatus === "Stranger" ? "Người lạ" : null,
    };
  }

  const label = onlineInfo?.[1]?.trim() ?? "";
  if (label) {
    return {
      isOnline: Boolean(onlineInfo?.[0]),
      label,
    };
  }

  return {
    isOnline: false,
    label: friendStatus === "Stranger" ? "Người lạ" : null,
  };
}

export function shouldRefreshPeerPresence(
  lastCheckedAtMs: number | undefined,
  nowMs: number,
  ttlMs = PEER_PRESENCE_REFRESH_TTL_MS,
): boolean {
  if (lastCheckedAtMs === undefined) {
    return true;
  }
  return nowMs - lastCheckedAtMs >= ttlMs;
}
