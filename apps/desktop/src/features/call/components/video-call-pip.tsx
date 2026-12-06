import { useEffect, useRef } from "react";
import {
  Maximize2,
  Mic,
  MicOff,
  Minimize2,
  MonitorOff,
  MonitorUp,
  PhoneOff,
  Video,
  VideoOff,
} from "lucide-react";
import {
  endCall,
  setCallCameraEnabled,
  setCallMuted,
  setCallScreenShareEnabled,
} from "@/shared/commands";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import { UserAvatar } from "@/shared/ui/user-avatar";
import { formatCallDuration } from "@/shared/utils/text";
import { useCallStore, useMediaCacheStore, useUIStore } from "@/stores";

export function isVideoCallPipVisible(state: {
  phase: string;
  isPip: boolean;
  isVideo: boolean;
  isCameraEnabled: boolean;
  isScreenSharing: boolean;
}): boolean {
  return (
    state.phase !== "idle" &&
    state.phase !== "incoming_ringing" &&
    (state.isPip || state.isVideo || state.isCameraEnabled || state.isScreenSharing)
  );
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
  const isScreenSharing = useCallStore((s) => s.isScreenSharing);
  const isPip = useCallStore((s) => s.isPip);
  const remoteVideoFrame = useCallStore((s) => s.remoteVideoFrame);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const setPip = useCallStore((s) => s.setPip);
  const avatarSrc = useMediaCacheStore((s) =>
    peerAvatar ? (s.mediaCache[peerAvatar] ?? peerAvatar) : null,
  );
  const showToast = useUIStore((s) => s.showToast);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || !remoteVideoFrame) {
      return;
    }
    const { width, height, rgba_b64 } = remoteVideoFrame;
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
      const bytes = new Uint8ClampedArray(expected);
      for (let i = 0; i < expected; i += 1) {
        bytes[i] = bin.charCodeAt(i);
      }
      ctx.putImageData(new ImageData(bytes, width, height), 0, 0);
    } catch {
      // Ignore malformed base64 frame
    }
  }, [remoteVideoFrame]);

  const visible = isVideoCallPipVisible({
    phase,
    isPip,
    isVideo,
    isCameraEnabled,
    isScreenSharing,
  });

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

  const handleToggleScreenShare = async () => {
    try {
      await setCallScreenShareEnabled(!isScreenSharing);
    } catch (err) {
      console.error("Failed to toggle screen share:", err);
      showToast("Không thể bật/tắt chia sẻ màn hình", "error");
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
    <aside
      aria-label="Cửa sổ video nổi"
      className="fixed right-4 bottom-4 z-50 flex w-72 flex-col overflow-hidden rounded-xl border border-border bg-background/95 shadow-2xl backdrop-blur-sm"
    >
      <div className="relative flex h-40 flex-col items-center justify-center overflow-hidden bg-muted/60 px-3">
        {remoteVideoFrame ? (
          <canvas
            ref={canvasRef}
            className="absolute inset-0 h-full w-full object-cover"
            aria-label="Luồng video đối phương"
          />
        ) : (
          <UserAvatar
            id={peerId ?? "pip-peer"}
            name={displayName}
            avatarUrl={avatarSrc}
            isGroup={false}
            size={56}
          />
        )}
        <div className="mt-2 max-w-full truncate text-xs font-semibold text-foreground">
          {displayName}
        </div>
        <div className="text-[11px] text-muted-foreground tabular-nums">
          {phase === "active" ? formatCallDuration(elapsedSecs) : "Đang kết nối video…"}
        </div>

        <div className="absolute top-2 left-2 flex flex-wrap gap-1">
          {isCameraEnabled ? (
            <Badge variant="secondary" className="h-5 px-1.5 text-[10px]">
              Cam bật
            </Badge>
          ) : null}
          {isScreenSharing ? (
            <Badge variant="secondary" className="h-5 px-1.5 text-[10px]">
              Đang chia sẻ
            </Badge>
          ) : null}
        </div>

        <Button
          type="button"
          variant="ghost"
          size="icon"
          aria-label={isPip ? "Thu gọn PiP" : "Mở rộng PiP"}
          className="absolute top-1.5 right-1.5 h-7 w-7"
          onClick={() => setPip(!isPip)}
        >
          {isPip ? (
            <Minimize2 className="h-3.5 w-3.5" aria-hidden="true" />
          ) : (
            <Maximize2 className="h-3.5 w-3.5" aria-hidden="true" />
          )}
        </Button>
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
          variant={isScreenSharing ? "secondary" : "ghost"}
          size="icon"
          aria-label={isScreenSharing ? "Dừng chia sẻ màn hình" : "Chia sẻ màn hình"}
          aria-pressed={isScreenSharing}
          disabled={!controlsReady}
          className="h-8 w-8"
          onClick={() => void handleToggleScreenShare()}
        >
          {isScreenSharing ? (
            <MonitorUp className="h-4 w-4 text-primary" aria-hidden="true" />
          ) : (
            <MonitorOff className="h-4 w-4" aria-hidden="true" />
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
  );
}
