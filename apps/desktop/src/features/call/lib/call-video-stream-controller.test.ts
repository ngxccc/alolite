import { describe, expect, it } from "bun:test";
import {
  CallVideoStreamController,
  deriveCallVideoSurfaceFlags,
} from "@/features/call/lib/call-video-stream-controller";
import type {
  CallVideoDecoder,
  CallVideoRenderer,
} from "@/features/call/lib/call-video-stream-controller.types";
import {
  VIDEO_WIRE_FLAG_KEYFRAME,
  VIDEO_WIRE_HEADER_LEN,
  VIDEO_WIRE_MAGIC_0,
  VIDEO_WIRE_MAGIC_1,
  VIDEO_WIRE_VERSION,
} from "@/features/call/lib/video-wire";
import type { WebCodecsH264DecoderOptions } from "@/features/call/lib/webcodecs-h264-decoder";

function buildWirePacket(opts: {
  stream: 0 | 1;
  format: 0 | 1 | 2;
  flags?: number;
  width: number;
  height: number;
  timestampMs: number;
  payload: Uint8Array;
}): Uint8Array {
  const buf = new Uint8Array(VIDEO_WIRE_HEADER_LEN + opts.payload.byteLength);
  buf[0] = VIDEO_WIRE_MAGIC_0;
  buf[1] = VIDEO_WIRE_MAGIC_1;
  buf[2] = VIDEO_WIRE_VERSION;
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

function createMockRenderer(): CallVideoRenderer & {
  yuvCalls: { format: "i420" | "nv12"; width: number; height: number }[];
  videoFrames: VideoFrame[];
  disposed: boolean;
} {
  const state = {
    yuvCalls: [] as { format: "i420" | "nv12"; width: number; height: number }[],
    videoFrames: [] as VideoFrame[],
    disposed: false,
    drawYuv(format: "i420" | "nv12", width: number, height: number) {
      state.yuvCalls.push({ format, width, height });
    },
    drawVideoFrame(frame: VideoFrame) {
      state.videoFrames.push(frame);
    },
    dispose() {
      state.disposed = true;
    },
  };
  return state;
}

function createNoopDecoder(): CallVideoDecoder {
  return {
    decode() {
      return undefined;
    },
    dispose() {
      return undefined;
    },
  };
}

function createFakeCanvas(): HTMLCanvasElement {
  return {} as HTMLCanvasElement;
}

async function flushMicrotasks(): Promise<void> {
  await Promise.resolve();
  await Promise.resolve();
}

describe("CallVideoStreamController", () => {
  it("routes local YUV frames to main canvas first, then to local corner canvas once remote video arrives", async () => {
    const mainCanvas = createFakeCanvas();
    const localCanvas = createFakeCanvas();
    const mainRenderer = createMockRenderer();
    const localRenderer = createMockRenderer();
    const activations: { isLocal: boolean; active: boolean }[] = [];
    let emitBytes: ((bytes: Uint8Array) => void) | null = null;
    let unsubscribed = false;

    const controller = new CallVideoStreamController({
      mainCanvas,
      localCanvas,
      initialState: {
        isCameraEnabled: true,
        hasRemoteVideo: false,
        hasLocalVideo: false,
      },
      onVideoStreamActive: (isLocal, active) => {
        activations.push({ isLocal, active });
      },
      deps: {
        createRenderer: (canvas) => (canvas === mainCanvas ? mainRenderer : localRenderer),
        createDecoder: createNoopDecoder,
        isH264Supported: () => Promise.resolve(false),
        subscribeStream: (preferH264, onFrame) => {
          expect(preferH264).toBe(false);
          emitBytes = onFrame;
          return Promise.resolve(() => {
            unsubscribed = true;
          });
        },
        disablePassthrough: () => Promise.resolve(),
      },
    });

    controller.start();
    await flushMicrotasks();

    const yuvPayload = new Uint8Array((4 * 4 * 3) / 2).fill(0x42);
    const localNv12 = buildWirePacket({
      stream: 1,
      format: 1,
      width: 4,
      height: 4,
      timestampMs: 10,
      payload: yuvPayload,
    });
    const remoteI420 = buildWirePacket({
      stream: 0,
      format: 0,
      width: 4,
      height: 4,
      timestampMs: 20,
      payload: yuvPayload,
    });

    // Local arrives before remote -> draws on main canvas, activates local once.
    emitBytes!(localNv12);
    emitBytes!(localNv12);
    expect(mainRenderer.yuvCalls).toHaveLength(2);
    expect(localRenderer.yuvCalls).toHaveLength(0);
    expect(activations).toEqual([{ isLocal: true, active: true }]);

    // Remote arrives -> draws on main canvas, activates remote once.
    emitBytes!(remoteI420);
    expect(mainRenderer.yuvCalls).toHaveLength(3);
    expect(activations).toEqual([
      { isLocal: true, active: true },
      { isLocal: false, active: true },
    ]);

    // Subsequent local frame routes to corner PiP canvas.
    emitBytes!(localNv12);
    expect(localRenderer.yuvCalls).toHaveLength(1);

    // Turning camera off drops local frames and resets local edge trigger when re-enabled.
    controller.syncState({
      isCameraEnabled: false,
      hasRemoteVideo: true,
      hasLocalVideo: false,
    });
    emitBytes!(localNv12);
    expect(localRenderer.yuvCalls).toHaveLength(1);

    controller.syncState({
      isCameraEnabled: true,
      hasRemoteVideo: true,
      hasLocalVideo: false,
    });
    emitBytes!(localNv12);
    expect(localRenderer.yuvCalls).toHaveLength(2);
    expect(activations).toEqual([
      { isLocal: true, active: true },
      { isLocal: false, active: true },
      { isLocal: true, active: true },
    ]);

    controller.dispose();
    expect(unsubscribed).toBe(true);
    expect(mainRenderer.disposed).toBe(true);
    expect(localRenderer.disposed).toBe(true);
  });

  it("decodes remote H.264 frames via WebCodecs and triggers passthrough fallback on error", async () => {
    const mainCanvas = createFakeCanvas();
    const mainRenderer = createMockRenderer();
    const activations: { isLocal: boolean; active: boolean }[] = [];
    const decodeCalls: { isKeyframe: boolean; timestampMs: number; size: number }[] = [];
    let decoderOptions: WebCodecsH264DecoderOptions | null = null;
    let decoderDisposed = false;
    let fallbackDisabledCount = 0;
    let emitBytes: ((bytes: Uint8Array) => void) | null = null;

    const controller = new CallVideoStreamController({
      mainCanvas,
      localCanvas: null,
      initialState: {
        isCameraEnabled: false,
        hasRemoteVideo: false,
        hasLocalVideo: false,
      },
      onVideoStreamActive: (isLocal, active) => {
        activations.push({ isLocal, active });
      },
      deps: {
        createRenderer: () => mainRenderer,
        createDecoder: (opts): CallVideoDecoder => {
          decoderOptions = opts;
          return {
            decode(annexB, isKeyframe, timestampMs) {
              decodeCalls.push({ isKeyframe, timestampMs, size: annexB.byteLength });
            },
            dispose() {
              decoderDisposed = true;
            },
          };
        },
        isH264Supported: () => Promise.resolve(true),
        subscribeStream: (preferH264, onFrame) => {
          expect(preferH264).toBe(true);
          emitBytes = onFrame;
          return Promise.resolve(() => undefined);
        },
        disablePassthrough: () => {
          fallbackDisabledCount += 1;
          return Promise.resolve();
        },
      },
    });

    controller.start();
    await flushMicrotasks();

    const h264Packet = buildWirePacket({
      stream: 0,
      format: 2,
      flags: VIDEO_WIRE_FLAG_KEYFRAME,
      width: 1280,
      height: 720,
      timestampMs: 500,
      payload: new Uint8Array([0, 0, 0, 1, 0x67, 0x42, 0xe0, 0x1f]),
    });

    emitBytes!(h264Packet);
    expect(decodeCalls).toEqual([{ isKeyframe: true, timestampMs: 500, size: 8 }]);
    expect(activations).toEqual([]);

    // Decoded VideoFrame triggers remote activation and draws to main renderer.
    const fakeFrame = { id: "vf-1" } as unknown as VideoFrame;
    decoderOptions!.onFrame(fakeFrame);
    expect(mainRenderer.videoFrames).toEqual([fakeFrame]);
    expect(activations).toEqual([{ isLocal: false, active: true }]);

    // Decoder fallback disables Rust H.264 passthrough.
    decoderOptions!.onFallbackRequired("codec unsupported");
    expect(fallbackDisabledCount).toBe(1);

    controller.dispose();
    expect(decoderDisposed).toBe(true);

    // Late callbacks after dispose are ignored.
    decoderOptions!.onFallbackRequired("late error");
    expect(fallbackDisabledCount).toBe(1);
  });

  it("immediately unsubscribes if disposed while async subscription is still pending", async () => {
    let resolveSub!: (unsub: () => void) => void;
    let lateUnsubCalls = 0;

    const controller = new CallVideoStreamController({
      mainCanvas: null,
      localCanvas: null,
      initialState: {
        isCameraEnabled: false,
        hasRemoteVideo: false,
        hasLocalVideo: false,
      },
      onVideoStreamActive: () => undefined,
      deps: {
        createDecoder: createNoopDecoder,
        isH264Supported: () => Promise.resolve(false),
        subscribeStream: () =>
          new Promise((resolve) => {
            resolveSub = resolve;
          }),
        disablePassthrough: () => Promise.resolve(),
      },
    });

    controller.start();
    await flushMicrotasks();

    // Dispose before subscribeStream resolves.
    controller.dispose();
    resolveSub(() => {
      lateUnsubCalls += 1;
    });
    await flushMicrotasks();

    expect(lateUnsubCalls).toBe(1);
  });

  it("derives surface visibility flags consistently for main video and local corner PiP", () => {
    expect(
      deriveCallVideoSurfaceFlags({
        isCameraEnabled: false,
        hasRemoteVideo: false,
        hasLocalVideo: true,
      }),
    ).toEqual({
      activeLocalVideo: false,
      hasMainVideo: false,
      showLocalCornerPip: false,
    });

    expect(
      deriveCallVideoSurfaceFlags({
        isCameraEnabled: true,
        hasRemoteVideo: false,
        hasLocalVideo: true,
      }),
    ).toEqual({
      activeLocalVideo: true,
      hasMainVideo: true,
      showLocalCornerPip: false,
    });

    expect(
      deriveCallVideoSurfaceFlags({
        isCameraEnabled: true,
        hasRemoteVideo: true,
        hasLocalVideo: true,
      }),
    ).toEqual({
      activeLocalVideo: true,
      hasMainVideo: true,
      showLocalCornerPip: true,
    });
  });
});
