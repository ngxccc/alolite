import type { ChatMessage, DeliveryState } from "@/shared/types/ipc.generated";
import { RECALLED_PLACEHOLDER } from "../messages.constants";

export function resolveMessageDomKey(
  msg: Pick<ChatMessage, "id" | "client_message_id" | "ts">,
  fallbackIndex = 0,
): string {
  return msg.id || msg.client_message_id || `${msg.ts}_${fallbackIndex}`;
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
