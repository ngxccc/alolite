import { describe, expect, it } from "bun:test";
import { isVideoCallPipVisible } from "@/features/call/components/video-call-pip";
import { useCallStore } from "@/stores";

describe("VideoCallPip and video call store state (#198)", () => {
  it("tracks video, camera, screen-sharing, PiP, and remote frames in useCallStore", () => {
    useCallStore.getState().resetCall();
    useCallStore.getState().setSelectedCamera("cam-0");
    useCallStore.getState().applyCallState({
      phase: "active",
      call_id: 202,
      peer_id: "u-2",
      peer_name: "Minh",
      peer_avatar: null,
      is_incoming: false,
      is_muted: false,
      is_held: false,
      is_video: true,
      is_camera_enabled: true,
      is_screen_sharing: false,
      peer_muted: false,
      started_at_ms: 1000,
      end_reason: null,
    });
    useCallStore.getState().setPip(true);
    useCallStore.getState().applyVideoFrame({
      is_local: false,
      width: 2,
      height: 2,
      rgba_b64: "AAAAAAAAAAAAAAAAAAAAAA==",
    });

    const s = useCallStore.getState();
    expect(s.isVideo).toBe(true);
    expect(s.isCameraEnabled).toBe(true);
    expect(s.isPip).toBe(true);
    expect(s.selectedCameraId).toBe("cam-0");
    expect(s.remoteVideoFrame?.width).toBe(2);

    useCallStore.getState().resetCall();
    const after = useCallStore.getState();
    expect(after.isVideo).toBe(false);
    expect(after.isCameraEnabled).toBe(false);
    expect(after.isScreenSharing).toBe(false);
    expect(after.isPip).toBe(false);
    expect(after.remoteVideoFrame).toBeNull();
  });

  it("evaluates VideoCallPip visibility across call phases and media flags", () => {
    expect(
      isVideoCallPipVisible({
        phase: "idle",
        isPip: true,
        isVideo: true,
        isCameraEnabled: true,
        isScreenSharing: true,
      }),
    ).toBe(false);
    expect(
      isVideoCallPipVisible({
        phase: "incoming_ringing",
        isPip: false,
        isVideo: true,
        isCameraEnabled: false,
        isScreenSharing: false,
      }),
    ).toBe(false);
    expect(
      isVideoCallPipVisible({
        phase: "active",
        isPip: false,
        isVideo: false,
        isCameraEnabled: false,
        isScreenSharing: false,
      }),
    ).toBe(false);
    expect(
      isVideoCallPipVisible({
        phase: "active",
        isPip: false,
        isVideo: false,
        isCameraEnabled: false,
        isScreenSharing: true,
      }),
    ).toBe(true);
    expect(
      isVideoCallPipVisible({
        phase: "connecting",
        isPip: false,
        isVideo: true,
        isCameraEnabled: false,
        isScreenSharing: false,
      }),
    ).toBe(true);
  });
});
