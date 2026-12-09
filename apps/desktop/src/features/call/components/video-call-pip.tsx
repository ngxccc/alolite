import { useEffect, useRef } from "react";
import {
  Expand,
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
import { endCall, setCallCameraEnabled, setCallMuted } from "@/shared/commands";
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
}): boolean {
  if (state.phase === "idle" || state.phase === "incoming_ringing") {
    return false;
  }
  if (state.isPip) {
    return true;
  }
  return !state.pipDismissed && (state.isVideo || state.isCameraEnabled);
}

interface VideoFrameBuffer {
  width: number;
  height: number;
  bytes: Uint8ClampedArray<ArrayBuffer>;
  imageData: ImageData;
}

function drawRgbaFrameToCanvas(
  canvas: HTMLCanvasElement | null,
  frame: { width: number; height: number; rgba_b64: string } | null,
  frameBufRef: { current: VideoFrameBuffer | null },
) {
  if (!canvas || !frame) {
    return;
  }
  const { width, height, rgba_b64 } = frame;
  if (width <= 0 || height <= 0 || !rgba_b64) {
    return;
  }
  if (canvas.width !== width) {
    canvas.width = width;
  }
  if (canvas.height !== height) {
    canvas.height = height;
  }
  const ctx = canvas.getContext("2d");
  if (!ctx) {
    return;
  }
  try {
    const bin = window.atob(rgba_b64);
    const expected = width * height * 4;
    if (bin.length < expected) {
      return;
    }
    let buf = frameBufRef.current;
    if (!buf || buf.width !== width || buf.height !== height) {
      const bytes = new Uint8ClampedArray(new ArrayBuffer(expected));
      buf = { width, height, bytes, imageData: new ImageData(bytes, width, height) };
      frameBufRef.current = buf;
    }
    const { bytes, imageData } = buf;
    for (let i = 0; i < expected; i += 1) {
      bytes[i] = bin.charCodeAt(i);
    }
    ctx.putImageData(imageData, 0, 0);
  } catch {
    // Ignore malformed base64 frame
  }
}

interface VideoCallPipProps {
  elapsedSecs: number;
}

export function VideoCallPip({ elapsedSecs }: VideoCallPipProps) {
  const phase = useCallStore((s) => s.phase);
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
  const remoteVideoFrame = useCallStore((s) => s.remoteVideoFrame);
  const localVideoFrame = useCallStore((s) => s.localVideoFrame);
  const setPip = useCallStore((s) => s.setPip);
  const setPipExpanded = useCallStore((s) => s.setPipExpanded);
  const setPipFullView = useCallStore((s) => s.setPipFullView);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const localCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const frameBufRef = useRef<VideoFrameBuffer | null>(null);
  const localFrameBufRef = useRef<VideoFrameBuffer | null>(null);
  const avatarSrc = useMediaCacheStore((s) =>
    peerAvatar ? (s.mediaCache[peerAvatar] ?? peerAvatar) : null,
  );
  const showToast = useUIStore((s) => s.showToast);

  const visible = isVideoCallPipVisible({
    phase,
    isPip,
    pipDismissed,
    isVideo,
    isCameraEnabled,
  });

  const activeLocalFrame = isCameraEnabled ? localVideoFrame : null;
  const mainVideoFrame = remoteVideoFrame ?? activeLocalFrame;
  const showLocalCornerPip = Boolean(remoteVideoFrame && activeLocalFrame);

  useEffect(() => {
    if (!visible) {
      return;
    }
    drawRgbaFrameToCanvas(canvasRef.current, mainVideoFrame, frameBufRef);
  }, [visible, mainVideoFrame]);

  useEffect(() => {
    if (!visible || !showLocalCornerPip) {
      return;
    }
    drawRgbaFrameToCanvas(localCanvasRef.current, activeLocalFrame, localFrameBufRef);
  }, [visible, showLocalCornerPip, activeLocalFrame]);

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
                  mainVideoFrame ? "bg-black" : "bg-muted/60"
                } ${pipExpanded ? "h-56" : "h-40"}`
          }
        >
          {mainVideoFrame ? (
            <canvas
              ref={canvasRef}
              className={`absolute inset-0 h-full w-full object-contain ${
                remoteVideoFrame ? "" : "-scale-x-100"
              }`}
              aria-label={remoteVideoFrame ? "Luồng video đối phương" : "Camera của bạn"}
            />
          ) : (
            <UserAvatar
              id={peerId ?? "pip-peer"}
              name={displayName}
              avatarUrl={avatarSrc}
              isGroup={false}
              size={pipFullView ? 96 : pipExpanded ? 64 : 56}
            />
          )}

          {showLocalCornerPip ? (
            <canvas
              ref={localCanvasRef}
              className={`absolute z-20 -scale-x-100 rounded-md border border-white/30 object-cover shadow-md ${
                pipFullView ? "right-4 bottom-4 h-32 w-48" : "right-2 bottom-2 h-14 w-20"
              }`}
              aria-label="Camera của bạn"
            />
          ) : null}

          <div
            className={
              mainVideoFrame
                ? "absolute inset-x-0 bottom-0 z-10 flex flex-col items-center bg-linear-to-t from-black/75 via-black/40 to-transparent px-3 pt-4 pb-2 text-white"
                : "mt-2 flex max-w-full flex-col items-center"
            }
          >
            <div className="max-w-full truncate text-xs font-semibold">{displayName}</div>
            <div
              className={`text-[11px] tabular-nums ${
                mainVideoFrame ? "text-white/80" : "text-muted-foreground"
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
