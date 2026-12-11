import type { ParsedVideoWireFrame } from "@/features/call/lib/video-wire";
import type { WebCodecsH264DecoderOptions } from "@/features/call/lib/webcodecs-h264-decoder";

export interface CallVideoRenderer {
  drawYuv(format: "i420" | "nv12", width: number, height: number, payload: Uint8Array): void;
  drawVideoFrame(frame: VideoFrame): void;
  dispose(): void;
}

export interface CallVideoDecoder {
  decode(annexB: Uint8Array, isKeyframe: boolean, timestampMs: number): void;
  dispose(): void;
}

export interface CallVideoStreamState {
  isCameraEnabled: boolean;
  hasRemoteVideo: boolean;
  hasLocalVideo: boolean;
}

export interface CallVideoSurfaceFlags {
  activeLocalVideo: boolean;
  hasMainVideo: boolean;
  showLocalCornerPip: boolean;
}

export interface CallVideoStreamControllerDeps {
  createRenderer: (canvas: HTMLCanvasElement) => CallVideoRenderer;
  createDecoder: (options: WebCodecsH264DecoderOptions) => CallVideoDecoder;
  isH264Supported: () => Promise<boolean>;
  subscribeStream: (
    preferH264: boolean,
    onFrame: (bytes: Uint8Array) => void,
  ) => Promise<() => void>;
  disablePassthrough: () => Promise<void>;
  parseFrame: (bytes: Uint8Array) => ParsedVideoWireFrame | null;
}

export interface CallVideoStreamControllerOptions {
  mainCanvas: HTMLCanvasElement | null;
  localCanvas: HTMLCanvasElement | null;
  initialState: CallVideoStreamState;
  onVideoStreamActive: (isLocal: boolean, active: boolean) => void;
  logContext?: string;
  deps?: Partial<CallVideoStreamControllerDeps>;
}
