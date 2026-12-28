import type { ChatMessage } from "@/shared/types/ipc.generated";
import { formatCallDuration } from "@/shared/utils/text";
import type { CallCardMeta } from "../messages.types";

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
