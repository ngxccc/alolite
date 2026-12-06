import { formatIpcError, type CapturedScreenshot } from "@/shared/api/ipc";
import { captureRegionScreenshot } from "@/shared/commands/system";
import type { Thread } from "@/shared/types/ipc.generated";
import { useAuthStore } from "./use-auth-store";
import { useChatStore } from "./use-chat-store";
import { useUIStore } from "./use-ui-store";

export function isThreadSendLocked(thread: Thread): boolean {
  return (
    thread.is_group &&
    (thread.preview === "Only owner/admins can send messages" ||
      thread.preview === "Chỉ trưởng/phó nhóm mới được gửi tin nhắn" ||
      ("is_locked" in thread && Boolean(thread.is_locked)))
  );
}

export function decodeBase64ToBytes(base64: string): Uint8Array {
  const clean = base64.trim();
  if (!clean) {
    throw new Error("Dữ liệu ảnh chụp màn hình trống.");
  }
  const binary = atob(clean);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) {
    bytes[i] = binary.charCodeAt(i);
  }
  return bytes;
}

export function stageCapturedScreenshot(payload: CapturedScreenshot): boolean {
  const ui = useUIStore.getState();
  if (!useAuthStore.getState().loggedIn) {
    ui.showToast("Vui lòng đăng nhập để đính kèm ảnh chụp màn hình.", "info");
    return false;
  }

  const chat = useChatStore.getState();
  const selectedThread = chat.selectedThreadId ? chat.threadsById[chat.selectedThreadId] : null;
  if (!selectedThread) {
    ui.showToast("Vui lòng chọn một hội thoại trước khi chụp màn hình.", "info");
    return false;
  }

  if (isThreadSendLocked(selectedThread)) {
    ui.showToast("Chỉ trưởng/phó nhóm mới được gửi tin nhắn vào nhóm này.", "info");
    return false;
  }

  let bytes: Uint8Array;
  try {
    bytes = decodeBase64ToBytes(payload.bytes_base64);
  } catch (err) {
    ui.showToast(formatIpcError(err), "error");
    return false;
  }

  const blob = new Blob([bytes.buffer as ArrayBuffer], { type: "image/png" });
  const previewUrl = URL.createObjectURL(blob);
  ui.setActiveSection("chat");
  chat.setPendingAttachment({
    fileName: payload.file_name || `screenshot_${Date.now()}.png`,
    bytes,
    previewUrl,
  });
  chat.setAnnotationEditorOpen(true);
  return true;
}

export async function triggerRegionScreenshot(): Promise<boolean> {
  const ui = useUIStore.getState();
  if (!useAuthStore.getState().loggedIn) {
    ui.showToast("Vui lòng đăng nhập để chụp màn hình.", "info");
    return false;
  }

  const chat = useChatStore.getState();
  const selectedThread = chat.selectedThreadId ? chat.threadsById[chat.selectedThreadId] : null;
  if (!selectedThread) {
    ui.showToast("Vui lòng chọn một hội thoại trước khi chụp màn hình.", "info");
    return false;
  }

  if (isThreadSendLocked(selectedThread)) {
    ui.showToast("Chỉ trưởng/phó nhóm mới được gửi tin nhắn vào nhóm này.", "info");
    return false;
  }

  if (chat.screenshotCapturing) {
    return false;
  }

  chat.setScreenshotCapturing(true);
  try {
    const captured = await captureRegionScreenshot();
    if (!captured) {
      return false;
    }
    return stageCapturedScreenshot(captured);
  } catch (err) {
    useUIStore.getState().showToast(formatIpcError(err), "error");
    return false;
  } finally {
    useChatStore.getState().setScreenshotCapturing(false);
  }
}
