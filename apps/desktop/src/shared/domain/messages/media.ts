import type { ChatMessage, StickerItem } from "@/shared/types/ipc.generated";
import { jxlToJpgUrl } from "@/shared/utils/text";
import type { PhotoMediaUrls } from "../messages.types";

export function stickerThumbnailUrl(item: Pick<StickerItem, "sticker_id" | "cate_id">): string {
  if (item.cate_id === 0 && item.sticker_id >= 1 && item.sticker_id <= 30) {
    return `https://stc-chat.zdn.vn/images/stickers/default/thumb/${item.sticker_id}.png`;
  }
  return `https://api.zaloapp.com/api/emoticon/sticker/webpc?eid=${item.sticker_id}&size=130`;
}

export function isGifUrl(url?: string | null): boolean {
  if (!url) return false;
  const lower = url.toLowerCase();
  return /\.gif(\?|$)/i.test(lower) || lower.includes("zgif");
}

export function isImageUrl(url?: string | null): boolean {
  if (!url) return false;
  if (isGifUrl(url)) return true;
  const lower = url.toLowerCase();
  return (
    /\.(jpe?g|png|webp|jxl|bmp|avif)(\?|$)/i.test(lower) ||
    lower.includes("photo-stal") ||
    lower.includes("zdn.vn/gr/jpg") ||
    lower.includes("zdn.vn/gr/jxl")
  );
}

export function isVideoUrl(url?: string | null): boolean {
  if (!url) return false;
  const lower = url.toLowerCase();
  return (
    /\.(mp4|webm|mov|m4v)(\?|$)/i.test(lower) ||
    lower.includes("video-stal") ||
    lower.includes(".dlmd.me/")
  );
}

export function isVideoMessage(msg: ChatMessage): boolean {
  if (msg.sticker_id) return false;
  if (msg.kind === "video") return true;
  if (msg.link_src === "Video Zalo" || msg.text.trim() === "[Video]") return true;
  return isVideoUrl(msg.link_url);
}

export function isPhotoMessage(msg: ChatMessage): boolean {
  if (msg.sticker_id || isVideoMessage(msg)) return false;
  if (msg.kind === "photo" || msg.kind === "gif") return true;
  if (
    msg.link_src === "Hình ảnh Zalo" ||
    msg.link_title === "[Hình ảnh]" ||
    msg.link_title === "[Photo]"
  ) {
    return true;
  }
  if (isImageUrl(msg.link_url) || isImageUrl(msg.link_title)) {
    return true;
  }
  const t = msg.text.trim();
  return (
    t === "[Hình ảnh]" ||
    t.startsWith("[Hình ảnh] ") ||
    t === "[Photo]" ||
    t.startsWith("[Photo] ") ||
    t === "[GIF]" ||
    isImageUrl(t)
  );
}

export function isFileMessage(msg: ChatMessage): boolean {
  if (isVideoMessage(msg) || isPhotoMessage(msg)) return false;
  if (msg.kind === "file") return true;
  return Boolean(msg.link_url && msg.link_src?.includes("Tập tin"));
}

export function stripFallbackMediaPrefix(text: string): string {
  return text.replace(/^\[(?:Link|Photo|Video|File|Hình ảnh|Tập tin)\]\s+/i, "");
}

function isLocalDeviceUri(value: string): boolean {
  return /^(?:content|file|ph|assets-library):\/\//i.test(value.trim());
}

export function shouldHideMediaCaption(msg: ChatMessage): boolean {
  const t = msg.text.trim();
  if (!t) return true;
  if (
    t === "[Hình ảnh]" ||
    t === "[Photo]" ||
    t === "[Video]" ||
    t === "[GIF]" ||
    t === msg.link_url?.trim() ||
    isImageUrl(t) ||
    isVideoUrl(t) ||
    isLocalDeviceUri(t)
  ) {
    return true;
  }
  if (t.startsWith("[Tập tin]") && (isPhotoMessage(msg) || isVideoMessage(msg))) {
    return true;
  }
  return false;
}

function isTruthyHdValue(raw: unknown): boolean {
  if (typeof raw === "boolean") return raw;
  if (typeof raw === "number") return Number.isFinite(raw) && raw > 0;
  if (typeof raw === "string") {
    const trimmed = raw.trim().toLowerCase();
    if (!trimmed || trimmed === "0" || trimmed === "false" || trimmed === "null") {
      return false;
    }
    return true;
  }
  return false;
}

function isPositiveSizeValue(raw: unknown): boolean {
  if (typeof raw === "number") return Number.isFinite(raw) && raw > 0;
  if (typeof raw === "string") {
    const parsed = Number(raw.trim());
    return Number.isFinite(parsed) && parsed > 0;
  }
  return false;
}

function hasHdMetadataInValue(value: unknown, depth = 0): boolean {
  if (!value || depth > 4) return false;
  if (typeof value === "string") {
    const trimmed = value.trim();
    if (!trimmed.startsWith("{")) return false;
    try {
      return hasHdMetadataInValue(JSON.parse(trimmed), depth + 1);
    } catch {
      return false;
    }
  }
  if (typeof value !== "object" || Array.isArray(value)) return false;
  const rec = value as Record<string, unknown>;
  if (
    isTruthyHdValue(rec.isHd ?? rec.is_hd ?? rec.isHD) ||
    isTruthyHdValue(rec.hdUrl ?? rec.hd_url ?? rec.hd) ||
    isPositiveSizeValue(rec.hdSize ?? rec.hdsize ?? rec.hd_size)
  ) {
    return true;
  }
  if (rec.params !== undefined && hasHdMetadataInValue(rec.params, depth + 1)) {
    return true;
  }
  if (rec.content !== undefined && hasHdMetadataInValue(rec.content, depth + 1)) {
    return true;
  }
  if (rec.meta !== undefined && hasHdMetadataInValue(rec.meta, depth + 1)) {
    return true;
  }
  return false;
}

export function isHdPhotoMessage(msg: ChatMessage): boolean {
  if (hasHdMetadataInValue(msg.wire_ref?.fields)) return true;
  if (hasHdMetadataInValue(msg.history_source)) return true;
  return false;
}

export function resolvePhotoMediaUrls(msg: ChatMessage): PhotoMediaUrls {
  const rawUrl = msg.link_url ?? (isGifUrl(msg.text) ? msg.text.trim() : "");
  const isGif = msg.kind === "gif" || isGifUrl(rawUrl) || isGifUrl(msg.link_title);
  const isHd = !isGif && isHdPhotoMessage(msg);
  const initialSrc = isGif
    ? rawUrl || jxlToJpgUrl(msg.link_thumb ?? "")
    : jxlToJpgUrl(msg.link_thumb ?? rawUrl);
  const fallbackSrc = isGif ? jxlToJpgUrl(msg.link_thumb ?? "") : jxlToJpgUrl(rawUrl);
  const fullUrl = rawUrl || initialSrc;
  return { rawUrl, isGif, isHd, initialSrc, fallbackSrc, fullUrl };
}

export function resolveVideoFileName(linkTitle?: string | null): string {
  if (linkTitle && !linkTitle.startsWith("[")) {
    return linkTitle.endsWith(".mp4") ? linkTitle : `${linkTitle}.mp4`;
  }
  return "video.mp4";
}

export function formatFileSize(desc?: string): string {
  if (!desc) return "";
  if (/[KMG]B/i.test(desc)) return desc;
  const n = parseFloat(desc);
  if (Number.isNaN(n)) return desc;
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}
