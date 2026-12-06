import {
  classifyMessageBubble,
  isOaMessage,
  isRecalledMessage,
  resolvePhotoMediaUrls,
  resolveVideoFileName,
} from "@/shared/domain/messages";
import type { ChatMessage } from "@/shared/types/ipc.generated";

export function isForwardableMessage(msg: ChatMessage): boolean {
  return !isRecalledMessage(msg) && !isOaMessage(msg) && msg.kind !== "call";
}

export function resolveDownloadableMedia(
  msg: ChatMessage,
): { url: string; fileName: string } | null {
  if (isRecalledMessage(msg)) return null;
  const bubble = classifyMessageBubble(msg);
  if (bubble.kind === "photo") {
    const { fullUrl } = resolvePhotoMediaUrls(msg);
    const url = fullUrl.trim();
    if (!url) return null;
    const fileName = msg.link_title?.trim() || `alolite_${msg.ts}.jpg`;
    return { url, fileName };
  }
  if (bubble.kind === "video") {
    const url = msg.link_url?.trim() ?? "";
    if (!url) return null;
    return { url, fileName: resolveVideoFileName(msg.link_title) };
  }
  if (bubble.kind === "file") {
    const url = msg.link_url?.trim() ?? "";
    if (!url) return null;
    const fileName = msg.link_title?.trim() || "attachment";
    return { url, fileName };
  }
  return null;
}

export function orderSelectedMessages(
  visibleMessages: readonly ChatMessage[],
  selectedKeys: readonly string[],
  resolveKey: (msg: ChatMessage, idx: number) => string,
): ChatMessage[] {
  if (selectedKeys.length === 0) return [];
  const keySet = new Set(selectedKeys);
  const selected: ChatMessage[] = [];
  for (let i = 0; i < visibleMessages.length; i += 1) {
    const msg = visibleMessages[i];
    if (!msg) continue;
    const key = resolveKey(msg, i);
    if (keySet.has(key)) {
      selected.push(msg);
    }
  }
  return selected;
}

export interface SelectionSummary {
  total: number;
  forwardable: ChatMessage[];
  downloadable: { msg: ChatMessage; url: string; fileName: string }[];
  deletable: ChatMessage[];
}

export function summarizeSelection(selected: readonly ChatMessage[]): SelectionSummary {
  const forwardable: ChatMessage[] = [];
  const downloadable: { msg: ChatMessage; url: string; fileName: string }[] = [];
  const deletable: ChatMessage[] = [];

  for (const msg of selected) {
    deletable.push(msg);
    if (isForwardableMessage(msg)) {
      forwardable.push(msg);
    }
    const media = resolveDownloadableMedia(msg);
    if (media) {
      downloadable.push({ msg, ...media });
    }
  }

  return {
    total: selected.length,
    forwardable,
    downloadable,
    deletable,
  };
}
