import type {
  CallOutcome,
  ChatMessage,
  DeliveryState,
  ContactCardPayload,
  RichCardPayload,
  StickerItem,
} from "@/shared/types/ipc.generated";
import { formatCallDuration, jxlToJpgUrl } from "@/shared/utils/text";
import { extractPollIdFromMessage } from "./polls";

export function resolveMessageDomKey(
  msg: Pick<ChatMessage, "id" | "client_message_id" | "ts">,
  fallbackIndex = 0,
): string {
  return msg.id || msg.client_message_id || `${msg.ts}_${fallbackIndex}`;
}

export function stickerCacheKey(stickerId: number, cateId = 0): string {
  return `stk_${cateId}_${stickerId}`;
}

export function stickerThumbnailUrl(item: Pick<StickerItem, "sticker_id" | "cate_id">): string {
  if (item.cate_id === 0 && item.sticker_id >= 1 && item.sticker_id <= 30) {
    return `https://stc-chat.zdn.vn/images/stickers/default/thumb/${item.sticker_id}.png`;
  }
  return `https://api.zaloapp.com/api/emoticon/sticker/webpc?eid=${item.sticker_id}&size=130`;
}

export function uniqueReferenceIndex(messages: ChatMessage[], reference: string): number | null {
  const ref = reference.trim();
  if (!ref) return null;
  const byId = messages.reduce<number[]>((acc, m, idx) => {
    if (m.id === ref || m.client_message_id === ref) acc.push(idx);
    return acc;
  }, []);
  if (byId.length === 1) return byId[0] ?? null;
  if (byId.length > 1) return null;
  const byText = messages.reduce<number[]>((acc, m, idx) => {
    if (m.text === ref) acc.push(idx);
    return acc;
  }, []);
  if (byText.length === 1) return byText[0] ?? null;
  if (byText.length > 1) return null;
  if (/^\d{10,16}$/.test(ref)) {
    const byTs = messages.reduce<number[]>((acc, m, idx) => {
      if (m.ts > 0 && String(m.ts) === ref) acc.push(idx);
      return acc;
    }, []);
    return byTs.length === 1 ? (byTs[0] ?? null) : null;
  }
  return null;
}

export interface CallCardMeta {
  title: string;
  subtitle: string;
  isMissedOrFailed: boolean;
  isVideo: boolean;
  outcome?: CallOutcome;
  isOutgoing?: boolean;
}

const ENGLISH_CALL_PATTERN =
  /^(?:incoming|outgoing|missed|rejected|cancelled|canceled)(?:\s+(?:audio|voice|video))?\s+call\b/i;

export function parseCallCard(msg: ChatMessage): CallCardMeta | null {
  const txt = msg.text.trim();
  const lower = txt.toLowerCase();
  const isVideo = lower.includes("video");

  if (msg.kind === "call") {
    const outcome = msg.call_outcome ?? undefined;
    const directionLabel = msg.is_outgoing ? "Cuộc gọi đi" : "Cuộc gọi đến";

    if (outcome === "completed") {
      const dur =
        typeof msg.call_duration_secs === "number"
          ? formatCallDuration(msg.call_duration_secs)
          : "";
      return {
        title: isVideo ? "Cuộc gọi video" : "Cuộc gọi thoại",
        subtitle: dur ? `${directionLabel} · ${dur}` : directionLabel,
        isMissedOrFailed: false,
        isVideo,
        outcome,
        isOutgoing: msg.is_outgoing,
      };
    }

    if (outcome === "missed") {
      return {
        title: "Cuộc gọi nhỡ",
        subtitle: msg.is_outgoing ? "Không có phản hồi" : "Cuộc gọi đến bị nhỡ",
        isMissedOrFailed: true,
        isVideo,
        outcome,
        isOutgoing: msg.is_outgoing,
      };
    }

    if (outcome === "rejected") {
      return {
        title: "Cuộc gọi bị từ chối",
        subtitle: msg.is_outgoing ? "Người nhận đã từ chối" : "Đã từ chối",
        isMissedOrFailed: true,
        isVideo,
        outcome,
        isOutgoing: msg.is_outgoing,
      };
    }

    if (outcome === "cancelled") {
      return {
        title: "Đã hủy cuộc gọi",
        subtitle: "Cuộc gọi đi đã hủy",
        isMissedOrFailed: true,
        isVideo,
        outcome,
        isOutgoing: msg.is_outgoing,
      };
    }

    const missed =
      lower.includes("nhỡ") ||
      lower.includes("từ chối") ||
      lower.includes("hủy") ||
      lower.includes("missed") ||
      lower.includes("rejected") ||
      lower.includes("cancel");
    return {
      title: isVideo ? "Cuộc gọi video" : "Cuộc gọi thoại",
      subtitle: txt.replace(/^\[|\]$/g, "") || directionLabel,
      isMissedOrFailed: missed,
      isVideo,
      isOutgoing: msg.is_outgoing,
    };
  }

  const isCall =
    txt.startsWith("[Cuộc gọi") ||
    txt.startsWith("Cuộc gọi") ||
    ENGLISH_CALL_PATTERN.test(txt) ||
    (msg.kind === "action" && (lower.includes("cuộc gọi") || lower.includes("call")));
  if (!isCall) return null;

  const isMissed = lower.includes("nhỡ") || lower.includes("missed");
  const isRejected = lower.includes("từ chối") || lower.includes("rejected");
  const isCancelled = lower.includes("hủy") || lower.includes("cancel");
  const isIncoming = lower.includes("đến") || lower.includes("incoming");
  const isOutgoing = lower.includes("đi") || lower.includes("outgoing") || msg.is_outgoing;

  if (isMissed) {
    return {
      title: isOutgoing ? "Cuộc gọi nhỡ" : "Bạn đã bỏ lỡ",
      subtitle: isVideo ? "Cuộc gọi video" : "Cuộc gọi thoại",
      isMissedOrFailed: true,
      isVideo,
      outcome: "missed",
      isOutgoing,
    };
  }
  if (isRejected) {
    return {
      title: "Cuộc gọi bị từ chối",
      subtitle: isVideo ? "Cuộc gọi video" : "Cuộc gọi thoại",
      isMissedOrFailed: true,
      isVideo,
      outcome: "rejected",
      isOutgoing,
    };
  }
  if (isCancelled) {
    return {
      title: "Đã hủy cuộc gọi",
      subtitle: isVideo ? "Cuộc gọi video" : "Cuộc gọi thoại",
      isMissedOrFailed: true,
      isVideo,
      outcome: "cancelled",
      isOutgoing,
    };
  }
  if (ENGLISH_CALL_PATTERN.test(txt)) {
    const title = isVideo
      ? isIncoming
        ? "Cuộc gọi video đến"
        : "Cuộc gọi video đi"
      : isIncoming
        ? "Cuộc gọi thoại đến"
        : "Cuộc gọi thoại đi";
    return {
      title,
      subtitle: isVideo ? "Cuộc gọi video" : "Cuộc gọi thoại",
      isMissedOrFailed: false,
      isVideo,
      outcome: "completed",
      isOutgoing,
    };
  }
  return {
    title: isVideo ? "Cuộc gọi video" : "Cuộc gọi thoại",
    subtitle: txt.replace(/^\[|\]$/g, ""),
    isMissedOrFailed: false,
    isVideo,
    outcome: "completed",
    isOutgoing,
  };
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

export type MessageBubbleClassification =
  | { kind: "recalled" }
  | { kind: "sticker" }
  | { kind: "poll"; pollId: number | null }
  | { kind: "rich_card"; card: RichCardPayload }
  | { kind: "call"; callCard: CallCardMeta }
  | { kind: "video" }
  | { kind: "photo" }
  | { kind: "file" }
  | { kind: "text" };

export const RECALLED_PLACEHOLDER = "[Tin nhắn đã thu hồi]";

export function isOaMessage(msg: Pick<ChatMessage, "kind" | "rich_card" | "wire_ref">): boolean {
  if (msg.kind === "oa") return true;
  if (msg.rich_card?.kind === "oa") return true;
  const orig = msg.wire_ref?.original_type;
  return typeof orig === "string" && orig.toLowerCase() === "chat.list.action";
}

export function isSafeCardUrl(raw: string | null | undefined): string | null {
  const trimmed = raw?.trim();
  if (!trimmed) return null;
  try {
    const parsed = new URL(trimmed);
    return parsed.protocol === "https:" || parsed.protocol === "http:" ? trimmed : null;
  } catch {
    return null;
  }
}

export function isRecalledMessage(
  msg: Pick<ChatMessage, "text" | "kind" | "is_recalled">,
): boolean {
  return (
    Boolean(msg.is_recalled) || msg.kind === "recall" || msg.text.trim() === RECALLED_PLACEHOLDER
  );
}

export function hasOriginalMessageContent(
  msg: Pick<
    ChatMessage,
    "text" | "sticker_id" | "link_url" | "link_thumb" | "call_outcome" | "poll_id"
  >,
): boolean {
  const trimmed = msg.text.trim();
  return (
    (trimmed !== "" && trimmed !== RECALLED_PLACEHOLDER) ||
    Boolean(msg.sticker_id) ||
    Boolean(msg.link_url) ||
    Boolean(msg.link_thumb) ||
    Boolean(msg.call_outcome) ||
    msg.poll_id != null
  );
}

export function isPreservedRecalledMessage(
  msg: Pick<
    ChatMessage,
    | "text"
    | "kind"
    | "is_recalled"
    | "sticker_id"
    | "link_url"
    | "link_thumb"
    | "call_outcome"
    | "poll_id"
  >,
  preserveRecalledMessages: boolean,
): boolean {
  return preserveRecalledMessages && isRecalledMessage(msg) && hasOriginalMessageContent(msg);
}

export function formatThreadMessagePreview(
  msg: Pick<
    ChatMessage,
    | "text"
    | "kind"
    | "is_recalled"
    | "sticker_id"
    | "link_url"
    | "link_thumb"
    | "call_outcome"
    | "poll_id"
  >,
  preserveRecalledMessages = false,
): string {
  if (isRecalledMessage(msg)) {
    if (isPreservedRecalledMessage(msg, preserveRecalledMessages)) {
      const cleaned = msg.text.replace(/\n/g, " ").trim();
      if (cleaned) return `[Đã thu hồi] ${cleaned}`;
    }
    return RECALLED_PLACEHOLDER;
  }
  return msg.text.replace(/\n/g, " ");
}

export function buildGoogleMapsUrl(
  latitude: number | null | undefined,
  longitude: number | null | undefined,
): string | null {
  if (
    typeof latitude !== "number" ||
    typeof longitude !== "number" ||
    !Number.isFinite(latitude) ||
    !Number.isFinite(longitude) ||
    latitude < -90 ||
    latitude > 90 ||
    longitude < -180 ||
    longitude > 180
  ) {
    return null;
  }
  return `https://www.google.com/maps?q=${latitude.toFixed(6)},${longitude.toFixed(6)}`;
}

function tryParseJsonObject(raw: string | null | undefined): Record<string, unknown> | null {
  const trimmed = raw?.trim();
  if (!trimmed || !trimmed.startsWith("{") || trimmed.length > 65_536) return null;
  try {
    const parsed: unknown = JSON.parse(trimmed);
    if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
      return parsed as Record<string, unknown>;
    }
  } catch {
    return null;
  }
  return null;
}

function pickNonEmptyString(obj: Record<string, unknown>, keys: readonly string[]): string | null {
  for (const key of keys) {
    const val = obj[key];
    if (typeof val === "string" && val.trim().length > 0) {
      return val.trim();
    }
  }
  return null;
}

export function extractLegacyContactCard(msg: ChatMessage): ContactCardPayload | null {
  const descObj = tryParseJsonObject(msg.link_desc);
  const textObj = tryParseJsonObject(msg.text);
  const candidates = [descObj, textObj].filter(
    (item): item is Record<string, unknown> => item !== null,
  );
  if (candidates.length === 0) return null;

  let source: Record<string, unknown> | null = null;
  let qrCodeUrl: string | null = null;
  for (const candidate of candidates) {
    const rawQr = pickNonEmptyString(candidate, ["qrCodeUrl", "qr_code_url", "qrUrl"]);
    const safeQr = isSafeCardUrl(rawQr);
    if (safeQr) {
      source = candidate;
      qrCodeUrl = safeQr;
      break;
    }
  }
  if (!source || !qrCodeUrl) return null;

  const userId = pickNonEmptyString(source, ["gUid", "userId", "uid", "user_id", "id"]) ?? "";
  const phone = pickNonEmptyString(source, ["phone", "phoneNumber", "phone_number"]);
  const trimmedText = !textObj ? msg.text.trim() : "";
  const plainTextName =
    trimmedText && !(trimmedText.startsWith("[") && trimmedText.endsWith("]")) ? trimmedText : "";
  const displayName =
    msg.link_title?.trim() ||
    pickNonEmptyString(source, ["title", "displayName", "dName", "name"]) ||
    plainTextName ||
    "";

  return {
    user_id: userId,
    display_name: displayName,
    avatar: isSafeCardUrl(msg.link_thumb),
    phone,
    qr_code_url: qrCodeUrl,
    href: isSafeCardUrl(msg.link_url),
  };
}

export function classifyMessageBubble(
  msg: ChatMessage,
  options?: { preserveRecalledMessages?: boolean },
): MessageBubbleClassification {
  const preserveRecalled = options?.preserveRecalledMessages ?? false;
  if (isRecalledMessage(msg) && !isPreservedRecalledMessage(msg, preserveRecalled)) {
    return { kind: "recalled" };
  }
  if (msg.sticker_id) return { kind: "sticker" };
  const pollId = extractPollIdFromMessage(msg);
  if (msg.kind === "poll" || pollId !== null) return { kind: "poll", pollId };
  if (msg.rich_card) return { kind: "rich_card", card: msg.rich_card };
  const legacyContact = extractLegacyContactCard(msg);
  if (legacyContact) {
    return { kind: "rich_card", card: { kind: "contact_card", ...legacyContact } };
  }
  const callCard = parseCallCard(msg);
  if (callCard) return { kind: "call", callCard };
  if (isVideoMessage(msg) && Boolean(msg.link_url)) return { kind: "video" };
  if (isPhotoMessage(msg) && Boolean(msg.link_thumb ?? msg.link_url ?? isGifUrl(msg.text))) {
    return { kind: "photo" };
  }
  if (isFileMessage(msg) && Boolean(msg.link_url)) return { kind: "file" };
  return { kind: "text" };
}

export interface ThreadSharedMedia {
  photos: ChatMessage[];
  files: ChatMessage[];
  links: ChatMessage[];
}

export function extractThreadSharedMedia(
  messages: readonly ChatMessage[],
  limits: { photos?: number; files?: number; links?: number } = {},
): ThreadSharedMedia {
  const maxPhotos = limits.photos ?? 12;
  const maxFiles = limits.files ?? 10;
  const maxLinks = limits.links ?? 10;
  const photos: ChatMessage[] = [];
  const files: ChatMessage[] = [];
  const links: ChatMessage[] = [];

  for (let i = messages.length - 1; i >= 0; i -= 1) {
    const m = messages[i];
    if (!m || isRecalledMessage(m)) continue;
    const classified = classifyMessageBubble(m);
    if (classified.kind === "photo") {
      if (photos.length < maxPhotos) photos.push(m);
    } else if (classified.kind === "file") {
      if (files.length < maxFiles) files.push(m);
    } else if (classified.kind === "text" && m.link_url) {
      if (links.length < maxLinks) links.push(m);
    }
    if (photos.length >= maxPhotos && files.length >= maxFiles && links.length >= maxLinks) {
      break;
    }
  }

  return { photos, files, links };
}

export interface PhotoMediaUrls {
  rawUrl: string;
  isGif: boolean;
  isHd: boolean;
  initialSrc: string;
  fallbackSrc: string;
  fullUrl: string;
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

const DELIVERY_RANK: Record<DeliveryState, number> = {
  Unknown: 0,
  Pending: 1,
  DeliveryUnknown: 2,
  Failed: 3,
  ServerAccepted: 4,
  Delivered: 5,
  Read: 6,
};

export function mergeDeliveryState(
  current?: DeliveryState,
  incoming?: DeliveryState,
): DeliveryState {
  const cur: DeliveryState = current ?? "Unknown";
  const inc: DeliveryState = incoming ?? "Unknown";
  return DELIVERY_RANK[inc] > DELIVERY_RANK[cur] ? inc : cur;
}

export function resolveDeliveryLabel(
  msg: Pick<ChatMessage, "is_outgoing" | "delivery">,
): { label: string; emphasized: boolean } | null {
  if (!msg.is_outgoing) return null;
  const delivery = msg.delivery as string | undefined;
  if (delivery === "seen" || delivery === "Read") {
    return { label: "· Đã xem", emphasized: true };
  }
  if (delivery === "delivered" || delivery === "Delivered") {
    return { label: "· Đã nhận", emphasized: false };
  }
  if (delivery === "sent" || delivery === "ServerAccepted") {
    return { label: "· Đã gửi", emphasized: false };
  }
  if (delivery === "Pending") {
    return { label: "· Đang gửi", emphasized: false };
  }
  if (delivery === "Failed") {
    return { label: "· Gửi lỗi", emphasized: true };
  }
  return null;
}
