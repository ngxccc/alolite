import { useEffect, useState } from "react";
import { cn } from "cn";
import {
  getWallpaperPresetClassName,
  isSafeWallpaperImageUrl,
  loadWallpaperStore,
  resolveWallpaperForThread,
  subscribeWallpaperChanges,
} from "@/shared/utils/chat-wallpaper";

interface ChatWallpaperLayerProps {
  threadId: string;
  peerAvatarUrl?: string | null;
}

export function ChatWallpaperLayer({ threadId, peerAvatarUrl }: ChatWallpaperLayerProps) {
  const [store, setStore] = useState(() => loadWallpaperStore());
  const [failedUrl, setFailedUrl] = useState<string | null>(null);

  useEffect(() => {
    return subscribeWallpaperChanges(() => {
      setStore(loadWallpaperStore());
      setFailedUrl(null);
    });
  }, []);

  const config = resolveWallpaperForThread(store, threadId);
  const activeCustomUrl =
    config.customImageUrl && config.customImageUrl !== failedUrl ? config.customImageUrl : null;
  const activeAvatarUrl =
    peerAvatarUrl && peerAvatarUrl !== failedUrl && isSafeWallpaperImageUrl(peerAvatarUrl)
      ? peerAvatarUrl
      : null;
  const showAvatarBlur =
    !activeCustomUrl && config.presetId === "avatar_blur" && Boolean(activeAvatarUrl);
  const showPreset = !activeCustomUrl && !showAvatarBlur && config.presetId !== "default";

  if (!activeCustomUrl && !showAvatarBlur && !showPreset) {
    return null;
  }

  return (
    <div className="pointer-events-none absolute inset-0 z-0 overflow-hidden" aria-hidden="true">
      {activeCustomUrl ? (
        <img
          src={activeCustomUrl}
          alt=""
          onError={() => setFailedUrl(activeCustomUrl)}
          className="h-full w-full object-cover"
        />
      ) : null}
      {showAvatarBlur && activeAvatarUrl ? (
        <img
          src={activeAvatarUrl}
          alt=""
          onError={() => setFailedUrl(activeAvatarUrl)}
          className="h-full w-full scale-110 object-cover blur-2xl"
        />
      ) : null}
      {showPreset ? (
        <div className={cn("h-full w-full", getWallpaperPresetClassName(config.presetId))} />
      ) : null}
      <div
        className="absolute inset-0 bg-canvas"
        style={{ opacity: Math.min(0.85, Math.max(0, config.dimmerPercent / 100)) }}
      />
    </div>
  );
}
