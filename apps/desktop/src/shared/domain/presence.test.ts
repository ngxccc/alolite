import { describe, expect, test } from "bun:test";
import {
  PEER_PRESENCE_REFRESH_TTL_MS,
  resolvePeerPresence,
  shouldRefreshPeerPresence,
} from "./presence";

describe("resolvePeerPresence", () => {
  test("does not fall back to online when presence has not been fetched yet", () => {
    expect(
      resolvePeerPresence({
        onlineInfo: undefined,
        friendStatus: "Friend",
        showOnlineStatus: true,
      }),
    ).toEqual({ isOnline: false, label: null });
  });

  test("does not fall back to online when peer disabled activity status", () => {
    expect(
      resolvePeerPresence({
        onlineInfo: [false, ""],
        friendStatus: "Friend",
        showOnlineStatus: true,
      }),
    ).toEqual({ isOnline: false, label: null });
  });

  test("shows stranger label when peer is a stranger with hidden status", () => {
    expect(
      resolvePeerPresence({
        onlineInfo: [false, ""],
        friendStatus: "Stranger",
        showOnlineStatus: true,
      }),
    ).toEqual({ isOnline: false, label: "Người lạ" });
  });

  test("shows verified online and last-seen labels when visible", () => {
    expect(
      resolvePeerPresence({
        onlineInfo: [true, "Vừa mới truy cập"],
        friendStatus: "Friend",
        showOnlineStatus: true,
      }),
    ).toEqual({ isOnline: true, label: "Vừa mới truy cập" });

    expect(
      resolvePeerPresence({
        onlineInfo: [false, "Truy cập 12 phút trước"],
        friendStatus: "Friend",
        showOnlineStatus: true,
      }),
    ).toEqual({ isOnline: false, label: "Truy cập 12 phút trước" });
  });

  test("suppresses online indicator and label when local user disables show_online_status", () => {
    expect(
      resolvePeerPresence({
        onlineInfo: [true, "Vừa mới truy cập"],
        friendStatus: "Friend",
        showOnlineStatus: false,
      }),
    ).toEqual({ isOnline: false, label: null });

    expect(
      resolvePeerPresence({
        onlineInfo: [true, "Vừa mới truy cập"],
        friendStatus: "Stranger",
        showOnlineStatus: false,
      }),
    ).toEqual({ isOnline: false, label: "Người lạ" });
  });
});

describe("shouldRefreshPeerPresence", () => {
  test("refreshes when never checked or past TTL", () => {
    expect(shouldRefreshPeerPresence(undefined, 10_000)).toBe(true);
    expect(shouldRefreshPeerPresence(10_000, 10_000 + PEER_PRESENCE_REFRESH_TTL_MS - 1)).toBe(
      false,
    );
    expect(shouldRefreshPeerPresence(10_000, 10_000 + PEER_PRESENCE_REFRESH_TTL_MS)).toBe(true);
  });
});
