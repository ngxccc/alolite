import type { ChatMessage, ContactCardPayload } from "@/shared/types/ipc.generated";
import type { MessageBubbleClassification, ThreadSharedMedia } from "../messages.types";
import { extractPollIdFromMessage } from "../polls";
import { parseCallCard } from "./call-card";
import { isPreservedRecalledMessage, isRecalledMessage } from "./delivery-and-preview";
import { isFileMessage, isGifUrl, isPhotoMessage, isVideoMessage } from "./media";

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
