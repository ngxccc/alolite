import { useCallback, useEffect, useRef, useState } from "react";
import {
  Download,
  ExternalLink,
  Maximize2,
  Minimize2,
  Pause,
  PictureInPicture2,
  Play,
  Volume2,
  VolumeX,
  X,
} from "lucide-react";
import type { VideoViewerState } from "@/stores";
import { Button } from "./button";
import { Dialog, DialogContent, DialogTitle } from "./dialog";
import { Slider } from "./slider";
import { Tooltip, TooltipContent, TooltipTrigger } from "./tooltip";

const PLAYBACK_RATES = [1, 1.25, 1.5, 2, 0.5] as const;

function formatVideoTime(rawSeconds: number): string {
  if (!Number.isFinite(rawSeconds) || rawSeconds < 0) return "0:00";
  const total = Math.floor(rawSeconds);
  const hours = Math.floor(total / 3600);
  const mins = Math.floor((total % 3600) / 60);
  const secs = total % 60;
  if (hours > 0) {
    return `${hours}:${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
  }
  return `${mins}:${String(secs).padStart(2, "0")}`;
}

interface VideoViewerModalProps {
  viewer: VideoViewerState | null;
  downloadDir: string;
  onDownload: (url: string, fileName: string, downloadDir: string) => void;
  onOpenExternal: (url: string) => void;
  onClose: () => void;
}

export function VideoViewerModal({
  viewer,
  downloadDir,
  onDownload,
  onOpenExternal,
  onClose,
}: VideoViewerModalProps) {
  if (!viewer) return null;

  return (
    <VideoViewerModalBody
      viewer={viewer}
      downloadDir={downloadDir}
      onDownload={onDownload}
      onOpenExternal={onOpenExternal}
      onClose={onClose}
    />
  );
}

interface VideoViewerModalBodyProps {
  viewer: VideoViewerState;
  downloadDir: string;
  onDownload: (url: string, fileName: string, downloadDir: string) => void;
  onOpenExternal: (url: string) => void;
  onClose: () => void;
}

function VideoViewerModalBody({
  viewer,
  downloadDir,
  onDownload,
  onOpenExternal,
  onClose,
}: VideoViewerModalBodyProps) {
  const containerRef = useRef<HTMLDivElement>(null);
  const videoRef = useRef<HTMLVideoElement>(null);

  const [playing, setPlaying] = useState(true);
  const [currentTime, setCurrentTime] = useState(0);
  const [duration, setDuration] = useState(0);
  const [volume, setVolume] = useState(1);
  const [muted, setMuted] = useState(false);
  const [rateIndex, setRateIndex] = useState(0);
  const [isFullscreen, setIsFullscreen] = useState(false);
  const [playbackError, setPlaybackError] = useState(false);

  const playbackRate = PLAYBACK_RATES[rateIndex] ?? 1;
  const pipSupported = typeof document !== "undefined" && Boolean(document.pictureInPictureEnabled);

  useEffect(() => {
    setPlaying(true);
    setCurrentTime(0);
    setDuration(0);
    setRateIndex(0);
    setPlaybackError(false);
  }, [viewer.videoUrl]);

  useEffect(() => {
    const onFsChange = () => {
      setIsFullscreen(Boolean(document.fullscreenElement));
    };
    document.addEventListener("fullscreenchange", onFsChange);
    return () => document.removeEventListener("fullscreenchange", onFsChange);
  }, []);

  const togglePlay = useCallback(() => {
    const vid = videoRef.current;
    if (!vid || playbackError) return;
    if (vid.paused) {
      void vid.play().catch(() => setPlaybackError(true));
    } else {
      vid.pause();
    }
  }, [playbackError]);

  const toggleMute = useCallback(() => {
    const vid = videoRef.current;
    if (!vid) return;
    const next = !vid.muted;
    vid.muted = next;
    setMuted(next);
  }, []);

  const seekBy = useCallback((deltaSeconds: number) => {
    const vid = videoRef.current;
    if (!vid) return;
    const maxTime = Number.isFinite(vid.duration) ? vid.duration : 0;
    const next = Math.max(0, Math.min(maxTime, vid.currentTime + deltaSeconds));
    vid.currentTime = next;
    setCurrentTime(next);
  }, []);

  const toggleFullscreen = useCallback(() => {
    if (document.fullscreenElement) {
      void document.exitFullscreen().catch(() => {});
    } else {
      const target = containerRef.current ?? videoRef.current;
      if (target && "requestFullscreen" in target) {
        void target.requestFullscreen().catch(() => {});
      }
    }
  }, []);

  const togglePiP = useCallback(() => {
    const vid = videoRef.current;
    if (!vid || !pipSupported) return;
    if (document.pictureInPictureElement === vid) {
      void document.exitPictureInPicture().catch(() => {});
    } else if ("requestPictureInPicture" in vid) {
      void vid.requestPictureInPicture().catch(() => {});
    }
  }, [pipSupported]);

  const cycleRate = useCallback(() => {
    const nextIdx = (rateIndex + 1) % PLAYBACK_RATES.length;
    setRateIndex(nextIdx);
    if (videoRef.current) {
      videoRef.current.playbackRate = PLAYBACK_RATES[nextIdx] ?? 1;
    }
  }, [rateIndex]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      if (target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA")) return;
      if (e.key === " " || e.key === "k" || e.key === "K") {
        e.preventDefault();
        togglePlay();
      } else if (e.key === "ArrowLeft") {
        e.preventDefault();
        seekBy(-5);
      } else if (e.key === "ArrowRight") {
        e.preventDefault();
        seekBy(5);
      } else if (e.key === "m" || e.key === "M") {
        e.preventDefault();
        toggleMute();
      } else if (e.key === "f" || e.key === "F") {
        e.preventDefault();
        toggleFullscreen();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [togglePlay, seekBy, toggleMute, toggleFullscreen]);

  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent
        data-theme="dark"
        showCloseButton={false}
        className="inset-0 top-0 left-0 flex h-screen max-h-screen w-screen max-w-screen translate-x-0 translate-y-0 flex-col gap-0 overflow-hidden rounded-none border-0 bg-canvas/95 p-0 text-foreground ring-0 sm:max-w-screen"
      >
        <div ref={containerRef} className="relative flex h-full w-full flex-col overflow-hidden">
          <div className="pointer-events-none fixed inset-x-0 top-0 z-20 flex h-14 items-center justify-between bg-linear-to-b from-canvas/80 to-transparent px-5">
            <div className="pointer-events-auto min-w-0">
              <DialogTitle className="truncate text-sm font-medium text-foreground">
                {viewer.sender || viewer.title || "Video"}
              </DialogTitle>
              {viewer.time ? (
                <div className="truncate text-xs text-muted-foreground">{viewer.time}</div>
              ) : null}
            </div>

            <div className="pointer-events-auto flex items-center gap-1">
              <Tooltip>
                <TooltipTrigger
                  render={
                    <Button
                      variant="ghost"
                      size="icon-sm"
                      aria-label="Mở bằng trình phát ngoài"
                      className="text-muted-foreground hover:bg-accent hover:text-foreground"
                      onClick={() => onOpenExternal(viewer.videoUrl)}
                    >
                      <ExternalLink className="h-4 w-4" aria-hidden="true" />
                    </Button>
                  }
                />
                <TooltipContent>Mở ngoài</TooltipContent>
              </Tooltip>
              <Tooltip>
                <TooltipTrigger
                  render={
                    <Button
                      variant="ghost"
                      size="icon-sm"
                      aria-label="Tải xuống"
                      className="text-muted-foreground hover:bg-accent hover:text-foreground"
                      onClick={() => onDownload(viewer.videoUrl, viewer.fileName, downloadDir)}
                    >
                      <Download className="h-4 w-4" aria-hidden="true" />
                    </Button>
                  }
                />
                <TooltipContent>Tải xuống</TooltipContent>
              </Tooltip>
              <Tooltip>
                <TooltipTrigger
                  render={
                    <Button
                      variant="ghost"
                      size="icon-sm"
                      aria-label="Đóng"
                      className="text-muted-foreground hover:bg-accent hover:text-foreground"
                      onClick={onClose}
                    >
                      <X className="h-4.5 w-4.5" aria-hidden="true" />
                    </Button>
                  }
                />
                <TooltipContent>Đóng (Esc)</TooltipContent>
              </Tooltip>
            </div>
          </div>

          <div
            onClick={(e) => {
              if (e.target === e.currentTarget) {
                onClose();
              }
            }}
            className="relative flex flex-1 items-center justify-center overflow-hidden px-6 pt-14 pb-20 select-none"
          >
            {playbackError ? (
              <div className="flex flex-col items-center gap-3 rounded-xl border border-border bg-card/90 px-6 py-5 text-center">
                <p className="text-sm text-foreground">
                  Không thể phát trực tiếp video này trong trình xem.
                </p>
                <div className="flex items-center gap-2">
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    onClick={() => onDownload(viewer.videoUrl, viewer.fileName, downloadDir)}
                  >
                    <Download className="h-3.5 w-3.5" aria-hidden="true" />
                    Tải xuống
                  </Button>
                  <Button
                    type="button"
                    variant="default"
                    size="sm"
                    onClick={() => onOpenExternal(viewer.videoUrl)}
                  >
                    <ExternalLink className="h-3.5 w-3.5" aria-hidden="true" />
                    Mở bằng trình phát ngoài
                  </Button>
                </div>
              </div>
            ) : (
              <div className="relative flex max-h-full max-w-full items-center justify-center">
                <video
                  ref={videoRef}
                  src={viewer.videoUrl}
                  poster={viewer.posterUrl}
                  autoPlay
                  playsInline
                  preload="auto"
                  onClick={togglePlay}
                  onDoubleClick={toggleFullscreen}
                  onPlay={() => setPlaying(true)}
                  onPause={() => setPlaying(false)}
                  onEnded={() => setPlaying(false)}
                  onLoadedMetadata={(e) => {
                    const d = e.currentTarget.duration;
                    if (Number.isFinite(d)) setDuration(d);
                  }}
                  onTimeUpdate={(e) => setCurrentTime(e.currentTarget.currentTime)}
                  onError={() => {
                    setPlaying(false);
                    setPlaybackError(true);
                  }}
                  className="max-h-[calc(100vh-9rem)] max-w-[calc(100vw-4rem)] cursor-pointer object-contain shadow-2xl"
                />
                {!playing ? (
                  <div className="pointer-events-none absolute inset-0 flex items-center justify-center">
                    <div className="flex h-14 w-14 items-center justify-center rounded-full bg-black/55 backdrop-blur-xs">
                      <Play className="ml-0.5 h-7 w-7 fill-white text-white" aria-hidden="true" />
                    </div>
                  </div>
                ) : null}
              </div>
            )}
          </div>

          {!playbackError ? (
            <div className="fixed inset-x-0 bottom-0 z-20 flex flex-col gap-2 bg-linear-to-t from-black/85 via-black/55 to-transparent px-5 pt-6 pb-3.5">
              <Slider
                min={0}
                max={duration > 0 ? duration : 1}
                step={0.1}
                value={[Math.min(currentTime, duration > 0 ? duration : 1)]}
                aria-label="Tiến trình phát video"
                onValueChange={(val: number | readonly number[]) => {
                  const next = Array.isArray(val) ? Number(val[0] ?? 0) : Number(val);
                  if (videoRef.current) {
                    videoRef.current.currentTime = next;
                  }
                  setCurrentTime(next);
                }}
              />

              <div className="flex items-center justify-between gap-3">
                <div className="flex shrink-0 items-center gap-2">
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    aria-label={playing ? "Tạm dừng" : "Phát"}
                    className="text-foreground/90 hover:bg-accent hover:text-foreground"
                    onClick={togglePlay}
                  >
                    {playing ? (
                      <Pause className="h-4 w-4 fill-current" aria-hidden="true" />
                    ) : (
                      <Play className="h-4 w-4 fill-current" aria-hidden="true" />
                    )}
                  </Button>

                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    aria-label={muted || volume === 0 ? "Bật âm thanh" : "Tắt âm thanh"}
                    className="text-foreground/90 hover:bg-accent hover:text-foreground"
                    onClick={toggleMute}
                  >
                    {muted || volume === 0 ? (
                      <VolumeX className="h-4 w-4" aria-hidden="true" />
                    ) : (
                      <Volume2 className="h-4 w-4" aria-hidden="true" />
                    )}
                  </Button>

                  <Slider
                    min={0}
                    max={1}
                    step={0.05}
                    value={[muted ? 0 : volume]}
                    aria-label="Âm lượng video"
                    className="w-20 shrink-0 data-horizontal:w-20"
                    onValueChange={(val: number | readonly number[]) => {
                      const next = Array.isArray(val) ? Number(val[0] ?? 1) : Number(val);
                      setVolume(next);
                      const nextMuted = next === 0;
                      setMuted(nextMuted);
                      if (videoRef.current) {
                        videoRef.current.volume = next;
                        videoRef.current.muted = nextMuted;
                      }
                    }}
                  />

                  <span className="ml-1 shrink-0 font-mono text-xs whitespace-nowrap text-foreground/90 tabular-nums">
                    {formatVideoTime(currentTime)} / {formatVideoTime(duration)}
                  </span>
                </div>

                {viewer.title ? (
                  <p className="hidden max-w-md truncate text-xs text-muted-foreground md:block">
                    {viewer.title}
                  </p>
                ) : null}

                <div className="flex items-center gap-1">
                  <Tooltip>
                    <TooltipTrigger
                      render={
                        <Button
                          type="button"
                          variant="ghost"
                          size="sm"
                          aria-label={`Tốc độ phát ${playbackRate}x`}
                          className="h-7 px-2 font-mono text-xs text-foreground/90 tabular-nums hover:bg-accent hover:text-foreground"
                          onClick={cycleRate}
                        >
                          {playbackRate}x
                        </Button>
                      }
                    />
                    <TooltipContent>Tốc độ phát</TooltipContent>
                  </Tooltip>

                  {pipSupported ? (
                    <Tooltip>
                      <TooltipTrigger
                        render={
                          <Button
                            type="button"
                            variant="ghost"
                            size="icon-sm"
                            aria-label="Hình trong hình"
                            className="text-foreground/90 hover:bg-accent hover:text-foreground"
                            onClick={togglePiP}
                          >
                            <PictureInPicture2 className="h-4 w-4" aria-hidden="true" />
                          </Button>
                        }
                      />
                      <TooltipContent>Hình trong hình</TooltipContent>
                    </Tooltip>
                  ) : null}

                  <Tooltip>
                    <TooltipTrigger
                      render={
                        <Button
                          type="button"
                          variant="ghost"
                          size="icon-sm"
                          aria-label={isFullscreen ? "Thoát toàn màn hình" : "Toàn màn hình"}
                          className="text-foreground/90 hover:bg-accent hover:text-foreground"
                          onClick={toggleFullscreen}
                        >
                          {isFullscreen ? (
                            <Minimize2 className="h-4 w-4" aria-hidden="true" />
                          ) : (
                            <Maximize2 className="h-4 w-4" aria-hidden="true" />
                          )}
                        </Button>
                      }
                    />
                    <TooltipContent>
                      {isFullscreen ? "Thoát toàn màn hình (F)" : "Toàn màn hình (F)"}
                    </TooltipContent>
                  </Tooltip>
                </div>
              </div>
            </div>
          ) : null}
        </div>
      </DialogContent>
    </Dialog>
  );
}
