import { formatIpcError, getIpcClient, type DeepLinkAction } from "@/shared/api/ipc";
import { isThreadHidden } from "@/shared/domain/threads";
import type { Thread } from "@/shared/types/ipc.generated";
import { useAuthStore } from "./use-auth-store";
import { useChatStore } from "./use-chat-store";
import { useContactsStore } from "./use-contacts-store";
import { useSettingsStore } from "./use-settings-store";
import { useUIStore } from "./use-ui-store";

const DEEP_LINK_PHONE_RE = /^\+?[0-9][0-9\s.-]{6,18}$/;
const DEEP_LINK_PHONE_MIN_DIGITS = 8;
const DEEP_LINK_PHONE_MAX_DIGITS = 15;
const DEEP_LINK_PHONE_DEDUP_MS = 3_000;
const DEEP_LINK_PHONE_WINDOW_MS = 30_000;
const DEEP_LINK_PHONE_MAX_PER_WINDOW = 5;
const DEEP_LINK_THREAD_ID_RE = /^[A-Za-z0-9_-]{1,64}$/;

let pendingDeepLinkPhone: string | null = null;
let pendingOpenThread: { thread_id: string; is_group: boolean } | null = null;
let recentPhoneLookups: number[] = [];
const lastPhoneLookupAt = new Map<string, number>();

function normalizePhoneDigits(raw: string): string {
  return raw.replace(/\D/g, "");
}

function validateDeepLinkPhone(raw: string): { trimmed: string; digits: string } | null {
  if (typeof raw !== "string") return null;
  const trimmed = raw.trim();
  if (!trimmed || !DEEP_LINK_PHONE_RE.test(trimmed)) return null;
  const digits = normalizePhoneDigits(trimmed);
  if (digits.length < DEEP_LINK_PHONE_MIN_DIGITS || digits.length > DEEP_LINK_PHONE_MAX_DIGITS) {
    return null;
  }
  return { trimmed, digits };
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
  recentPhoneLookups = [];
  lastPhoneLookupAt.clear();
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
  if (isHidden) {
    ui.showToast(
      settings?.hidden_chat_pin_configured
        ? "Hội thoại này đang bị ẩn. Vui lòng nhập mã PIN trong danh sách để mở."
        : "Hội thoại này đang bị ẩn. Vui lòng mở trực tiếp trong ứng dụng.",
      "info",
    );
    return false;
  }
  ui.setActiveSection("chat");
  ui.setInChatSearchOpen(false);
  useChatStore.getState().selectThread(matched.id);
  return true;
}

export function tryResolvePendingOpenThread(): void {
  if (!pendingOpenThread) return;
  const auth = useAuthStore.getState();
  if (!auth.loggedIn || !auth.uin) return;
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

  const auth = useAuthStore.getState();
  if (!auth.loggedIn || !auth.uin) {
    ui.showToast("Vui lòng đăng nhập để mở liên kết Zalo.", "info");
    return;
  }

  if (action.kind === "open_thread") {
    const threadId = typeof action.thread_id === "string" ? action.thread_id.trim() : "";
    if (!threadId || !DEEP_LINK_THREAD_ID_RE.test(threadId)) {
      ui.showToast("Không tìm thấy hội thoại cho liên kết này.", "info");
      return;
    }
    const target = { thread_id: threadId, is_group: action.is_group };
    const threads = useChatStore.getState().threads;
    const matched = findDeepLinkThread(threads, target);
    if (!matched) {
      if (threads.length === 0) {
        pendingOpenThread = target;
        return;
      }
      ui.showToast("Không tìm thấy hội thoại cho liên kết này.", "info");
      return;
    }
    pendingOpenThread = null;
    navigateToThreadIfAllowed(matched);
    return;
  }

  const validatedPhone = validateDeepLinkPhone(action.phone);
  if (!validatedPhone) {
    ui.showToast("Số điện thoại trong liên kết không hợp lệ.", "info");
    return;
  }

  const now = Date.now();
  if (pendingDeepLinkPhone !== null && phoneMatches(pendingDeepLinkPhone, validatedPhone.digits)) {
    return;
  }
  const lastAt = lastPhoneLookupAt.get(validatedPhone.digits);
  if (lastAt !== undefined && now - lastAt < DEEP_LINK_PHONE_DEDUP_MS) {
    return;
  }
  recentPhoneLookups = recentPhoneLookups.filter((ts) => now - ts < DEEP_LINK_PHONE_WINDOW_MS);
  if (recentPhoneLookups.length >= DEEP_LINK_PHONE_MAX_PER_WINDOW) {
    ui.showToast(
      "Quá nhiều yêu cầu tra cứu số điện thoại từ liên kết. Vui lòng thử lại sau.",
      "info",
    );
    return;
  }
  recentPhoneLookups.push(now);
  lastPhoneLookupAt.set(validatedPhone.digits, now);

  pendingDeepLinkPhone = validatedPhone.digits;
  const contacts = useContactsStore.getState();
  contacts.setPhoneLookupResult(null);
  contacts.setPhoneLookupQuery(validatedPhone.trimmed);
  contacts.setPhoneLookupError(null);
  contacts.setPhoneLookupLoading(true);
  void getIpcClient()
    .lookupPhone(validatedPhone.trimmed)
    .catch((err) => {
      pendingDeepLinkPhone = null;
      const msg = formatIpcError(err);
      contacts.setPhoneLookupError(msg);
      ui.showToast(msg, "error");
    });
}
