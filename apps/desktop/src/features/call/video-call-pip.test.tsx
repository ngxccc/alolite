import { describe, expect, it } from "bun:test";
import { isVideoCallPipVisible } from "@/features/call/components/video-call-pip";
import { useCallStore } from "@/stores";

describe("VideoCallPip and video call store state (#198)", () => {
  it("tracks video, camera, floating window state, and remote frames in useCallStore", () => {
    useCallStore.getState().resetCall();
    useCallStore.getState().setSelectedCamera("/dev/video0");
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
      peer_muted: false,
      started_at_ms: 1000,
      end_reason: null,
    });
    useCallStore.getState().setPip(true);
    useCallStore.getState().setPipExpanded(true);
    useCallStore.getState().setPipFullView(true);
    useCallStore.getState().applyVideoFrame({
      is_local: false,
      width: 2,
      height: 2,
      rgba_b64: "AAAAAAAAAAAAAAAAAAAAAA==",
    });
    useCallStore.getState().applyVideoFrame({
      is_local: true,
      width: 4,
      height: 4,
      rgba_b64: "AAAAAAAAAAAAAAAAAAAAAA==",
    });

    const s = useCallStore.getState();
    expect(s.isVideo).toBe(true);
    expect(s.isCameraEnabled).toBe(true);
    expect(s.isPip).toBe(true);
    expect(s.pipExpanded).toBe(true);
    expect(s.pipFullView).toBe(true);
    expect(s.selectedCameraId).toBe("/dev/video0");
    expect(s.remoteVideoFrame?.width).toBe(2);
    expect(s.localVideoFrame?.width).toBe(4);

    // Switching to ending clears stale video frame and rejects late frames.
    useCallStore.getState().applyCallState({
      phase: "ending",
      call_id: 202,
      peer_id: "u-2",
      peer_name: "Minh",
      peer_avatar: null,
      is_incoming: false,
      is_muted: false,
      is_held: false,
      is_video: true,
      is_camera_enabled: false,
      peer_muted: false,
      started_at_ms: 1000,
      end_reason: null,
    });
    expect(useCallStore.getState().remoteVideoFrame).toBeNull();
    expect(useCallStore.getState().localVideoFrame).toBeNull();
    useCallStore.getState().applyVideoFrame({
      is_local: false,
      width: 2,
      height: 2,
      rgba_b64: "AAAAAAAAAAAAAAAAAAAAAA==",
    });
    expect(useCallStore.getState().remoteVideoFrame).toBeNull();

    useCallStore.getState().resetCall();
    const after = useCallStore.getState();
    expect(after.isVideo).toBe(false);
    expect(after.isCameraEnabled).toBe(false);
    expect(after.isPip).toBe(false);
    expect(after.pipDismissed).toBe(false);
    expect(after.pipExpanded).toBe(false);
    expect(after.pipFullView).toBe(false);
    expect(after.remoteVideoFrame).toBeNull();
    expect(after.localVideoFrame).toBeNull();
  });

  it("evaluates VideoCallPip visibility across call phases, dismiss, and media flags", () => {
    expect(
      isVideoCallPipVisible({
        phase: "idle",
        isPip: true,
        pipDismissed: false,
        isVideo: true,
        isCameraEnabled: true,
      }),
    ).toBe(false);
    expect(
      isVideoCallPipVisible({
        phase: "incoming_ringing",
        isPip: false,
        pipDismissed: false,
        isVideo: true,
        isCameraEnabled: false,
      }),
    ).toBe(false);
    expect(
      isVideoCallPipVisible({
        phase: "active",
        isPip: false,
        pipDismissed: false,
        isVideo: false,
        isCameraEnabled: false,
      }),
    ).toBe(false);
    expect(
      isVideoCallPipVisible({
        phase: "connecting",
        isPip: false,
        pipDismissed: false,
        isVideo: true,
        isCameraEnabled: false,
      }),
    ).toBe(true);
    // Explicitly dismissing hides the floating window even during a video call.
    expect(
      isVideoCallPipVisible({
        phase: "active",
        isPip: false,
        pipDismissed: true,
        isVideo: true,
        isCameraEnabled: true,
      }),
    ).toBe(false);
    // Re-opening via isPip shows the floating window again.
    expect(
      isVideoCallPipVisible({
        phase: "active",
        isPip: true,
        pipDismissed: false,
        isVideo: false,
        isCameraEnabled: false,
      }),
    ).toBe(true);
  });
});
