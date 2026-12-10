import { type MouseEvent, useEffect, useRef, useState } from "react";
import {
  ArrowUpLeft,
  Maximize2,
  Mic,
  MicOff,
  Minimize2,
  PhoneOff,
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
  closeCallPipWindow,
  endCall,
  getCallPipSnapshot,
  onCoreEvent,
  resizeCallPipWindow,
  returnFromCallPip,
  setCallCameraEnabled,
  setCallMuted,
  setCallVideoPassthrough,
  startCurrentWindowDragging,
  subscribeCallVideoStream,
} from "@/shared/commands";
import type { CoreEventDto } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { UserAvatar } from "@/shared/ui/user-avatar";
import { formatCallDuration } from "@/shared/utils/text";
import { useCallStore } from "@/stores";

export type CallPipLayoutMode = "audio" | "video";

export const CALL_PIP_SIZES = {
  audio: { width: 304, height: 76 },
  video: { width: 360, height: 240 },
  videoExpanded: { width: 520, height: 340 },
} as const;

export function resolveCallPipLayoutMode(state: {
  isVideo: boolean;
  isCameraEnabled: boolean;
  hasRemoteVideo: boolean;
}): CallPipLayoutMode {
  return state.isVideo || state.isCameraEnabled || state.hasRemoteVideo ? "video" : "audio";
}

export function resolveCallPipWindowSize(
  mode: CallPipLayoutMode,
  expanded: boolean,
): { width: number; height: number } {
  if (mode === "audio") {
    return CALL_PIP_SIZES.audio;
  }
  return expanded ? CALL_PIP_SIZES.videoExpanded : CALL_PIP_SIZES.video;
}

function applyPipThemeMode(themeMode: string): void {
  if (typeof document === "undefined") {
    return;
  }
  const prefersLight =
    typeof window !== "undefined" &&
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-color-scheme: light)").matches;
  const resolved =
    themeMode === "light" || (themeMode === "system" && prefersLight) ? "light" : "dark";
  document.documentElement.classList.toggle("dark", resolved === "dark");
  document.documentElement.dataset.theme = resolved;
}

function AudioLevelBars({ level, muted }: { level: number; muted: boolean }) {
  const clamped = muted ? 0 : Math.max(0, Math.min(1, level));
  const heights = [
    Math.max(22, Math.round(clamped * 75)),
    Math.max(28, Math.round(clamped * 100)),
    Math.max(22, Math.round(clamped * 80)),
  ];
  return (
    <span className="inline-flex h-3 items-end gap-0.5" aria-hidden="true">
      {heights.map((pct, idx) => (
        <span
          key={idx}
          className={`w-0.5 rounded-full transition-[height] duration-100 ${
            clamped > 0.04 ? "bg-online" : "bg-muted-foreground/40"
          }`}
          style={{ height: `${pct}%` }}
        />
      ))}
    </span>
  );
}

export function CallPipWindow() {
  const phase = useCallStore((s) => s.phase);
  const callId = useCallStore((s) => s.callId);
  const peerId = useCallStore((s) => s.peerId);
  const peerName = useCallStore((s) => s.peerName);
  const peerAvatar = useCallStore((s) => s.peerAvatar);
  const isMuted = useCallStore((s) => s.isMuted);
  const isVideo = useCallStore((s) => s.isVideo);
  const isCameraEnabled = useCallStore((s) => s.isCameraEnabled);
  const hasRemoteVideo = useCallStore((s) => s.hasRemoteVideo);
  const hasLocalVideo = useCallStore((s) => s.hasLocalVideo);
  const peerMuted = useCallStore((s) => s.peerMuted);
  const startedAtMs = useCallStore((s) => s.startedAtMs);
  const micLevel = useCallStore((s) => s.micLevel);
  const speakerLevel = useCallStore((s) => s.speakerLevel);
  const setVideoStreamActive = useCallStore((s) => s.setVideoStreamActive);

  const [expanded, setExpanded] = useState(false);
  const [elapsedSecs, setElapsedSecs] = useState(0);
  const [hydrated, setHydrated] = useState(false);

  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const localCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const isCameraEnabledRef = useRef(isCameraEnabled);
  const hasRemoteVideoRef = useRef(hasRemoteVideo);
  const hasLocalVideoRef = useRef(hasLocalVideo);
  const lastResizedRef = useRef<{ width: number; height: number } | null>(null);

  isCameraEnabledRef.current = isCameraEnabled;
  hasRemoteVideoRef.current = hasRemoteVideo;
  hasLocalVideoRef.current = hasLocalVideo;

  const layoutMode = resolveCallPipLayoutMode({
    isVideo,
    isCameraEnabled,
    hasRemoteVideo,
  });
  const activeLocalVideo = isCameraEnabled && hasLocalVideo;
  const hasMainVideo = hasRemoteVideo || activeLocalVideo;
  const showLocalCornerPip = hasRemoteVideo && activeLocalVideo;

  // Hydrate initial call state + subscribe to live CoreEvents from Rust.
  useEffect(() => {
    const abort = new AbortController();
    const isAborted = (): boolean => abort.signal.aborted;
    let unlistenCore: (() => void) | null = null;

    const handleCoreEvent = (ev: CoreEventDto) => {
      if (isAborted()) {
        return;
      }
      if (ev.type === "CallStateChanged") {
        useCallStore.getState().applyCallState(ev.payload);
        if (ev.payload.phase === "idle") {
          void closeCallPipWindow();
        }
      } else if (ev.type === "CallAudioLevels") {
        useCallStore.getState().applyAudioLevels(ev.payload);
      } else if (ev.type === "SettingsUpdated") {
        applyPipThemeMode(ev.payload.settings.theme_mode);
      } else if (ev.type === "LoggedOut") {
        useCallStore.getState().resetCall();
        void closeCallPipWindow();
      }
    };

    void (async () => {
      try {
        const unlisten = await onCoreEvent(handleCoreEvent);
        if (isAborted()) {
          unlisten();
          return;
        }
        unlistenCore = unlisten;
      } catch (err) {
        console.error("Failed to attach core-event listener in call-pip:", err);
      }
      try {
        const snap = await getCallPipSnapshot();
        if (isAborted()) {
          return;
        }
        applyPipThemeMode(snap.theme_mode);
        useCallStore.getState().applyCallState(snap.call);
        setHydrated(true);
        if (snap.call.phase === "idle") {
          void closeCallPipWindow();
        }
      } catch (err) {
        console.error("Failed to hydrate call-pip snapshot:", err);
        if (!isAborted()) {
          setHydrated(true);
        }
      }
    })();

    return () => {
      abort.abort();
      unlistenCore?.();
    };
  }, []);

  // Automatically resize window when switching Audio <-> Video or Compact <-> Expanded.
  useEffect(() => {
    if (!hydrated || phase === "idle") {
      return;
    }
    const target = resolveCallPipWindowSize(layoutMode, expanded);
    const prev = lastResizedRef.current;
    if (prev && prev.width === target.width && prev.height === target.height) {
      return;
    }
    lastResizedRef.current = target;
    void resizeCallPipWindow(target.width, target.height).catch((err) => {
      console.warn("Failed to resize call-pip window:", err);
    });
  }, [hydrated, phase, layoutMode, expanded]);

  // Call duration timer.
  useEffect(() => {
    if (phase !== "active" || startedAtMs == null) {
      setElapsedSecs(0);
      return;
    }
    const update = () => {
      setElapsedSecs(Math.max(0, Math.floor((Date.now() - startedAtMs) / 1000)));
    };
    update();
    const timer = window.setInterval(update, 1000);
    return () => window.clearInterval(timer);
  }, [phase, startedAtMs]);

  // Subscribe directly to binary VideoFrameHub when in video mode.
  useEffect(() => {
    if (layoutMode !== "video" || phase === "idle" || phase === "incoming_ringing") {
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
          console.warn("Failed to disable H.264 passthrough in call-pip:", err);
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
        console.error("Failed to subscribe to binary video stream in call-pip:", err);
      }
    })();

    return () => {
      abort.abort();
      unsubscribe?.();
      decoder.dispose();
      mainRenderer?.dispose();
      localRenderer?.dispose();
    };
  }, [layoutMode, phase, callId, setVideoStreamActive]);

  // Press Escape to return to the main AloLite window.
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        void returnFromCallPip();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  const handleSurfaceMouseDown = (e: MouseEvent<HTMLElement>) => {
    if (e.button !== 0) {
      return;
    }
    const target = e.target as HTMLElement | null;
    if (target?.closest("button")) {
      return;
    }
    void startCurrentWindowDragging();
  };

  const displayName = peerName || peerId || "Người dùng Zalo";
  const controlsReady = phase === "active" || phase === "connecting";
  const statusLabel =
    phase === "active"
      ? isMuted
        ? `Mic tắt · ${formatCallDuration(elapsedSecs)}`
        : formatCallDuration(elapsedSecs)
      : phase === "outgoing_ringing"
        ? "Đang đổ chuông…"
        : phase === "ending"
          ? "Đang kết thúc…"
          : "Đang kết nối…";

  if (layoutMode === "audio") {
    const speaking = speakerLevel > 0.05;
    return (
      <main
        aria-label="Cửa sổ cuộc gọi thoại nổi"
        onMouseDown={handleSurfaceMouseDown}
        className="flex h-screen w-screen cursor-grab items-center justify-between gap-2 overflow-hidden bg-card px-3 py-2 text-foreground select-none active:cursor-grabbing"
      >
        <div className="flex min-w-0 items-center gap-2.5">
          <div
            className={`shrink-0 rounded-full transition-shadow duration-150 ${
              speaking ? "ring-2 ring-online ring-offset-1 ring-offset-card" : ""
            }`}
          >
            <UserAvatar
              id={peerId ?? "pip-audio-peer"}
              name={displayName}
              avatarUrl={peerAvatar}
              isGroup={false}
              size={38}
            />
          </div>
          <div className="min-w-0">
            <div className="truncate text-xs font-semibold">{displayName}</div>
            <div
              className={`flex items-center gap-1.5 text-[11px] font-medium tabular-nums ${
                isMuted ? "text-destructive" : "text-online"
              }`}
            >
              <AudioLevelBars
                level={Math.max(speakerLevel, micLevel)}
                muted={isMuted && peerMuted}
              />
              <span className="truncate">{statusLabel}</span>
            </div>
          </div>
        </div>

        <div className="flex shrink-0 items-center gap-1">
          <Button
            type="button"
            variant={isMuted ? "secondary" : "ghost"}
            size="icon"
            aria-label={isMuted ? "Bật mic" : "Tắt mic"}
            aria-pressed={isMuted}
            disabled={!controlsReady}
            className="h-7 w-7"
            onClick={() => void setCallMuted(!isMuted)}
          >
            {isMuted ? (
              <MicOff className="h-3.5 w-3.5 text-destructive" aria-hidden="true" />
            ) : (
              <Mic className="h-3.5 w-3.5" aria-hidden="true" />
            )}
          </Button>

          <Button
            type="button"
            variant="ghost"
            size="icon"
            aria-label="Bật camera"
            disabled={!controlsReady}
            className="h-7 w-7"
            onClick={() => void setCallCameraEnabled(true)}
          >
            <VideoOff className="h-3.5 w-3.5" aria-hidden="true" />
          </Button>

          <Button
            type="button"
            variant="ghost"
            size="icon"
            aria-label="Thu về cửa sổ chính"
            title="Thu về cửa sổ chính"
            className="h-7 w-7"
            onClick={() => void returnFromCallPip()}
          >
            <ArrowUpLeft className="h-3.5 w-3.5" aria-hidden="true" />
          </Button>

          <Button
            type="button"
            variant="destructive"
            size="icon"
            aria-label="Kết thúc cuộc gọi"
            className="h-7 w-7"
            onClick={() => void endCall()}
          >
            <PhoneOff className="h-3.5 w-3.5" aria-hidden="true" />
          </Button>
        </div>
      </main>
    );
  }

  return (
    <main
      aria-label="Cửa sổ cuộc gọi video nổi"
      onMouseDown={handleSurfaceMouseDown}
      onDoubleClick={() => setExpanded((prev) => !prev)}
      className="group relative flex h-screen w-screen cursor-grab flex-col overflow-hidden bg-black text-white select-none active:cursor-grabbing"
    >
      <div className="relative flex flex-1 items-center justify-center overflow-hidden bg-black">
        <canvas
          ref={canvasRef}
          className={`absolute inset-0 h-full w-full object-contain ${
            hasRemoteVideo ? "" : "-scale-x-100"
          } ${hasMainVideo ? "" : "hidden"}`}
          aria-label={hasRemoteVideo ? "Luồng video đối phương" : "Camera của bạn"}
        />

        {!hasMainVideo ? (
          <div className="flex flex-col items-center gap-2 px-4">
            <UserAvatar
              id={peerId ?? "pip-video-peer"}
              name={displayName}
              avatarUrl={peerAvatar}
              isGroup={false}
              size={expanded ? 72 : 56}
            />
            <span className="max-w-full truncate text-xs font-semibold text-white/90">
              {displayName}
            </span>
          </div>
        ) : null}

        <canvas
          ref={localCanvasRef}
          className={`absolute right-2.5 bottom-12 z-20 h-16 w-24 -scale-x-100 rounded-md border border-white/30 object-cover shadow-md ${
            showLocalCornerPip ? "" : "hidden"
          }`}
          aria-label="Camera của bạn"
        />

        <div className="pointer-events-none absolute inset-x-0 top-0 z-10 flex items-center justify-between bg-linear-to-b from-black/75 via-black/35 to-transparent px-2.5 pt-2 pb-4">
          <div className="min-w-0">
            <div className="truncate text-xs font-semibold text-white">{displayName}</div>
            <div className="text-[10px] text-white/80 tabular-nums">
              {statusLabel}
              {peerMuted ? " · Đối phương tắt mic" : ""}
            </div>
          </div>

          <div className="pointer-events-auto flex shrink-0 items-center gap-0.5">
            <Button
              type="button"
              variant="ghost"
              size="icon"
              aria-label={expanded ? "Thu gọn cửa sổ nổi" : "Mở rộng cửa sổ nổi"}
              className="h-7 w-7 text-white hover:bg-accent hover:text-accent-foreground"
              onClick={() => setExpanded((prev) => !prev)}
            >
              {expanded ? (
                <Minimize2 className="h-3.5 w-3.5" aria-hidden="true" />
              ) : (
                <Maximize2 className="h-3.5 w-3.5" aria-hidden="true" />
              )}
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              aria-label="Thu về cửa sổ chính"
              title="Thu về cửa sổ chính"
              className="h-7 w-7 text-white hover:bg-accent hover:text-accent-foreground"
              onClick={() => void returnFromCallPip()}
            >
              <ArrowUpLeft className="h-3.5 w-3.5" aria-hidden="true" />
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              aria-label="Đóng cửa sổ nổi"
              className="h-7 w-7 text-white hover:bg-accent hover:text-accent-foreground"
              onClick={() => void closeCallPipWindow()}
            >
              <X className="h-3.5 w-3.5" aria-hidden="true" />
            </Button>
          </div>
        </div>

        <div className="absolute inset-x-0 bottom-0 z-20 flex items-center justify-center gap-2 bg-linear-to-t from-black/80 via-black/45 to-transparent px-3 pt-4 pb-2.5">
          <Button
            type="button"
            variant={isMuted ? "secondary" : "ghost"}
            size="icon"
            aria-label={isMuted ? "Bật mic" : "Tắt mic"}
            aria-pressed={isMuted}
            disabled={!controlsReady}
            className={`h-8 w-8 rounded-full ${
              isMuted ? "" : "bg-white/15 text-white hover:bg-accent hover:text-accent-foreground"
            }`}
            onClick={() => void setCallMuted(!isMuted)}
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
            className={`h-8 w-8 rounded-full ${
              isCameraEnabled
                ? ""
                : "bg-white/15 text-white hover:bg-accent hover:text-accent-foreground"
            }`}
            onClick={() => void setCallCameraEnabled(!isCameraEnabled)}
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
            className="h-8 w-8 rounded-full"
            onClick={() => void endCall()}
          >
            <PhoneOff className="h-4 w-4" aria-hidden="true" />
          </Button>
        </div>
      </div>
    </main>
  );
}
