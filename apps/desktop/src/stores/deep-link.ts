import { formatIpcError, type DeepLinkAction } from "@/shared/api/ipc";
import { lookupPhone } from "@/shared/commands/contacts";
import { isThreadHidden } from "@/shared/domain/threads";
import type { Thread } from "@/shared/types/ipc.generated";
import { useAuthStore } from "./use-auth-store";
import { useChatStore } from "./use-chat-store";
import { useContactsStore } from "./use-contacts-store";
import { useSettingsStore } from "./use-settings-store";
import { useUIStore } from "./use-ui-store";

let pendingDeepLinkPhone: string | null = null;
let pendingOpenThread: { thread_id: string; is_group: boolean } | null = null;

function normalizePhoneDigits(raw: string): string {
  return raw.replace(/\D/g, "");
}

function phoneMatches(expectedRaw: string, actualRaw: string): boolean {
  const a = normalizePhoneDigits(expectedRaw);
  const b = normalizePhoneDigits(actualRaw);
  if (!a || !b) return false;
  if (a === b) return true;
  if (a.length >= 9 && b.length >= 9) {
    return a.slice(-9) === b.slice(-9);
  }
  return false;
}

export function consumePendingDeepLinkPhoneLookup(returnedPhone?: string): boolean {
  if (!pendingDeepLinkPhone) return false;
  if (returnedPhone !== undefined && !phoneMatches(pendingDeepLinkPhone, returnedPhone)) {
    return false;
  }
  pendingDeepLinkPhone = null;
  return true;
}

export function resetPendingDeepLinkState(): void {
  pendingDeepLinkPhone = null;
  pendingOpenThread = null;
}

function stripGroupPrefix(id: string): string {
  if (id.startsWith("group_")) return id.slice(6);
  if (id.startsWith("g") && /^\d+$/.test(id.slice(1))) return id.slice(1);
  return id;
}

export function findDeepLinkThread(
  threads: Thread[],
  target: { thread_id: string; is_group: boolean },
): Thread | undefined {
  const targetClean = target.is_group ? stripGroupPrefix(target.thread_id) : target.thread_id;
  return threads.find((t) => {
    if (t.is_group !== target.is_group) return false;
    if (t.id === target.thread_id) return true;
    return target.is_group && stripGroupPrefix(t.id) === targetClean;
  });
}

export function navigateToThreadIfAllowed(matched: Thread): boolean {
  const ui = useUIStore.getState();
  const settings = useSettingsStore.getState().settings;
  const isHidden = isThreadHidden(matched, settings);
  if (isHidden && settings?.hidden_chat_pin_configured) {
    ui.showToast("Hội thoại này đang bị ẩn. Vui lòng nhập mã PIN trong danh sách để mở.", "info");
    return false;
  }
  ui.setActiveSection("chat");
  ui.setInChatSearchOpen(false);
  useChatStore.getState().selectThread(matched.id);
  return true;
}

export function tryResolvePendingOpenThread(): void {
  if (!pendingOpenThread) return;
  const threads = useChatStore.getState().threads;
  const matched = findDeepLinkThread(threads, pendingOpenThread);
  if (!matched) return;
  pendingOpenThread = null;
  navigateToThreadIfAllowed(matched);
}

export function clearPendingOpenThreadIfUnresolved(): void {
  if (!pendingOpenThread) return;
  pendingOpenThread = null;
  useUIStore.getState().showToast("Không tìm thấy hội thoại cho liên kết này.", "info");
}

export function handleDeepLinkAction(action: DeepLinkAction): void {
  const ui = useUIStore.getState();

  if (action.kind === "focus_only") {
    return;
  }

  if (action.kind === "unsupported") {
    ui.showToast(action.reason, "info");
    return;
  }

  if (!useAuthStore.getState().loggedIn) {
    ui.showToast("Vui lòng đăng nhập để mở liên kết Zalo.", "info");
    return;
  }

  if (action.kind === "open_thread") {
    const threads = useChatStore.getState().threads;
    const matched = findDeepLinkThread(threads, action);
    if (!matched) {
      if (threads.length === 0) {
        pendingOpenThread = { thread_id: action.thread_id, is_group: action.is_group };
        return;
      }
      ui.showToast("Không tìm thấy hội thoại cho liên kết này.", "info");
      return;
    }
    pendingOpenThread = null;
    navigateToThreadIfAllowed(matched);
    return;
  }

  pendingDeepLinkPhone = normalizePhoneDigits(action.phone) || action.phone;
  const contacts = useContactsStore.getState();
  contacts.setPhoneLookupResult(null);
  contacts.setPhoneLookupQuery(action.phone);
  contacts.setPhoneLookupError(null);
  contacts.setPhoneLookupLoading(true);
  void lookupPhone(action.phone).catch((err) => {
    pendingDeepLinkPhone = null;
    const msg = formatIpcError(err);
    contacts.setPhoneLookupError(msg);
    ui.showToast(msg, "error");
  });
}
