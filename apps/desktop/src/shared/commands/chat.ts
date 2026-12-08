import type { LocalHistoryCursor } from "./chat.types";
export type { LocalHistoryCursor } from "./chat.types";
import { formatIpcError, getIpcClient } from "@/shared/api/ipc";
import { useUIStore } from "@/stores";
import type {
  ChatMessage,
  BankCardPayload,
  ContactCardPayload,
  GifItem,
  GroupSettings,
  MessageDeleteTarget,
  OutgoingMention,
  UrlSafetyCheckResult,
} from "@/shared/types/ipc.generated";

export function sendMessage(
  toId: string,
  text: string,
  isGroup: boolean,
  mentions?: OutgoingMention[],
): Promise<void> {
  return getIpcClient().sendMessage(toId, text, isGroup, mentions);
}

export function sendQuote(
  toId: string,
  text: string,
  quoted: ChatMessage,
  isGroup: boolean,
  mentions?: OutgoingMention[],
): Promise<void> {
  return getIpcClient().sendQuote(toId, text, quoted, isGroup, mentions);
}

export function sendAttachmentFile(
  toId: string,
  isGroup: boolean,
  path: string,
  caption: string,
): Promise<void> {
  return getIpcClient().sendAttachmentFile(toId, isGroup, path, caption);
}

export function sendAttachmentBytes(
  toId: string,
  isGroup: boolean,
  fileName: string,
  bytes: number[],
  caption: string,
): Promise<void> {
  return getIpcClient().sendAttachmentBytes(toId, isGroup, fileName, bytes, caption);
}

export async function pickAndSendAttachment(
  toId: string,
  isGroup: boolean,
  imagesOnly: boolean,
  caption: string,
): Promise<boolean> {
  const client = getIpcClient();
  const picked = await client.pickFile({
    imagesOnly,
    title: imagesOnly ? "Chọn hình ảnh để gửi" : "Chọn tập tin để gửi",
  });
  if (!picked) return false;
  await client.sendAttachmentFile(toId, isGroup, picked, caption);
  return true;
}

export async function pickAndSendGifFile(toId: string, isGroup: boolean): Promise<boolean> {
  const client = getIpcClient();
  const picked = await client.pickFile({
    gifOnly: true,
    title: "Chọn ảnh GIF để gửi",
  });
  if (!picked) return false;
  await client.sendAttachmentFile(toId, isGroup, picked, "");
  return true;
}

export function sendTyping(threadId: string, isGroup: boolean): Promise<void> {
  return getIpcClient().sendTyping(threadId, isGroup);
}

export function reactMessage(
  toId: string,
  isGroup: boolean,
  msg: ChatMessage,
  reaction: string,
): Promise<void> {
  return getIpcClient().reactMessage(toId, isGroup, msg, reaction);
}

export function recallMessage(toId: string, isGroup: boolean, msg: ChatMessage): Promise<void> {
  return getIpcClient().recallMessage(toId, isGroup, msg);
}

export function deleteForMe(toId: string, isGroup: boolean, msg: ChatMessage): Promise<void> {
  return getIpcClient().deleteForMe(toId, isGroup, msg);
}

export function deleteMessage(
  toId: string,
  isGroup: boolean,
  msg: ChatMessage,
  target: MessageDeleteTarget,
): Promise<void> {
  return getIpcClient().deleteMessage(toId, isGroup, msg, target);
}

export function forwardMessage(
  targetId: string,
  isGroup: boolean,
  msg: ChatMessage,
): Promise<void> {
  return getIpcClient().forwardMessage(targetId, isGroup, msg);
}

export function loadGroupHistory(
  threadId: string,
  isGroup: boolean,
  loadedCount: number,
  fetchOlderCloud = false,
  cursor?: LocalHistoryCursor,
): Promise<void> {
  const client = getIpcClient();
  if (!client.isTauriRuntime()) return Promise.resolve();
  return client.loadGroupHistory(threadId, isGroup, loadedCount, fetchOlderCloud, cursor);
}

export function markThreadReadLocal(threadId: string): Promise<void> {
  return getIpcClient().markThreadReadLocal(threadId);
}

export function sendSeen(
  threadId: string,
  isGroup: boolean,
  newestNumericId: string,
): Promise<void> {
  return getIpcClient().sendSeen(threadId, isGroup, newestNumericId);
}

export function sendReactSeen(
  threadId: string,
  isGroup: boolean,
  reactionIds: string[],
): Promise<void> {
  return getIpcClient().sendReactSeen(threadId, isGroup, reactionIds);
}

export { formatIpcError } from "@/shared/api/ipc";

export function createGroup(name: string, memberIds: string[]): Promise<void> {
  return getIpcClient().createGroup(name, memberIds);
}

export function inviteGroupMembers(groupId: string, memberIds: string[]): Promise<void> {
  return getIpcClient().inviteGroupMembers(groupId, memberIds);
}

export function removeGroupMember(groupId: string, memberId: string): Promise<void> {
  return getIpcClient().removeGroupMember(groupId, memberId);
}

export function updateGroupName(groupId: string, name: string): Promise<void> {
  return getIpcClient().updateGroupName(groupId, name);
}

export function updateGroupSettings(groupId: string, settings: GroupSettings): Promise<void> {
  return getIpcClient().updateGroupSettings(groupId, settings);
}

export function addGroupAdmin(groupId: string, memberId: string): Promise<void> {
  return getIpcClient().addGroupAdmin(groupId, memberId);
}

export function removeGroupAdmin(groupId: string, memberId: string): Promise<void> {
  return getIpcClient().removeGroupAdmin(groupId, memberId);
}

export function changeGroupOwner(groupId: string, newOwnerId: string): Promise<void> {
  return getIpcClient().changeGroupOwner(groupId, newOwnerId);
}

export function leaveGroup(groupId: string, silent = false): Promise<void> {
  return getIpcClient().leaveGroup(groupId, silent);
}

export function disperseGroup(groupId: string): Promise<void> {
  return getIpcClient().disperseGroup(groupId);
}

export function markThreadUnread(
  threadId: string,
  isGroup: boolean,
  markUnread: boolean,
): Promise<void> {
  return getIpcClient().markThreadUnread(threadId, isGroup, markUnread);
}

export function deleteThread(
  threadId: string,
  isGroup: boolean,
  lastCliMsgId: string,
): Promise<void> {
  return getIpcClient().deleteThread(threadId, isGroup, lastCliMsgId);
}

export function deleteThreadWithFeedback(
  threadId: string,
  isGroup: boolean,
  lastCliMsgId: string,
): Promise<void> {
  return deleteThread(threadId, isGroup, lastCliMsgId).catch((err) => {
    const msg = formatIpcError(err) || "Xóa hội thoại thất bại";
    const ui = useUIStore.getState();
    ui.setStatusMessage(msg);
    ui.showToast(msg, "error");
  });
}

export function refreshThreads(manual: boolean): Promise<void> {
  return getIpcClient().refreshThreads(manual);
}

export function syncPhoneMessages(full: boolean): Promise<void> {
  return getIpcClient().syncPhoneMessages(full);
}

export function cancelPhoneSync(): Promise<void> {
  return getIpcClient().cancelPhoneSync();
}

export function syncHistory(targets: [string, string, boolean][]): Promise<void> {
  return getIpcClient().syncHistory(targets);
}

export function cancelCloudSync(): Promise<void> {
  return getIpcClient().cancelCloudSync();
}

export function sendSticker(
  toId: string,
  stickerId: number,
  cateId: number,
  stickerType: number,
  isGroup: boolean,
): Promise<void> {
  return getIpcClient().sendSticker(toId, stickerId, cateId, stickerType, isGroup);
}

export function sendGif(toId: string, gif: GifItem, isGroup: boolean): Promise<void> {
  return getIpcClient().sendGif(toId, gif, isGroup);
}

export function sendBankCard(
  threadId: string,
  isGroup: boolean,
  bankCard: BankCardPayload,
): Promise<void> {
  return getIpcClient().sendBankCard(threadId, isGroup, bankCard);
}

export function sendContactCard(
  threadId: string,
  isGroup: boolean,
  contactCard: ContactCardPayload,
): Promise<void> {
  return getIpcClient().sendContactCard(threadId, isGroup, contactCard);
}

export function downloadFile(url: string, fileName: string, downloadDir: string): Promise<void> {
  return getIpcClient().downloadFile(url, fileName, downloadDir);
}

export function copyImageToClipboard(url: string): Promise<void> {
  return getIpcClient().copyImageToClipboard(url);
}

export function fetchRecentSearches(version = 0) {
  return getIpcClient().fetchRecentSearches(version);
}

export function updateRecentSearches(
  items: Parameters<ReturnType<typeof getIpcClient>["updateRecentSearches"]>[0],
  version: number,
) {
  return getIpcClient().updateRecentSearches(items, version);
}

export function openExternalUrl(url: string): Promise<void> {
  return getIpcClient().openExternalUrl(url);
}

const pendingUrlScans = new Set<string>();
const recentOpenedUrls = new Map<string, number>();
const URL_OPEN_COOLDOWN_MS = 600;

export function scanUrlSafety(url: string): Promise<UrlSafetyCheckResult> {
  return getIpcClient().scanUrlSafety(url);
}

export async function openSafeExternalUrl(url: string, sourceKey?: string): Promise<void> {
  const trimmed = url.trim();
  const now = Date.now();
  const lastOpenedAt = recentOpenedUrls.get(trimmed);
  if (
    !trimmed ||
    pendingUrlScans.has(trimmed) ||
    (lastOpenedAt !== undefined && now - lastOpenedAt < URL_OPEN_COOLDOWN_MS)
  ) {
    return;
  }
  const activeKey = sourceKey ?? trimmed;
  pendingUrlScans.add(trimmed);
  useUIStore.getState().setScanningExternalUrl(activeKey);
  try {
    let result: UrlSafetyCheckResult;
    try {
      result = await scanUrlSafety(trimmed);
    } catch {
      result = { url: trimmed, verdict: "fallback_open" };
    }
    if (result.verdict === "unsafe" || result.verdict === "invalid_scheme") {
      useUIStore.getState().setUnsafeUrlPrompt({
        url: result.url || trimmed,
        verdict: result.verdict,
      });
      return;
    }
    recentOpenedUrls.set(trimmed, Date.now());
    await openExternalUrl(trimmed);
  } finally {
    pendingUrlScans.delete(trimmed);
    if (useUIStore.getState().scanningExternalUrl === activeKey) {
      useUIStore.getState().setScanningExternalUrl(null);
    }
  }
}

export function setHiddenChatPin(pin: string): Promise<void> {
  return getIpcClient().setHiddenChatPin(pin);
}

export function resetHiddenChatPin(): Promise<void> {
  return getIpcClient().resetHiddenChatPin();
}

export function verifyHiddenChatPin(pin: string): Promise<void> {
  return getIpcClient().verifyHiddenChatPin(pin);
}

export function syncConversationLabels(): Promise<void> {
  return getIpcClient().syncConversationLabels();
}

export function setThreadLabel(
  threadId: string,
  isGroup: boolean,
  labelId: number | null,
): Promise<void> {
  return getIpcClient().setThreadLabel(threadId, isGroup, labelId);
}

export function saveLabelDefinition(
  id: number | null,
  text: string,
  emoji: string,
  color: string,
): Promise<void> {
  return getIpcClient().saveLabelDefinition(id, text, emoji, color);
}

export function deleteLabelDefinition(id: number): Promise<void> {
  return getIpcClient().deleteLabelDefinition(id);
}
