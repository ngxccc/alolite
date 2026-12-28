import { describe, expect, it } from "bun:test";
import {
  CALL_PIP_SIZES,
  resolveCallPipLayoutMode,
  resolveCallPipWindowSize,
} from "@/features/call/components/call-pip-window";
import { isVideoCallPipVisible } from "@/features/call/components/video-call-pip";
import {
  MAX_VIDEO_FRAME_DIM,
  MAX_VIDEO_WIRE_H264_BYTES,
  parseVideoWireFrame,
  VIDEO_WIRE_FLAG_KEYFRAME,
  VIDEO_WIRE_HEADER_LEN,
  VIDEO_WIRE_MAGIC_0,
  VIDEO_WIRE_MAGIC_1,
  VIDEO_WIRE_VERSION,
} from "@/features/call/lib/video-wire";
import {
  extractAvcCodecFromAnnexB,
  WebCodecsH264Decoder,
} from "@/features/call/lib/webcodecs-h264-decoder";
import { useCallStore } from "@/stores";

function buildWirePacket(opts: {
  magic0?: number;
  magic1?: number;
  version?: number;
  stream: number;
  format: number;
  flags?: number;
  width: number;
  height: number;
  timestampMs: number;
  payload: Uint8Array;
}): Uint8Array {
  const buf = new Uint8Array(VIDEO_WIRE_HEADER_LEN + opts.payload.byteLength);
  buf[0] = opts.magic0 ?? VIDEO_WIRE_MAGIC_0;
  buf[1] = opts.magic1 ?? VIDEO_WIRE_MAGIC_1;
  buf[2] = opts.version ?? VIDEO_WIRE_VERSION;
  buf[3] = opts.stream;
  buf[4] = opts.format;
  buf[5] = opts.flags ?? 0;
  const view = new DataView(buf.buffer);
  view.setUint16(6, opts.width, true);
  view.setUint16(8, opts.height, true);
  view.setUint32(10, opts.timestampMs, true);
  view.setUint16(14, 0, true);
  buf.set(opts.payload, VIDEO_WIRE_HEADER_LEN);
  return buf;
}

describe("VideoCallPip and binary video call pipeline", () => {
  it("tracks edge-triggered video presence and resets cleanly in useCallStore", () => {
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
      is_screen_sharing: false,
      peer_muted: false,
      started_at_ms: 1000,
      end_reason: null,
    });
    useCallStore.getState().setPip(true);
    useCallStore.getState().setPipExpanded(true);
    useCallStore.getState().setPipFullView(true);
    useCallStore.getState().setVideoStreamActive(false, true);
    useCallStore.getState().setVideoStreamActive(true, true);

    const s = useCallStore.getState();
    expect(s.isVideo).toBe(true);
    expect(s.isCameraEnabled).toBe(true);
    expect(s.isPip).toBe(true);
    expect(s.pipExpanded).toBe(true);
    expect(s.pipFullView).toBe(true);
    expect(s.selectedCameraId).toBe("/dev/video0");
    expect(s.hasRemoteVideo).toBe(true);
    expect(s.hasLocalVideo).toBe(true);

    // Turning camera off clears local video presence while preserving remote.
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
      is_camera_enabled: false,
      is_screen_sharing: false,
      peer_muted: false,
      started_at_ms: 1000,
      end_reason: null,
    });
    expect(useCallStore.getState().hasLocalVideo).toBe(false);
    expect(useCallStore.getState().hasRemoteVideo).toBe(true);

    // Switching to ending clears video presence and ignores late activations.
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
      is_screen_sharing: false,
      peer_muted: false,
      started_at_ms: 1000,
      end_reason: null,
    });
    expect(useCallStore.getState().hasRemoteVideo).toBe(false);
    expect(useCallStore.getState().hasLocalVideo).toBe(false);
    useCallStore.getState().setVideoStreamActive(false, true);
    expect(useCallStore.getState().hasRemoteVideo).toBe(false);

    useCallStore.getState().resetCall();
    const after = useCallStore.getState();
    expect(after.isVideo).toBe(false);
    expect(after.isCameraEnabled).toBe(false);
    expect(after.isPip).toBe(false);
    expect(after.pipDismissed).toBe(false);
    expect(after.pipExpanded).toBe(false);
    expect(after.pipFullView).toBe(false);
    expect(after.hasRemoteVideo).toBe(false);
    expect(after.hasLocalVideo).toBe(false);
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

  it("parses valid 16-byte LE wire frames and rejects malformed payloads", () => {
    const nv12Payload = new Uint8Array((4 * 4 * 3) / 2).fill(0x7f);
    const nv12Packet = buildWirePacket({
      stream: 1,
      format: 1,
      width: 4,
      height: 4,
      timestampMs: 123456,
      payload: nv12Payload,
    });
    const parsedNv12 = parseVideoWireFrame(nv12Packet);
    expect(parsedNv12).not.toBeNull();
    expect(parsedNv12?.stream).toBe("local");
    expect(parsedNv12?.format).toBe("nv12");
    expect(parsedNv12?.width).toBe(4);
    expect(parsedNv12?.height).toBe(4);
    expect(parsedNv12?.timestampMs).toBe(123456);
    expect(parsedNv12?.payload.byteLength).toBe(24);

    const h264Payload = new Uint8Array([0, 0, 0, 1, 0x67, 0x42, 0xe0, 0x1f]);
    const h264Packet = buildWirePacket({
      stream: 0,
      format: 2,
      flags: VIDEO_WIRE_FLAG_KEYFRAME,
      width: 1280,
      height: 720,
      timestampMs: 999,
      payload: h264Payload,
    });
    const parsedH264 = parseVideoWireFrame(h264Packet);
    expect(parsedH264?.stream).toBe("remote");
    expect(parsedH264?.format).toBe("h264");
    expect(parsedH264?.isKeyframe).toBe(true);
    expect(parsedH264?.payload.byteLength).toBe(8);

    // Reject truncated header, bad magic, odd YUV dims, oversized dims, mismatched YUV payload.
    expect(parseVideoWireFrame(new Uint8Array(8))).toBeNull();
    expect(
      parseVideoWireFrame(
        buildWirePacket({
          magic0: 0x00,
          stream: 0,
          format: 0,
          width: 4,
          height: 4,
          timestampMs: 0,
          payload: nv12Payload,
        }),
      ),
    ).toBeNull();
    expect(
      parseVideoWireFrame(
        buildWirePacket({
          stream: 0,
          format: 0,
          width: 3,
          height: 4,
          timestampMs: 0,
          payload: new Uint8Array(18),
        }),
      ),
    ).toBeNull();
    expect(
      parseVideoWireFrame(
        buildWirePacket({
          stream: 0,
          format: 0,
          width: MAX_VIDEO_FRAME_DIM + 2,
          height: 4,
          timestampMs: 0,
          payload: new Uint8Array(24),
        }),
      ),
    ).toBeNull();
    expect(
      parseVideoWireFrame(
        buildWirePacket({
          stream: 0,
          format: 0,
          width: 4,
          height: 4,
          timestampMs: 0,
          payload: new Uint8Array(10),
        }),
      ),
    ).toBeNull();
    expect(
      parseVideoWireFrame(
        buildWirePacket({
          stream: 0,
          format: 2,
          width: 0,
          height: 0,
          timestampMs: 0,
          payload: new Uint8Array(0),
        }),
      ),
    ).toBeNull();
    expect(
      parseVideoWireFrame(
        buildWirePacket({
          stream: 0,
          format: 2,
          width: 1280,
          height: 720,
          timestampMs: 0,
          payload: new Uint8Array(MAX_VIDEO_WIRE_H264_BYTES + 1),
        }),
      ),
    ).toBeNull();
  });

  it("extracts AVC codec profile from Annex-B SPS and handles WebCodecs fallback + frame.close()", () => {
    const sps4 = new Uint8Array([0, 0, 0, 1, 0x67, 0x64, 0x00, 0x28, 0xac]);
    expect(extractAvcCodecFromAnnexB(sps4)).toBe("avc1.640028");
    const sps3 = new Uint8Array([0, 0, 1, 0x27, 0x42, 0xe0, 0x1f]);
    expect(extractAvcCodecFromAnnexB(sps3)).toBe("avc1.42e01f");
    expect(extractAvcCodecFromAnnexB(new Uint8Array([0, 0, 0, 1, 0x65, 0x88]))).toBe("avc1.42001f");

    const origVideoDecoder = globalThis.VideoDecoder;
    const origEncodedChunk = globalThis.EncodedVideoChunk;

    let decodedCalls = 0;
    let closedFrames = 0;
    let fallbackCount = 0;
    const hooks: {
      errorCb: ((err: DOMException) => void) | null;
      outputCb: ((frame: VideoFrame) => void) | null;
    } = { errorCb: null, outputCb: null };

    class MockEncodedVideoChunk {
      type: string;
      timestamp: number;
      data: Uint8Array;
      constructor(init: { type: string; timestamp: number; data: Uint8Array }) {
        this.type = init.type;
        this.timestamp = init.timestamp;
        this.data = init.data;
      }
    }

    class MockVideoDecoder {
      state = "unconfigured";
      decodeQueueSize = 0;
      constructor(init: {
        output: (frame: VideoFrame) => void;
        error: (err: DOMException) => void;
      }) {
        hooks.outputCb = init.output;
        hooks.errorCb = init.error;
      }
      configure() {
        this.state = "configured";
      }
      decode() {
        decodedCalls += 1;
        hooks.outputCb?.({
          displayWidth: 640,
          displayHeight: 360,
          codedWidth: 640,
          codedHeight: 360,
          close: () => {
            closedFrames += 1;
          },
        } as unknown as VideoFrame);
      }
      close() {
        this.state = "closed";
      }
    }

    Object.assign(globalThis, {
      VideoDecoder: MockVideoDecoder,
      EncodedVideoChunk: MockEncodedVideoChunk,
    });

    try {
      let renderedFrames = 0;
      const dec = new WebCodecsH264Decoder({
        onFrame: () => {
          renderedFrames += 1;
        },
        onFallbackRequired: () => {
          fallbackCount += 1;
        },
      });

      // Delta before keyframe is silently dropped.
      dec.decode(new Uint8Array([0, 0, 0, 1, 0x41, 0x9a]), false, 10);
      expect(decodedCalls).toBe(0);

      // Keyframe configures and decodes; frame.close() always runs.
      dec.decode(sps4, true, 20);
      expect(decodedCalls).toBe(1);
      expect(renderedFrames).toBe(1);
      expect(closedFrames).toBe(1);

      // Runtime decoder error triggers fallback exactly once.
      hooks.errorCb?.(new DOMException("hw decoder lost"));
      hooks.errorCb?.(new DOMException("duplicate error"));
      expect(fallbackCount).toBe(1);
      dec.dispose();

      // Even if onFrame throws, VideoFrame.close() still executes in finally.
      let throwClosed = 0;
      const decThrow = new WebCodecsH264Decoder({
        onFrame: () => {
          throw new Error("simulated render error");
        },
        onFallbackRequired: () => {
          throwClosed += 1;
        },
      });
      decThrow.decode(sps4, true, 30);
      expect(closedFrames).toBe(2);
      expect(throwClosed).toBe(1);
      decThrow.dispose();
    } finally {
      Object.assign(globalThis, {
        VideoDecoder: origVideoDecoder,
        EncodedVideoChunk: origEncodedChunk,
      });
    }
  });

  it("hides in-app VideoCallPip when native PiP window is open and resolves audio/video PiP layout", () => {
    expect(
      isVideoCallPipVisible({
        phase: "active",
        isPip: true,
        pipDismissed: false,
        isVideo: true,
        isCameraEnabled: true,
        nativePipOpen: true,
      }),
    ).toBe(false);

    expect(
      resolveCallPipLayoutMode({
        isVideo: false,
        isCameraEnabled: false,
        hasRemoteVideo: false,
      }),
    ).toBe("audio");

    expect(
      resolveCallPipLayoutMode({
        isVideo: false,
        isCameraEnabled: true,
        hasRemoteVideo: false,
      }),
    ).toBe("video");

    expect(
      resolveCallPipLayoutMode({
        isVideo: false,
        isCameraEnabled: false,
        hasRemoteVideo: true,
      }),
    ).toBe("video");

    expect(resolveCallPipWindowSize("audio", false)).toEqual(CALL_PIP_SIZES.audio);
    expect(resolveCallPipWindowSize("audio", true)).toEqual(CALL_PIP_SIZES.audio);
    expect(resolveCallPipWindowSize("video", false)).toEqual(CALL_PIP_SIZES.video);
    expect(resolveCallPipWindowSize("video", true)).toEqual(CALL_PIP_SIZES.videoExpanded);

    useCallStore.getState().resetCall();
    useCallStore.getState().setPipFullView(true);
    useCallStore.getState().setNativePipOpen(true);
    expect(useCallStore.getState().nativePipOpen).toBe(true);
    expect(useCallStore.getState().pipFullView).toBe(false);

    useCallStore.getState().applyCallState({
      phase: "idle",
      call_id: null,
      peer_id: null,
      peer_name: null,
      peer_avatar: null,
      is_incoming: false,
      is_muted: false,
      is_held: false,
      is_video: false,
      is_camera_enabled: false,
      is_screen_sharing: false,
      peer_muted: false,
      started_at_ms: null,
      end_reason: null,
    });
    expect(useCallStore.getState().nativePipOpen).toBe(false);
  });
});
