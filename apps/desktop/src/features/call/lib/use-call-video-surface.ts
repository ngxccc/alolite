import { type RefObject, useEffect, useRef } from "react";
import {
  CallVideoStreamController,
  deriveCallVideoSurfaceFlags,
} from "@/features/call/lib/call-video-stream-controller";
import type { CallVideoSurfaceFlags } from "@/features/call/lib/call-video-stream-controller.types";
import { useCallStore } from "@/stores";

interface UseCallVideoSurfaceOptions {
  active: boolean;
  callId: number | null;
  logContext?: string;
}

interface UseCallVideoSurfaceResult extends CallVideoSurfaceFlags {
  canvasRef: RefObject<HTMLCanvasElement | null>;
  localCanvasRef: RefObject<HTMLCanvasElement | null>;
}

/**
 * Thin React adapter around `CallVideoStreamController` shared by the in-app
 * `VideoCallPip` overlay and the standalone native `CallPipWindow`.
 */
export function useCallVideoSurface({
  active,
  callId,
  logContext,
}: UseCallVideoSurfaceOptions): UseCallVideoSurfaceResult {
  const isCameraEnabled = useCallStore((s) => s.isCameraEnabled);
  const hasRemoteVideo = useCallStore((s) => s.hasRemoteVideo);
  const hasLocalVideo = useCallStore((s) => s.hasLocalVideo);
  const setVideoStreamActive = useCallStore((s) => s.setVideoStreamActive);

  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const localCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const controllerRef = useRef<CallVideoStreamController | null>(null);
  const latestStateRef = useRef({ isCameraEnabled, hasRemoteVideo, hasLocalVideo });

  latestStateRef.current = { isCameraEnabled, hasRemoteVideo, hasLocalVideo };

  useEffect(() => {
    controllerRef.current?.syncState({
      isCameraEnabled,
      hasRemoteVideo,
      hasLocalVideo,
    });
  }, [isCameraEnabled, hasRemoteVideo, hasLocalVideo]);

  useEffect(() => {
    if (!active) {
      return;
    }

    const controller = new CallVideoStreamController({
      mainCanvas: canvasRef.current,
      localCanvas: localCanvasRef.current,
      initialState: latestStateRef.current,
      onVideoStreamActive: setVideoStreamActive,
      logContext,
    });
    controllerRef.current = controller;
    controller.start();

    return () => {
      if (controllerRef.current === controller) {
        controllerRef.current = null;
      }
      controller.dispose();
    };
  }, [active, callId, setVideoStreamActive, logContext]);

  const flags = deriveCallVideoSurfaceFlags({
    isCameraEnabled,
    hasRemoteVideo,
    hasLocalVideo,
  });

  return {
    canvasRef,
    localCanvasRef,
    ...flags,
  };
}
