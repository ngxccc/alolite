import { useEffect, useRef } from "react";
import {
  Expand,
  ExternalLink,
  Maximize2,
  Mic,
  MicOff,
  Minimize2,
  PhoneOff,
  Shrink,
  Video,
  VideoOff,
  X,
} from "lucide-react";
import { parseVideoWireFrame } from "@/features/call/lib/video-wire";
import {
  isWebCodecsH264Supported,
  WebCodecsH264Decoder,
} from "@/features/call/lib/webcodecs-h264-decoder";
import { WebGlYuvRenderer } from "@/features/call/lib/webgl-yuv-renderer";
import {
  endCall,
  openCallPipWindow,
  setCallCameraEnabled,
  setCallMuted,
  setCallVideoPassthrough,
  subscribeCallVideoStream,
} from "@/shared/commands";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import { UserAvatar } from "@/shared/ui/user-avatar";
import { formatCallDuration } from "@/shared/utils/text";
import { useCallStore, useMediaCacheStore, useUIStore } from "@/stores";

export function isVideoCallPipVisible(state: {
  phase: string;
  isPip: boolean;
  pipDismissed: boolean;
  isVideo: boolean;
  isCameraEnabled: boolean;
  nativePipOpen?: boolean;
}): boolean {
  if (state.phase === "idle" || state.phase === "incoming_ringing" || state.nativePipOpen) {
    return false;
  }
  if (state.isPip) {
    return true;
  }
  return !state.pipDismissed && (state.isVideo || state.isCameraEnabled);
}

interface VideoCallPipProps {
  elapsedSecs: number;
}

export function VideoCallPip({ elapsedSecs }: VideoCallPipProps) {
  const phase = useCallStore((s) => s.phase);
  const callId = useCallStore((s) => s.callId);
  const peerId = useCallStore((s) => s.peerId);
  const peerName = useCallStore((s) => s.peerName);
  const peerAvatar = useCallStore((s) => s.peerAvatar);
  const isMuted = useCallStore((s) => s.isMuted);
  const isVideo = useCallStore((s) => s.isVideo);
  const isCameraEnabled = useCallStore((s) => s.isCameraEnabled);
  const isPip = useCallStore((s) => s.isPip);
  const pipDismissed = useCallStore((s) => s.pipDismissed);
  const pipExpanded = useCallStore((s) => s.pipExpanded);
  const pipFullView = useCallStore((s) => s.pipFullView);
  const nativePipOpen = useCallStore((s) => s.nativePipOpen);
  const hasRemoteVideo = useCallStore((s) => s.hasRemoteVideo);
  const hasLocalVideo = useCallStore((s) => s.hasLocalVideo);
  const setPip = useCallStore((s) => s.setPip);
  const setPipExpanded = useCallStore((s) => s.setPipExpanded);
  const setPipFullView = useCallStore((s) => s.setPipFullView);
  const setNativePipOpen = useCallStore((s) => s.setNativePipOpen);
  const setVideoStreamActive = useCallStore((s) => s.setVideoStreamActive);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const localCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const isCameraEnabledRef = useRef(isCameraEnabled);
  const hasRemoteVideoRef = useRef(hasRemoteVideo);
  const hasLocalVideoRef = useRef(hasLocalVideo);
  const avatarSrc = useMediaCacheStore((s) =>
    peerAvatar ? (s.mediaCache[peerAvatar] ?? peerAvatar) : null,
  );
  const showToast = useUIStore((s) => s.showToast);

  isCameraEnabledRef.current = isCameraEnabled;
  hasRemoteVideoRef.current = hasRemoteVideo;
  hasLocalVideoRef.current = hasLocalVideo;

  const visible = isVideoCallPipVisible({
    phase,
    isPip,
    pipDismissed,
    isVideo,
    isCameraEnabled,
    nativePipOpen,
  });

  const activeLocalVideo = isCameraEnabled && hasLocalVideo;
  const hasMainVideo = hasRemoteVideo || activeLocalVideo;
  const showLocalCornerPip = hasRemoteVideo && activeLocalVideo;

  useEffect(() => {
    if (!visible) {
      return;
    }

    const abort = new AbortController();
    const isAborted = (): boolean => abort.signal.aborted;
    let unsubscribe: (() => void) | null = null;
    const mainRenderer = canvasRef.current ? new WebGlYuvRenderer(canvasRef.current) : null;
    const localRenderer = localCanvasRef.current
      ? new WebGlYuvRenderer(localCanvasRef.current)
      : null;

    const decoder = new WebCodecsH264Decoder({
      onFrame: (videoFrame) => {
        if (isAborted()) {
          return;
        }
        if (!hasRemoteVideoRef.current) {
          hasRemoteVideoRef.current = true;
          setVideoStreamActive(false, true);
        }
        mainRenderer?.drawVideoFrame(videoFrame);
      },
      onFallbackRequired: () => {
        if (isAborted()) {
          return;
        }
        void setCallVideoPassthrough(false).catch((err) => {
          console.warn("Failed to disable H.264 passthrough:", err);
        });
      },
    });

    void (async () => {
      const preferH264 = await isWebCodecsH264Supported();
      if (isAborted()) {
        return;
      }
      try {
        const unsub = await subscribeCallVideoStream(preferH264, (bytes) => {
          if (isAborted()) {
            return;
          }
          const frame = parseVideoWireFrame(bytes);
          if (!frame) {
            return;
          }
          if (frame.stream === "local") {
            if (!isCameraEnabledRef.current) {
              return;
            }
            if (frame.format !== "i420" && frame.format !== "nv12") {
              return;
            }
            if (!hasLocalVideoRef.current) {
              hasLocalVideoRef.current = true;
              setVideoStreamActive(true, true);
            }
            const target = hasRemoteVideoRef.current ? localRenderer : mainRenderer;
            target?.drawYuv(frame.format, frame.width, frame.height, frame.payload);
            return;
          }

          if (frame.format === "h264") {
            decoder.decode(frame.payload, frame.isKeyframe, frame.timestampMs);
          } else {
            if (!hasRemoteVideoRef.current) {
              hasRemoteVideoRef.current = true;
              setVideoStreamActive(false, true);
            }
            mainRenderer?.drawYuv(frame.format, frame.width, frame.height, frame.payload);
          }
        });
        if (isAborted()) {
          unsub();
        } else {
          unsubscribe = unsub;
        }
      } catch (err) {
        console.error("Failed to subscribe to binary call video stream:", err);
      }
    })();

    return () => {
      abort.abort();
      unsubscribe?.();
      decoder.dispose();
      mainRenderer?.dispose();
      localRenderer?.dispose();
    };
  }, [visible, callId, setVideoStreamActive]);

  useEffect(() => {
    if (!visible || !pipFullView) {
      return;
    }
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setPipFullView(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [visible, pipFullView, setPipFullView]);

  if (!visible) {
    return null;
  }

  const displayName = peerName || peerId || "Người dùng Zalo";
  const controlsReady = phase === "active" || phase === "connecting";

  const handleToggleCamera = async () => {
    try {
      await setCallCameraEnabled(!isCameraEnabled);
    } catch (err) {
      console.error("Failed to toggle camera:", err);
      showToast("Không thể bật/tắt camera", "error");
    }
  };

  const handleToggleMute = async () => {
    try {
      await setCallMuted(!isMuted);
    } catch (err) {
      console.error("Failed to toggle mute:", err);
      showToast("Không thể đổi trạng thái mic", "error");
    }
  };

  const handlePopOutNativePip = async () => {
    try {
      await openCallPipWindow(true);
      setNativePipOpen(true);
    } catch (err) {
      console.error("Failed to open native call PiP window:", err);
      showToast("Không thể tách cửa sổ cuộc gọi nổi", "error");
    }
  };

  const handleEndCall = async () => {
    try {
      await endCall();
    } catch (err) {
      console.error("Failed to end call:", err);
      showToast("Không thể kết thúc cuộc gọi", "error");
    }
  };

  return (
    <>
      {pipFullView ? (
        <div className="fixed inset-0 z-40 bg-black/75 backdrop-blur-xs" aria-hidden="true" />
      ) : null}
      <aside
        aria-label="Cửa sổ video nổi"
        className={
          pipFullView
            ? "fixed inset-4 z-50 flex flex-col overflow-hidden rounded-2xl border border-border bg-black shadow-2xl"
            : `fixed right-4 bottom-4 z-40 flex max-w-[calc(100vw-2rem)] flex-col overflow-hidden rounded-xl border border-border bg-background/95 shadow-2xl backdrop-blur-sm transition-[width] duration-150 ${
                pipExpanded ? "w-96" : "w-72"
              }`
        }
      >
        <div
          onDoubleClick={() => setPipFullView(!pipFullView)}
          className={
            pipFullView
              ? "relative flex flex-1 flex-col items-center justify-center overflow-hidden bg-black px-4"
              : `relative flex flex-col items-center justify-center overflow-hidden px-3 transition-[height] duration-150 ${
                  hasMainVideo ? "bg-black" : "bg-muted/60"
                } ${pipExpanded ? "h-56" : "h-40"}`
          }
        >
          <canvas
            ref={canvasRef}
            className={`absolute inset-0 h-full w-full object-contain ${
              hasRemoteVideo ? "" : "-scale-x-100"
            } ${hasMainVideo ? "" : "hidden"}`}
            aria-label={hasRemoteVideo ? "Luồng video đối phương" : "Camera của bạn"}
          />

          {!hasMainVideo ? (
            <UserAvatar
              id={peerId ?? "pip-peer"}
              name={displayName}
              avatarUrl={avatarSrc}
              isGroup={false}
              size={pipFullView ? 96 : pipExpanded ? 64 : 56}
            />
          ) : null}

          <canvas
            ref={localCanvasRef}
            className={`absolute z-20 -scale-x-100 rounded-md border border-white/30 object-cover shadow-md ${
              pipFullView ? "right-4 bottom-4 h-32 w-48" : "right-2 bottom-2 h-14 w-20"
            } ${showLocalCornerPip ? "" : "hidden"}`}
            aria-label="Camera của bạn"
          />

          <div
            className={
              hasMainVideo
                ? "absolute inset-x-0 bottom-0 z-10 flex flex-col items-center bg-linear-to-t from-black/75 via-black/40 to-transparent px-3 pt-4 pb-2 text-white"
                : "mt-2 flex max-w-full flex-col items-center"
            }
          >
            <div className="max-w-full truncate text-xs font-semibold">{displayName}</div>
            <div
              className={`text-[11px] tabular-nums ${
                hasMainVideo ? "text-white/80" : "text-muted-foreground"
              }`}
            >
              {phase === "active" ? formatCallDuration(elapsedSecs) : "Đang kết nối video…"}
            </div>
          </div>

          <div className="absolute top-2 left-2 z-10 flex flex-wrap gap-1">
            {isCameraEnabled ? (
              <Badge variant="secondary" className="h-5 px-1.5 text-[10px]">
                Camera đang bật
              </Badge>
            ) : null}
          </div>

          <div className="absolute top-1.5 right-1.5 z-10 flex items-center gap-0.5">
            {!pipFullView ? (
              <Button
                type="button"
                variant="ghost"
                size="icon"
                aria-label={pipExpanded ? "Thu gọn cửa sổ video" : "Mở rộng cửa sổ video"}
                className="h-7 w-7"
                onClick={() => setPipExpanded(!pipExpanded)}
              >
                {pipExpanded ? (
                  <Minimize2 className="h-3.5 w-3.5" aria-hidden="true" />
                ) : (
                  <Maximize2 className="h-3.5 w-3.5" aria-hidden="true" />
                )}
              </Button>
            ) : null}
            <Button
              type="button"
              variant="ghost"
              size="icon"
              aria-label={pipFullView ? "Thoát toàn màn hình" : "Xem toàn màn hình"}
              className="h-7 w-7"
              onClick={() => setPipFullView(!pipFullView)}
            >
              {pipFullView ? (
                <Shrink className="h-3.5 w-3.5" aria-hidden="true" />
              ) : (
                <Expand className="h-3.5 w-3.5" aria-hidden="true" />
              )}
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              aria-label="Tách ra cửa sổ nổi ngoài ứng dụng"
              title="Tách ra cửa sổ nổi ngoài ứng dụng"
              className="h-7 w-7"
              onClick={() => void handlePopOutNativePip()}
            >
              <ExternalLink className="h-3.5 w-3.5" aria-hidden="true" />
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              aria-label="Ẩn cửa sổ video nổi"
              className="h-7 w-7"
              onClick={() => setPip(false)}
            >
              <X className="h-3.5 w-3.5" aria-hidden="true" />
            </Button>
          </div>
        </div>

        <div className="flex items-center justify-center gap-1.5 border-t border-border bg-card px-2.5 py-2">
          <Button
            type="button"
            variant={isMuted ? "secondary" : "ghost"}
            size="icon"
            aria-label={isMuted ? "Bật mic" : "Tắt mic"}
            aria-pressed={isMuted}
            disabled={!controlsReady}
            className="h-8 w-8"
            onClick={() => void handleToggleMute()}
          >
            {isMuted ? (
              <MicOff className="h-4 w-4 text-destructive" aria-hidden="true" />
            ) : (
              <Mic className="h-4 w-4" aria-hidden="true" />
            )}
          </Button>

          <Button
            type="button"
            variant={isCameraEnabled ? "secondary" : "ghost"}
            size="icon"
            aria-label={isCameraEnabled ? "Tắt camera" : "Bật camera"}
            aria-pressed={isCameraEnabled}
            disabled={!controlsReady}
            className="h-8 w-8"
            onClick={() => void handleToggleCamera()}
          >
            {isCameraEnabled ? (
              <Video className="h-4 w-4 text-primary" aria-hidden="true" />
            ) : (
              <VideoOff className="h-4 w-4" aria-hidden="true" />
            )}
          </Button>

          <Button
            type="button"
            variant="destructive"
            size="icon"
            aria-label="Kết thúc cuộc gọi"
            className="h-8 w-8"
            onClick={() => void handleEndCall()}
          >
            <PhoneOff className="h-4 w-4" aria-hidden="true" />
          </Button>
        </div>
      </aside>
    </>
  );
}
