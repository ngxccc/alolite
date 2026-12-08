import type {
  SelectableMessageOptions,
  SelectionSummary,
  SequentialBatchResult,
} from "./multi-select.types";
export type {
  SelectableMessageOptions,
  SelectionSummary,
  SequentialBatchResult,
} from "./multi-select.types";
import { formatIpcError } from "@/shared/commands";
import {
  classifyMessageBubble,
  isOaMessage,
  isRecalledMessage,
  resolvePhotoMediaUrls,
  resolveVideoFileName,
} from "@/shared/domain/messages";
import type { ChatMessage } from "@/shared/types/ipc.generated";

const NON_SELECTABLE_MESSAGE_KINDS = new Set(["system", "action", "info_chat", "delete"]);
const PLACEHOLDER_MEDIA_TITLE_RE = /^\[[^\]]+\]$/;

export function isSelectableMessage(
  msg: ChatMessage,
  options: SelectableMessageOptions = {},
): boolean {
  if (options.isPollActivityOnly) return false;
  if (msg.kind && NON_SELECTABLE_MESSAGE_KINDS.has(msg.kind)) return false;
  const bubble = classifyMessageBubble(msg, {
    preserveRecalledMessages: options.preserveRecalledMessages ?? true,
  });
  return bubble.kind !== "recalled";
}

export function isForwardableMessage(msg: ChatMessage): boolean {
  if (isRecalledMessage(msg) || isOaMessage(msg)) return false;
  if (msg.kind && NON_SELECTABLE_MESSAGE_KINDS.has(msg.kind)) return false;
  if (msg.kind === "call") return false;
  const bubble = classifyMessageBubble(msg);
  return bubble.kind !== "call" && bubble.kind !== "recalled";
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
    const rawTitle = msg.link_title?.trim() ?? "";
    const fileName =
      rawTitle && !PLACEHOLDER_MEDIA_TITLE_RE.test(rawTitle) ? rawTitle : `alolite_${msg.ts}.jpg`;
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

export function summarizeSelection(selected: readonly ChatMessage[]): SelectionSummary {
  const forwardable: ChatMessage[] = [];
  const downloadable: { msg: ChatMessage; url: string; fileName: string }[] = [];
  const deletable: ChatMessage[] = [];

  for (const msg of selected) {
    if (!(msg.kind && NON_SELECTABLE_MESSAGE_KINDS.has(msg.kind))) {
      deletable.push(msg);
    }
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

export async function runSequentialBatch<T>(
  items: readonly T[],
  execute: (item: T) => Promise<void>,
  options: { getSessionKey?: () => string | null } = {},
): Promise<SequentialBatchResult> {
  const startSessionKey = options.getSessionKey?.();
  let succeeded = 0;
  let failed = 0;
  let lastError: string | null = null;

  for (const item of items) {
    if (options.getSessionKey && options.getSessionKey() !== startSessionKey) {
      return { succeeded, failed, aborted: true, lastError };
    }
    try {
      await execute(item);
      succeeded += 1;
    } catch (err) {
      failed += 1;
      lastError = formatIpcError(err) || lastError;
    }
  }

  return { succeeded, failed, aborted: false, lastError };
}
