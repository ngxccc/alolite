import { useUIStore } from "@/stores";
import { useEffect, useState } from "react";
import {
  Download,
  ExternalLink,
  Loader2,
  FileText,
  ImageOff,
  Phone,
  PhoneIncoming,
  PhoneMissed,
  PhoneOff,
  PhoneOutgoing,
  Play,
  RotateCw,
  Video,
} from "lucide-react";
import {
  downloadFile,
  fetchStickerDetail,
  openExternalUrl,
  openSafeExternalUrl,
} from "@/shared/commands";
import type { ChatMessage } from "@/shared/types/ipc.generated";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import { usePickerCatalogStore } from "@/stores";
import { cn } from "cn";
import { AnimatedSticker } from "./animated-sticker";
import { MessageText } from "./message-text";
import { jxlToJpgUrl } from "@/shared/utils/text";
import {
  type CallCardMeta,
  formatFileSize,
  resolvePhotoMediaUrls,
  resolveVideoFileName,
  shouldHideMediaCaption,
} from "@/shared/domain/messages";

export function StickerMessageMedia({ msg }: { msg: ChatMessage }) {
  const sid = msg.sticker_id ?? 0;
  const cid = msg.sticker_cate_id ?? 0;
  const detail = usePickerCatalogStore((s) => (sid > 0 ? s.stickerDetails[sid] : undefined));

  useEffect(() => {
    if (!sid || detail) return;
    if (cid === 0 && sid >= 1 && sid <= 30) return;
    if (!usePickerCatalogStore.getState().beginStickerDetailFetch(sid)) return;
    void fetchStickerDetail(sid);
  }, [sid, cid, detail]);

  if (!sid) return null;
  return (
    <AnimatedSticker
      stickerId={sid}
      cateId={cid}
      item={detail}
      alt={msg.text}
      size={128}
      className="transition-transform select-none"
    />
  );
}

export function PhotoMessageMedia({
  msg,
  mentionNames,
  flush = false,
  onOpenViewer,
}: {
  msg: ChatMessage;
  mentionNames?: readonly string[];
  flush?: boolean;
  onOpenViewer: (texKey: string, fullUrl: string) => void;
}) {
  const { isGif, isHd, initialSrc, fallbackSrc, fullUrl } = resolvePhotoMediaUrls(msg);
  const [src, setSrc] = useState(initialSrc);
  const [loadFailed, setLoadFailed] = useState(false);
  const key = `img_${msg.id || msg.ts}`;

  useEffect(() => {
    setSrc(initialSrc);
    setLoadFailed(false);
  }, [initialSrc]);

  return (
    <div className="flex flex-col">
      {src && !loadFailed ? (
        <div className="relative">
          {(isGif || isHd) && (
            <Badge className="absolute top-2 left-2 z-10 h-auto rounded bg-black/60 px-1.5 py-0.5 text-xs font-bold text-white">
              {isGif ? "GIF" : "HD"}
            </Badge>
          )}
          <Button
            type="button"
            variant="ghost"
            aria-label={msg.link_title ? `Xem ảnh: ${msg.link_title}` : "Xem ảnh phóng to"}
            onClick={() => onOpenViewer(key, fullUrl)}
            className={cn(
              "block h-auto w-auto cursor-zoom-in p-0 hover:bg-transparent",
              flush ? "w-full rounded-none" : "rounded-[6px]",
            )}
          >
            <img
              src={src}
              alt={msg.link_title ?? "Hình ảnh"}
              loading="lazy"
              decoding="async"
              onError={() => {
                if (fallbackSrc && fallbackSrc !== src) {
                  setSrc(fallbackSrc);
                } else {
                  setLoadFailed(true);
                }
              }}
              className={cn(
                "max-h-80 min-h-24 max-w-120 min-w-20 object-contain",
                flush ? "w-full" : "rounded-[6px]",
              )}
            />
          </Button>
        </div>
      ) : (
        <div
          className={cn(
            "flex min-h-32 min-w-52 flex-col items-center justify-center gap-2 bg-muted/60 px-4 py-5 text-center",
            !flush && "rounded-[6px] border border-border",
          )}
        >
          <ImageOff className="size-6 text-muted-foreground" aria-hidden="true" />
          <span className="text-xs text-muted-foreground">Không thể tải hình ảnh</span>
          <div className="flex items-center gap-1.5">
            {initialSrc ? (
              <Button
                type="button"
                variant="outline"
                size="xs"
                onClick={() => {
                  setSrc(initialSrc);
                  setLoadFailed(false);
                }}
              >
                <RotateCw className="mr-1 size-3" aria-hidden="true" />
                Thử lại
              </Button>
            ) : null}
            {fullUrl ? (
              <Button
                type="button"
                variant="outline"
                size="xs"
                onClick={() => onOpenViewer(key, fullUrl)}
              >
                Xem ảnh
              </Button>
            ) : null}
          </div>
        </div>
      )}
      {!shouldHideMediaCaption(msg) ? (
        <MessageText
          msg={msg}
          mentionNames={mentionNames}
          as="span"
          className={cn("select-text", flush ? "px-3 pt-1.5" : "pt-1.5")}
        />
      ) : null}
    </div>
  );
}

export function VideoMessageMedia({
  msg,
  mentionNames,
  downloadDir,
  flush = false,
  inlineVideoSupported,
  inlineVideoReason,
  onNotify,
}: {
  msg: ChatMessage;
  mentionNames?: readonly string[];
  downloadDir: string;
  flush?: boolean;
  inlineVideoSupported: boolean;
  inlineVideoReason: string | null;
  onNotify: (message: string) => void;
}) {
  const [playing, setPlaying] = useState(false);
  const [playbackError, setPlaybackError] = useState(false);
  const [blockedClick, setBlockedClick] = useState(false);
  const [posterFailed, setPosterFailed] = useState(false);
  const videoUrl = msg.link_url ?? "";
  const posterUrl = msg.link_thumb ? jxlToJpgUrl(msg.link_thumb) : undefined;
  const fileName = resolveVideoFileName(msg.link_title);

  useEffect(() => {
    setPlaying(false);
    setPlaybackError(false);
    setBlockedClick(false);
    setPosterFailed(false);
  }, [videoUrl, posterUrl]);

  const unsupportedMessage =
    inlineVideoReason ??
    "Thiếu GStreamer (gst-plugins-good / gst-libav) nên không thể phát video trực tiếp.";

  return (
    <div className={cn("flex flex-col", !flush && "gap-1.5")}>
      {videoUrl && inlineVideoSupported && playing && !playbackError ? (
        <video
          src={videoUrl}
          poster={posterUrl}
          controls
          autoPlay
          preload="auto"
          onError={(e) => {
            const err = e.currentTarget.error;
            console.error("Video playback error:", err?.code, err?.message, videoUrl);
            setPlaybackError(true);
            onNotify("Không thể phát trực tiếp video này — hãy thử mở ngoài hoặc tải về.");
          }}
          className={cn(
            "max-h-75 max-w-85 bg-black/90 object-contain",
            flush ? "w-full" : "rounded-[6px]",
          )}
        />
      ) : videoUrl ? (
        <Button
          type="button"
          variant="ghost"
          onClick={() => {
            if (!inlineVideoSupported) {
              if (blockedClick) {
                void openExternalUrl(videoUrl);
              } else {
                setBlockedClick(true);
                onNotify(unsupportedMessage);
              }
            } else if (playbackError) {
              void openExternalUrl(videoUrl);
            } else {
              setPlaying(true);
            }
          }}
          className={cn(
            "group/vid relative flex h-auto min-h-37.5 max-w-80 min-w-55 cursor-pointer items-center justify-center overflow-hidden bg-black/80 p-0",
            flush ? "w-full rounded-none border-0" : "rounded-[6px] border border-border",
          )}
        >
          <Badge className="absolute top-2 left-2 z-10 h-auto rounded bg-black/60 px-1.5 py-0.5 text-xs font-bold text-white">
            HD
          </Badge>
          {posterUrl && !posterFailed ? (
            <img
              src={posterUrl}
              alt={fileName}
              loading="lazy"
              decoding="async"
              onError={() => setPosterFailed(true)}
              className="max-h-65 w-full object-cover opacity-85 transition group-hover/vid:opacity-100"
            />
          ) : null}
          <div className="absolute inset-0 flex items-center justify-center">
            <div className="flex h-10 w-10 items-center justify-center rounded-full bg-black/55 shadow-md backdrop-blur-sm transition group-hover/vid:bg-black/70">
              <Play className="h-5 w-5 fill-white text-white" />
            </div>
          </div>
          {!inlineVideoSupported || playbackError ? (
            <div className="absolute right-0 bottom-2 left-0 flex justify-center">
              <span className="rounded bg-black/60 px-2 py-0.5 text-xs text-white/80">
                {playbackError ? "Nhấn để mở ngoài" : "Nhấn để xem"}
              </span>
            </div>
          ) : null}
        </Button>
      ) : null}
      {!shouldHideMediaCaption(msg) ? (
        <MessageText
          msg={msg}
          mentionNames={mentionNames}
          as="span"
          className={cn("text-base select-text", flush && "px-3 pt-1.5")}
        />
      ) : null}
      {videoUrl ? (
        <Button
          type="button"
          variant="ghost"
          size="xs"
          className={cn(
            "flex h-auto w-fit items-center gap-1 p-0 text-xs text-muted-foreground hover:bg-transparent hover:text-foreground",
            flush && "px-3 pt-1.5 pb-0.5",
          )}
          onClick={() => void downloadFile(videoUrl, fileName, downloadDir)}
        >
          <Download className="h-3.5 w-3.5" />
          Tải xuống
        </Button>
      ) : null}
    </div>
  );
}

export function FileMessageMedia({
  msg,
  downloadDir,
  flush = false,
}: {
  msg: ChatMessage;
  downloadDir: string;
  flush?: boolean;
}) {
  return (
    <div
      className={cn(
        "flex max-w-85 min-w-60 items-center justify-between gap-3",
        flush ? "px-3 pt-2.5 pb-1" : "mt-1 rounded-md border border-border bg-background p-2.5",
      )}
    >
      <div className="flex min-w-0 items-center gap-2.5">
        <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded border border-border bg-secondary text-foreground">
          <FileText className="h-4 w-4" />
        </div>
        <div className="flex min-w-0 flex-col">
          <div className={cn("truncate text-xs font-medium", !flush && "text-foreground")}>
            {msg.link_title ?? msg.text}
          </div>
          {msg.link_desc ? (
            <div
              className={cn(
                "text-[11px] tabular-nums",
                flush ? "opacity-70" : "text-muted-foreground",
              )}
            >
              {formatFileSize(msg.link_desc)}
            </div>
          ) : null}
        </div>
      </div>
      <Button
        variant="ghost"
        size="icon-sm"
        aria-label="Tải xuống"
        title="Tải xuống"
        className={cn("h-7 w-7 shrink-0", !flush && "text-foreground")}
        onClick={() =>
          void downloadFile(msg.link_url!, msg.link_title ?? "attachment", downloadDir)
        }
      >
        <Download className="h-4 w-4" />
      </Button>
    </div>
  );
}

export function LinkPreviewCard({ msg }: { msg: ChatMessage }) {
  const linkUrl = msg.link_url?.trim() ?? "";
  const sourceKey = `msg:${msg.id || msg.ts}`;
  const isScanning = useUIStore((s) => Boolean(linkUrl && s.scanningExternalUrl === sourceKey));
  if (!linkUrl) return null;
  return (
    <Button
      type="button"
      variant="ghost"
      disabled={isScanning}
      aria-busy={isScanning}
      onClick={() => void openSafeExternalUrl(linkUrl, sourceKey)}
      className="mt-2 block h-auto w-full max-w-90 rounded-[6px] border border-border/60 bg-card p-2.5 text-left font-normal whitespace-normal text-card-foreground transition-colors hover:border-border hover:bg-accent/50"
    >
      {msg.link_thumb ? (
        <img
          src={msg.link_thumb}
          alt={msg.link_title ?? ""}
          loading="lazy"
          className="mb-2 w-full rounded-lg object-cover"
          style={{ maxHeight: 140 }}
        />
      ) : null}
      <div className="flex items-start gap-1.5">
        {!msg.link_thumb ? (
          isScanning ? (
            <Loader2
              className="mt-0.5 h-3.5 w-3.5 shrink-0 animate-spin text-primary"
              aria-hidden="true"
            />
          ) : (
            <ExternalLink className="mt-0.5 h-3.5 w-3.5 shrink-0 text-primary" aria-hidden="true" />
          )
        ) : null}
        <div className="min-w-0">
          <div className="truncate text-sm font-semibold text-foreground">
            {msg.link_title ?? linkUrl}
          </div>
          {msg.link_desc ? (
            <div className="mt-0.5 line-clamp-2 text-xs text-muted-foreground">{msg.link_desc}</div>
          ) : null}
          {isScanning ? (
            <div className="mt-1 flex items-center gap-1 text-xs text-muted-foreground">
              {msg.link_thumb ? (
                <Loader2 className="h-3 w-3 shrink-0 animate-spin" aria-hidden="true" />
              ) : null}
              <span>Đang kiểm tra an toàn liên kết…</span>
            </div>
          ) : msg.link_src ? (
            <div className="mt-1 truncate text-xs text-primary">{msg.link_src}</div>
          ) : null}
        </div>
      </div>
    </Button>
  );
}

export function CallCardMedia({ callCard }: { callCard: CallCardMeta }) {
  const renderIcon = () => {
    if (callCard.isVideo) {
      return <Video className="h-4.5 w-4.5" aria-hidden="true" />;
    }
    if (callCard.outcome === "missed") {
      return <PhoneMissed className="h-4.5 w-4.5" aria-hidden="true" />;
    }
    if (callCard.outcome === "rejected" || callCard.outcome === "cancelled") {
      return <PhoneOff className="h-4.5 w-4.5" aria-hidden="true" />;
    }
    if (callCard.outcome === "completed") {
      return callCard.isOutgoing ? (
        <PhoneOutgoing className="h-4.5 w-4.5" aria-hidden="true" />
      ) : (
        <PhoneIncoming className="h-4.5 w-4.5" aria-hidden="true" />
      );
    }
    return <Phone className="h-4.5 w-4.5" aria-hidden="true" />;
  };

  return (
    <div className="flex min-w-50 items-center gap-2.5">
      <div
        className={cn(
          "grid h-9 w-9 shrink-0 place-items-center rounded-full",
          callCard.isOutgoing
            ? callCard.isMissedOrFailed
              ? "bg-card text-destructive"
              : "bg-bubble-out-foreground/15 text-bubble-out-foreground"
            : callCard.isMissedOrFailed
              ? "bg-destructive/15 text-destructive"
              : "bg-online/15 text-online",
        )}
      >
        {renderIcon()}
      </div>
      <div>
        <div className="text-sm font-bold">{callCard.title}</div>
        <div
          className={cn(
            "text-xs tabular-nums",
            callCard.isOutgoing ? "text-bubble-out-foreground/85" : "text-muted-foreground",
          )}
        >
          {callCard.subtitle}
        </div>
      </div>
    </div>
  );
}
