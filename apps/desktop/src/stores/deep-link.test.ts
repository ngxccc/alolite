import { afterEach, beforeEach, describe, expect, it } from "bun:test";
import { getIpcClient, resetIpcClient, setIpcClient } from "@/shared/api/ipc";
import type { Thread } from "@/shared/types/ipc.generated";
import { dispatchCoreEvent } from "./core-event-router";
import { handleDeepLinkAction, resetPendingDeepLinkPhoneLookup } from "./deep-link";
import { useAuthStore } from "./use-auth-store";
import { useChatStore } from "./use-chat-store";
import { useContactsStore } from "./use-contacts-store";
import { useUIStore } from "./use-ui-store";

function makeThread(id: string, isGroup = false): Thread {
  return {
    id,
    name: `Thread ${id}`,
    preview: "",
    time: "",
    avatar: null,
    is_group: isGroup,
    messages: [],
    pinned_messages: [],
    presentation: {
      members: [],
      member_count: null,
      last_message_ts: 0,
      last_message_id: "",
      last_sender: "",
      last_sender_id: "",
      last_outgoing: false,
      pinned: false,
      muted: false,
      hidden: false,
    },
    unread: {
      last_seen_id: null,
      unread_ids: [],
      mention_ids: [],
      muted: false,
      muted_until: null,
      marked_unread: false,
    },
  };
}

describe("deep-link action routing", () => {
  beforeEach(() => {
    resetPendingDeepLinkPhoneLookup();
    useAuthStore.getState().setLoggedIn({ uin: "100", displayName: "Me", avatar: null });
    useChatStore.getState().resetChatSession();
    useContactsStore.getState().resetContacts();
    useUIStore.getState().clearToast();
    useUIStore.getState().setPhoneLookupOpen(false);
    useUIStore.getState().setActiveSection("contacts");
  });

  afterEach(() => {
    resetPendingDeepLinkPhoneLookup();
    resetIpcClient();
  });

  it("opens 1-1 and group threads matching exact or stripped group prefix", () => {
    useChatStore.getState().setThreads([makeThread("1001", false), makeThread("g999888", true)]);

    handleDeepLinkAction({ kind: "open_thread", thread_id: "1001", is_group: false });
    expect(useUIStore.getState().activeSection).toBe("chat");
    expect(useChatStore.getState().selectedThreadId).toBe("1001");

    handleDeepLinkAction({ kind: "open_thread", thread_id: "999888", is_group: true });
    expect(useChatStore.getState().selectedThreadId).toBe("g999888");
  });

  it("shows toast when thread is missing or user is logged out or URI is unsupported", () => {
    handleDeepLinkAction({ kind: "unsupported", raw_url: "zalo://qr/p/1", reason: "Chưa hỗ trợ" });
    expect(useUIStore.getState().toast?.message).toBe("Chưa hỗ trợ");

    handleDeepLinkAction({ kind: "open_thread", thread_id: "missing", is_group: false });
    expect(useUIStore.getState().toast?.message).toBe("Không tìm thấy hội thoại cho liên kết này.");

    useAuthStore.getState().setLoggedOut();
    handleDeepLinkAction({ kind: "lookup_phone", phone: "0912345678" });
    expect(useUIStore.getState().toast?.message).toBe("Vui lòng đăng nhập để mở liên kết Zalo.");
  });

  it("opens chat directly on PhoneLookupSuccess for existing friend thread and modal for stranger", () => {
    const lookups: string[] = [];
    setIpcClient({
      ...getIpcClient(),
      lookupPhone: (phone) => {
        lookups.push(phone);
        return Promise.resolve();
      },
    });
    useChatStore.getState().setThreads([makeThread("2001", false)]);

    handleDeepLinkAction({ kind: "lookup_phone", phone: "0912345678" });
    expect(lookups).toEqual(["0912345678"]);

    dispatchCoreEvent({
      type: "PhoneLookupSuccess",
      payload: {
        profile: {
          user_id: "2001",
          display_name: "Minh",
          zalo_name: "Minh",
          phone: "0912345678",
          avatar: "",
          status: "",
          friendship: "Friend",
        },
      },
    });
    expect(useUIStore.getState().activeSection).toBe("chat");
    expect(useChatStore.getState().selectedThreadId).toBe("2001");
    expect(useUIStore.getState().phoneLookupOpen).toBe(false);

    handleDeepLinkAction({ kind: "lookup_phone", phone: "0988888888" });
    dispatchCoreEvent({
      type: "PhoneLookupSuccess",
      payload: {
        profile: {
          user_id: "3001",
          display_name: "Stranger",
          zalo_name: "Stranger",
          phone: "0988888888",
          avatar: "",
          status: "",
          friendship: "Stranger",
        },
      },
    });
    expect(useUIStore.getState().phoneLookupOpen).toBe(true);
  });
});
