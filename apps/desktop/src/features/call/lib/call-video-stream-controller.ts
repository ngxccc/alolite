import type {
  CallVideoDecoder,
  CallVideoRenderer,
  CallVideoStreamControllerDeps,
  CallVideoStreamControllerOptions,
  CallVideoStreamState,
  CallVideoSurfaceFlags,
} from "@/features/call/lib/call-video-stream-controller.types";
import { parseVideoWireFrame } from "@/features/call/lib/video-wire";
import {
  isWebCodecsH264Supported,
  WebCodecsH264Decoder,
} from "@/features/call/lib/webcodecs-h264-decoder";
import { WebGlYuvRenderer } from "@/features/call/lib/webgl-yuv-renderer";
import { getIpcClient } from "@/shared/api/ipc";

const DEFAULT_DEPS: CallVideoStreamControllerDeps = {
  createRenderer: (canvas) => new WebGlYuvRenderer(canvas),
  createDecoder: (options) => new WebCodecsH264Decoder(options),
  isH264Supported: isWebCodecsH264Supported,
  subscribeStream: (
    ...args: Parameters<ReturnType<typeof getIpcClient>["subscribeCallVideoStream"]>
  ) => getIpcClient().subscribeCallVideoStream(...args),
  disablePassthrough: () => getIpcClient().setCallVideoPassthrough(false),
  parseFrame: parseVideoWireFrame,
};

export function deriveCallVideoSurfaceFlags(state: CallVideoStreamState): CallVideoSurfaceFlags {
  const activeLocalVideo = state.isCameraEnabled && state.hasLocalVideo;
  const hasMainVideo = state.hasRemoteVideo || activeLocalVideo;
  const showLocalCornerPip = state.hasRemoteVideo && activeLocalVideo;
  return {
    activeLocalVideo,
    hasMainVideo,
    showLocalCornerPip,
  };
}

/**
 * Owns the imperative binary call video pipeline (ADR-0017):
 * - WebCodecs H.264 probe, hardware decode, and automatic YUV passthrough fallback
 * - Binary wire-frame parsing and stream routing between main and local PiP WebGL canvases
 * - Edge-triggered remote/local video presence notifications (zero per-frame React re-renders)
 * - Abort-safe async subscription and deterministic GPU/decoder teardown
 */
export class CallVideoStreamController {
  private readonly deps: CallVideoStreamControllerDeps;
  private readonly mainCanvas: HTMLCanvasElement | null;
  private readonly localCanvas: HTMLCanvasElement | null;
  private readonly onVideoStreamActive: (isLocal: boolean, active: boolean) => void;
  private readonly logContext: string;

  private isCameraEnabled: boolean;
  private hasRemoteVideo: boolean;
  private hasLocalVideo: boolean;

  private abort: AbortController | null = null;
  private unsubscribe: (() => void) | null = null;
  private mainRenderer: CallVideoRenderer | null = null;
  private localRenderer: CallVideoRenderer | null = null;
  private decoder: CallVideoDecoder | null = null;
  private disposed = false;

  constructor(options: CallVideoStreamControllerOptions) {
    this.deps = { ...DEFAULT_DEPS, ...options.deps };
    this.mainCanvas = options.mainCanvas;
    this.localCanvas = options.localCanvas;
    this.isCameraEnabled = options.initialState.isCameraEnabled;
    this.hasRemoteVideo = options.initialState.hasRemoteVideo;
    this.hasLocalVideo = options.initialState.hasLocalVideo;
    this.onVideoStreamActive = options.onVideoStreamActive;
    this.logContext = options.logContext ?? "call-video";
  }

  syncState(state: CallVideoStreamState): void {
    this.isCameraEnabled = state.isCameraEnabled;
    this.hasRemoteVideo = state.hasRemoteVideo;
    this.hasLocalVideo = state.hasLocalVideo;
  }

  start(): void {
    if (this.disposed || this.abort) {
      return;
    }

    const abort = new AbortController();
    this.abort = abort;
    const isAborted = (): boolean => abort.signal.aborted;

    this.mainRenderer = this.mainCanvas ? this.deps.createRenderer(this.mainCanvas) : null;
    this.localRenderer = this.localCanvas ? this.deps.createRenderer(this.localCanvas) : null;

    this.decoder = this.deps.createDecoder({
      onFrame: (videoFrame) => {
        if (isAborted()) {
          return;
        }
        this.markRemoteActive();
        this.mainRenderer?.drawVideoFrame(videoFrame);
      },
      onFallbackRequired: () => {
        if (isAborted()) {
          return;
        }
        void this.deps.disablePassthrough().catch((err) => {
          console.warn(`Failed to disable H.264 passthrough in ${this.logContext}:`, err);
        });
      },
    });

    void (async () => {
      const preferH264 = await this.deps.isH264Supported();
      if (isAborted()) {
        return;
      }
      try {
        const unsub = await this.deps.subscribeStream(preferH264, (bytes) => {
          if (isAborted()) {
            return;
          }
          this.handleBytes(bytes);
        });
        if (isAborted()) {
          unsub();
        } else {
          this.unsubscribe = unsub;
        }
      } catch (err) {
        console.error(`Failed to subscribe to binary video stream in ${this.logContext}:`, err);
      }
    })();
  }

  handleBytes(bytes: Uint8Array): void {
    if (this.disposed || this.abort?.signal.aborted) {
      return;
    }
    const frame = this.deps.parseFrame(bytes);
    if (!frame) {
      return;
    }

    if (frame.stream === "local") {
      if (!this.isCameraEnabled) {
        return;
      }
      if (frame.format !== "i420" && frame.format !== "nv12") {
        return;
      }
      if (!this.hasLocalVideo) {
        this.hasLocalVideo = true;
        this.onVideoStreamActive(true, true);
      }
      const target = this.hasRemoteVideo ? this.localRenderer : this.mainRenderer;
      target?.drawYuv(frame.format, frame.width, frame.height, frame.payload);
      return;
    }

    if (frame.format === "h264") {
      this.decoder?.decode(frame.payload, frame.isKeyframe, frame.timestampMs);
      return;
    }

    this.markRemoteActive();
    this.mainRenderer?.drawYuv(frame.format, frame.width, frame.height, frame.payload);
  }

  dispose(): void {
    if (this.disposed) {
      return;
    }
    this.disposed = true;
    this.abort?.abort();
    this.abort = null;
    this.unsubscribe?.();
    this.unsubscribe = null;
    this.decoder?.dispose();
    this.decoder = null;
    this.mainRenderer?.dispose();
    this.mainRenderer = null;
    this.localRenderer?.dispose();
    this.localRenderer = null;
  }

  private markRemoteActive(): void {
    if (!this.hasRemoteVideo) {
      this.hasRemoteVideo = true;
      this.onVideoStreamActive(false, true);
    }
  }
}
