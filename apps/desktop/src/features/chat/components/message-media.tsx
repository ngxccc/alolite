import { useUIStore, openSafeExternalUrl } from "@/stores";
import { useEffect, useState, type ReactNode } from "react";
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
import { getIpcClient } from "@/shared/api/ipc";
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
    void getIpcClient().fetchStickerDetail(sid);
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

function PhotoAlbumCell({
  msg,
  onOpenViewer,
  wrapCell,
}: {
  msg: ChatMessage;
  onOpenViewer: (texKey: string, fullUrl: string) => void;
  wrapCell?: (msg: ChatMessage, node: ReactNode) => ReactNode;
}) {
  const { initialSrc, fallbackSrc, fullUrl } = resolvePhotoMediaUrls(msg);
  const [src, setSrc] = useState(initialSrc);
  const [loadFailed, setLoadFailed] = useState(false);
  const key = `img_${msg.id || msg.ts}`;

  useEffect(() => {
    setSrc(initialSrc);
    setLoadFailed(false);
  }, [initialSrc]);

  const cellButton = (
    <Button
      type="button"
      variant="ghost"
      aria-label={msg.link_title ? `Xem ảnh: ${msg.link_title}` : "Xem ảnh phóng to"}
      onClick={() => onOpenViewer(key, fullUrl)}
      className="relative aspect-square h-full w-full cursor-zoom-in overflow-hidden rounded-none bg-muted p-0 hover:bg-transparent"
    >
      {src && !loadFailed ? (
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
          className="h-full w-full object-cover transition-transform duration-150 hover:scale-[1.02]"
        />
      ) : (
        <span className="flex h-full w-full items-center justify-center text-muted-foreground">
          <ImageOff className="size-5" aria-hidden="true" />
        </span>
      )}
    </Button>
  );

  return wrapCell ? wrapCell(msg, cellButton) : cellButton;
}

export function PhotoAlbumGrid({
  items,
  onOpenViewer,
  wrapCell,
}: {
  items: readonly { msg: ChatMessage; msgKey: string }[];
  onOpenViewer: (msg: ChatMessage, texKey: string, fullUrl: string) => void;
  wrapCell?: (msg: ChatMessage, node: ReactNode) => ReactNode;
}) {
  const colsClass = items.length === 2 || items.length === 4 ? "grid-cols-2" : "grid-cols-3";
  return (
    <div className={cn("grid w-72 gap-0.5 sm:w-80", colsClass)}>
      {items.map((item) => (
        <PhotoAlbumCell
          key={item.msgKey}
          msg={item.msg}
          onOpenViewer={(texKey, fullUrl) => onOpenViewer(item.msg, texKey, fullUrl)}
          wrapCell={wrapCell}
        />
      ))}
    </div>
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
  onOpenVideo,
  onNotify,
}: {
  msg: ChatMessage;
  mentionNames?: readonly string[];
  downloadDir: string;
  flush?: boolean;
  inlineVideoSupported: boolean;
  inlineVideoReason: string | null;
  onOpenVideo: (videoUrl: string, posterUrl: string | undefined, fileName: string) => void;
  onNotify: (message: string) => void;
}) {
  const [blockedClick, setBlockedClick] = useState(false);
  const [posterFailed, setPosterFailed] = useState(false);
  const videoUrl = msg.link_url ?? "";
  const posterUrl = msg.link_thumb ? jxlToJpgUrl(msg.link_thumb) : undefined;
  const fileName = resolveVideoFileName(msg.link_title);

  useEffect(() => {
    setBlockedClick(false);
    setPosterFailed(false);
  }, [videoUrl, posterUrl]);

  const unsupportedMessage =
    inlineVideoReason ??
    "Thiếu GStreamer (gst-plugins-good / gst-libav) nên không thể phát video trực tiếp.";

  return (
    <div className={cn("flex flex-col", !flush && "gap-1.5")}>
      {videoUrl ? (
        <Button
          type="button"
          variant="ghost"
          onClick={() => {
            if (!inlineVideoSupported) {
              if (blockedClick) {
                void getIpcClient().openExternalUrl(videoUrl);
              } else {
                setBlockedClick(true);
                onNotify(unsupportedMessage);
              }
            } else {
              onOpenVideo(videoUrl, posterUrl, fileName);
            }
          }}
          className={cn(
            "group/vid relative flex h-auto min-h-37.5 max-w-80 min-w-55 cursor-pointer items-center justify-center overflow-hidden bg-black/80 p-0",
            flush ? "w-full rounded-none border-0" : "rounded-[6px] border border-border",
          )}
        >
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
          {!inlineVideoSupported ? (
            <div className="absolute right-0 bottom-2 left-0 flex justify-center">
              <span className="rounded bg-black/60 px-2 py-0.5 text-xs text-white/80">
                Nhấn để xem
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
          onClick={() =>
            void getIpcClient()
              .downloadFile(videoUrl, fileName, downloadDir)
              .catch(() => undefined)
          }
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
          void getIpcClient()
            .downloadFile(msg.link_url!, msg.link_title ?? "attachment", downloadDir)
            .catch(() => undefined)
        }
      >
        <Download className="h-4 w-4" />
      </Button>
    </div>
  );
}

function resolveLinkHostname(rawUrl: string): string {
  try {
    return new URL(rawUrl).hostname.replace(/^www\./i, "");
  } catch {
    return rawUrl;
  }
}

export function LinkPreviewCard({ msg }: { msg: ChatMessage }) {
  const linkUrl = msg.link_url?.trim() ?? "";
  const sourceKey = `msg:${msg.id || msg.ts}`;
  const isScanning = useUIStore((s) => Boolean(linkUrl && s.scanningExternalUrl === sourceKey));
  if (!linkUrl) return null;

  const hostname = resolveLinkHostname(linkUrl);
  const rawTitle = msg.link_title?.trim() ?? "";
  const rawDesc = msg.link_desc?.trim() ?? "";
  const isTitleRawUrl = !rawTitle || /^https?:\/\//i.test(rawTitle) || rawTitle === linkUrl;
  const displayTitle = !isTitleRawUrl ? rawTitle : rawDesc || hostname;
  const displayDesc = !isTitleRawUrl ? rawDesc : "";
  const displaySource = msg.link_src?.trim() || hostname;

  return (
    <Button
      type="button"
      variant="ghost"
      disabled={isScanning}
      aria-busy={isScanning}
      onClick={() => void openSafeExternalUrl(linkUrl, sourceKey)}
      className="mt-2 flex h-auto w-full max-w-85 flex-col items-stretch overflow-hidden rounded-lg border border-border bg-card p-0 text-left font-normal whitespace-normal text-card-foreground transition-colors hover:bg-accent/50"
    >
      {msg.link_thumb ? (
        <img
          src={msg.link_thumb}
          alt={displayTitle}
          loading="lazy"
          className="h-36 w-full border-b border-border/60 object-cover"
        />
      ) : null}
      <div className="flex min-w-0 flex-col gap-1 p-2.5">
        <div className="line-clamp-2 text-sm leading-snug font-semibold text-foreground">
          {displayTitle}
        </div>
        {displayDesc ? (
          <div className="line-clamp-2 text-xs leading-relaxed text-muted-foreground">
            {displayDesc}
          </div>
        ) : null}
        <div className="flex items-center gap-1.5 pt-0.5 text-xs text-primary">
          {isScanning ? (
            <Loader2 className="h-3 w-3 shrink-0 animate-spin" aria-hidden="true" />
          ) : (
            <ExternalLink className="h-3 w-3 shrink-0" aria-hidden="true" />
          )}
          <span className="truncate">
            {isScanning ? "Đang kiểm tra an toàn liên kết…" : displaySource}
          </span>
        </div>
      </div>
    </Button>
  );
}

export function CallCardMedia({
  callCard,
  onCallBack,
}: {
  callCard: CallCardMeta;
  onCallBack?: (isVideo: boolean) => void;
}) {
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
    <div className="flex min-w-52 flex-col gap-2">
      <div className="flex items-center gap-2.5">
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
        <div className="min-w-0">
          <div
            className={cn(
              "text-sm font-semibold",
              !callCard.isOutgoing && callCard.isMissedOrFailed && "text-destructive",
            )}
          >
            {callCard.title}
          </div>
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
      {onCallBack ? (
        <Button
          type="button"
          variant="ghost"
          size="xs"
          onClick={() => onCallBack(callCard.isVideo)}
          className={cn(
            "h-7 w-full rounded-md border-t pt-1 text-xs font-semibold",
            callCard.isOutgoing
              ? "border-bubble-out-foreground/20 text-bubble-out-foreground hover:bg-bubble-out-foreground/10 hover:text-bubble-out-foreground"
              : "border-border text-primary hover:bg-accent hover:text-primary",
          )}
        >
          Gọi lại
        </Button>
      ) : null}
    </div>
  );
}
