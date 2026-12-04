import { lookupPhone } from "@/shared/commands/contacts";
import type { DeepLinkAction } from "@/shared/api/ipc";
import { useAuthStore } from "./use-auth-store";
import { useChatStore } from "./use-chat-store";
import { useContactsStore } from "./use-contacts-store";
import { useUIStore } from "./use-ui-store";

let pendingPhoneDeepLink = false;

export function consumePendingDeepLinkPhoneLookup(): boolean {
  if (!pendingPhoneDeepLink) return false;
  pendingPhoneDeepLink = false;
  return true;
}

export function resetPendingDeepLinkPhoneLookup(): void {
  pendingPhoneDeepLink = false;
}

function stripGroupPrefix(id: string): string {
  if (id.startsWith("group_")) return id.slice(6);
  if (id.startsWith("g") && /^\d+$/.test(id.slice(1))) return id.slice(1);
  return id;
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
    const targetClean = action.is_group ? stripGroupPrefix(action.thread_id) : action.thread_id;
    const matched = threads.find((t) => {
      if (t.id === action.thread_id) return true;
      return action.is_group && t.is_group && stripGroupPrefix(t.id) === targetClean;
    });
    if (!matched) {
      ui.showToast("Không tìm thấy hội thoại cho liên kết này.", "info");
      return;
    }
    ui.setActiveSection("chat");
    ui.setInChatSearchOpen(false);
    useChatStore.getState().selectThread(matched.id);
    return;
  }

  pendingPhoneDeepLink = true;
  const contacts = useContactsStore.getState();
  contacts.setPhoneLookupError(null);
  contacts.setPhoneLookupLoading(true);
  void lookupPhone(action.phone);
}
