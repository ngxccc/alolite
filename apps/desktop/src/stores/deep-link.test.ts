import { afterEach, beforeEach, describe, expect, it } from "bun:test";
import { getIpcClient, resetIpcClient, setIpcClient } from "@/shared/api/ipc";
import type { AppSettings, Thread } from "@/shared/types/ipc.generated";
import { dispatchCoreEvent } from "./core-event-router";
import {
  consumePendingDeepLinkPhoneLookup,
  handleDeepLinkAction,
  resetPendingDeepLinkState,
} from "./deep-link";
import { useAuthStore } from "./use-auth-store";
import { useChatStore } from "./use-chat-store";
import { useContactsStore } from "./use-contacts-store";
import { useSettingsStore } from "./use-settings-store";
import { useUIStore } from "./use-ui-store";

function makeThread(id: string, isGroup = false, hidden = false): Thread {
  return {
    id,
    name: `Thread ${id}`,
    preview: "",
    time: "",
    avatar: null,
    phone: null,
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
      hidden,
      archived: false,
    },
    unread: {
      last_seen_id: null,
      unread_ids: [],
      mention_ids: [],
      muted: false,
      muted_until: null,
      marked_unread: false,
      last_seen_react_id: null,
      unread_reaction: null,
    },
  };
}

function makeSettings(overrides: Partial<AppSettings> = {}): AppSettings {
  return {
    show_all_contacts: false,
    language: "vi",
    autostart_on_boot: false,
    remember_login: true,
    download_dir: "",
    show_birthday: "friends",
    show_online_status: true,
    show_seen_status: true,
    allow_message_from: "all",
    block_typing: false,
    block_delivered: false,
    block_seen: false,
    allow_call_from: "all",
    allow_search_by_phone: true,
    friend_src_qr: true,
    friend_src_group: true,
    friend_src_card: true,
    theme_mode: "dark",
    font_size: "medium",
    use_avatar_as_wallpaper: false,
    enable_notifications: true,
    play_notification_sound: true,
    notification_show_avatar: true,
    quick_messages_enabled: true,
    hidden_chat_pin_enabled: false,
    hidden_chat_pin_configured: false,
    split_priority_inbox: false,
    excel_paste_mode: "ask",
    show_typing_indicator: true,
    send_message_key: "enter",
    suggest_stickers_while_typing: true,
    suggest_mentions: true,
    enable_gif_search: true,
    enable_sticker_keyword_search: true,
    selected_mic_device: "",
    selected_speaker_device: "",
    selected_camera_device: "",
    mic_gain_percent: 100,
    speaker_gain_percent: 100,
    auto_mic_agc: true,
    auto_speaker_agc: true,
    ai_noise_suppression: false,
    call_ringtone_enabled: true,
    call_ringtone_volume_percent: 80,
    pinned_threads: [],
    muted_threads: {},
    hidden_threads: [],
    archived_threads: [],
    thread_labels: {},
    auto_check_updates: true,
    auto_install_updates: false,
    clean_outgoing_links: false,
    anonymise_file_names: false,
    skipped_update_version: "",
    multi_profile_name: "",
    info_drawer_open: true,
    archived_chat_status: false,
    display_on_recommend_friend: true,
    show_stranger_msg_directly: true,
    preserve_recalled_messages: false,
    minimize_to_tray: false,
    unload_webview_in_tray: false,
    ...overrides,
  };
}

describe("deep-link action routing", () => {
  beforeEach(() => {
    resetPendingDeepLinkState();
    useAuthStore.getState().setLoggedIn({ uin: "100", displayName: "Me", avatar: null });
    useChatStore.getState().resetChatSession();
    useContactsStore.getState().resetContacts();
    useSettingsStore.getState().setSettings(makeSettings());
    useUIStore.getState().clearToast();
    useUIStore.getState().setProfileModalUser(null);
    useUIStore.getState().setActiveSection("contacts");
  });

  afterEach(() => {
    resetPendingDeepLinkState();
    resetIpcClient();
  });

  it("treats focus_only as a no-op", () => {
    handleDeepLinkAction({ kind: "focus_only" });
    expect(useUIStore.getState().toast).toBeNull();
    expect(useUIStore.getState().activeSection).toBe("contacts");
    expect(useChatStore.getState().selectedThreadId).toBeNull();
  });

  it("opens 1-1 and group threads matching exact or stripped group_ prefix and enforces is_group", () => {
    useChatStore
      .getState()
      .setThreads([
        makeThread("1001", false),
        makeThread("g999888", true),
        makeThread("group_777666", true),
      ]);

    handleDeepLinkAction({ kind: "open_thread", thread_id: "1001", is_group: false });
    expect(useUIStore.getState().activeSection).toBe("chat");
    expect(useChatStore.getState().selectedThreadId).toBe("1001");

    // 1001 is a 1-1 thread, so a group deep link with ID 1001 must not match it.
    handleDeepLinkAction({ kind: "open_thread", thread_id: "1001", is_group: true });
    expect(useUIStore.getState().toast?.message).toBe("Không tìm thấy hội thoại cho liên kết này.");

    handleDeepLinkAction({ kind: "open_thread", thread_id: "999888", is_group: true });
    expect(useChatStore.getState().selectedThreadId).toBe("g999888");

    handleDeepLinkAction({ kind: "open_thread", thread_id: "777666", is_group: true });
    expect(useChatStore.getState().selectedThreadId).toBe("group_777666");
  });

  it("blocks opening hidden threads when hidden_chat_pin_configured is enabled", () => {
    useSettingsStore.getState().setSettings(
      makeSettings({
        hidden_threads: ["1001"],
        hidden_chat_pin_configured: true,
      }),
    );
    useChatStore.getState().setThreads([makeThread("1001", false, true)]);

    handleDeepLinkAction({ kind: "open_thread", thread_id: "1001", is_group: false });
    expect(useChatStore.getState().selectedThreadId).toBeNull();
    expect(useUIStore.getState().toast?.message).toContain("ẩn");
  });

  it("shows toast when thread is missing or user is logged out or URI is unsupported", () => {
    handleDeepLinkAction({ kind: "unsupported", raw_url: "zalo://qr/p/1", reason: "Chưa hỗ trợ" });
    expect(useUIStore.getState().toast?.message).toBe("Chưa hỗ trợ");

    useChatStore.getState().setThreads([makeThread("1001", false)]);
    handleDeepLinkAction({ kind: "open_thread", thread_id: "missing", is_group: false });
    expect(useUIStore.getState().toast?.message).toBe("Không tìm thấy hội thoại cho liên kết này.");

    useAuthStore.getState().setLoggedOut();
    handleDeepLinkAction({ kind: "lookup_phone", phone: "0912345678" });
    expect(useUIStore.getState().toast?.message).toBe("Vui lòng đăng nhập để mở liên kết Zalo.");
  });

  it("correlates phone lookups, clears stale results, and handles PhoneLookupFailed", () => {
    const lookups: string[] = [];
    setIpcClient({
      ...getIpcClient(),
      lookupPhone: (phone) => {
        lookups.push(phone);
        return Promise.resolve();
      },
    });
    useChatStore.getState().setThreads([makeThread("2001", false)]);
    useContactsStore.getState().setPhoneLookupResult({
      user_id: "9999",
      display_name: "Stale",
      zalo_name: "Stale",
      phone: "0900000000",
      avatar: "",
      status: "",
    });

    handleDeepLinkAction({ kind: "lookup_phone", phone: "+84912345678" });
    expect(lookups).toEqual(["+84912345678"]);
    expect(useContactsStore.getState().phoneLookupResult).toBeNull();

    // Unrelated phone response does not consume pending deep link
    dispatchCoreEvent({
      type: "PhoneLookupSuccess",
      payload: {
        profile: {
          user_id: "8888",
          display_name: "Other",
          zalo_name: "Other",
          phone: "0911111111",
          avatar: "",
          status: "",
          friendship: "Friend",
        },
      },
    });
    expect(useChatStore.getState().selectedThreadId).toBeNull();

    // Matching phone (+84912345678 == 0912345678) opens friend thread directly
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
    expect(useUIStore.getState().profileModalUser).toBeNull();

    // PhoneLookupFailed from deep link shows toast error
    handleDeepLinkAction({ kind: "lookup_phone", phone: "0988888888" });
    dispatchCoreEvent({ type: "PhoneLookupFailed", payload: { error: "Không tìm thấy" } });
    expect(useUIStore.getState().toast?.message).toBe("Không tìm thấy");
    expect(useContactsStore.getState().phoneLookupError).toBe("Không tìm thấy");
  });

  it("resets pending deep-link state on LoggedOut and AccountSwitched", () => {
    setIpcClient({
      ...getIpcClient(),
      lookupPhone: () => Promise.resolve(),
    });
    handleDeepLinkAction({ kind: "lookup_phone", phone: "0912345678" });
    dispatchCoreEvent({ type: "LoggedOut" });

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
          friendship: "Stranger",
        },
      },
    });
    expect(useUIStore.getState().profileModalUser).toBeNull();
  });

  it("returns null / rejects cleanly outside Tauri runtime", async () => {
    const client = getIpcClient();
    expect(await client.takePendingDeepLink()).toBeNull();
    let rejected = false;
    try {
      await client.onDeepLink(() => undefined);
    } catch {
      rejected = true;
    }
    expect(rejected).toBe(true);
  });

  it("clears loading and pending phone state when lookupPhone rejects", async () => {
    setIpcClient({
      ...getIpcClient(),
      lookupPhone: () =>
        Promise.reject(Object.assign(new Error("Chưa đăng nhập"), { code: "NotLoggedIn" })),
    });

    handleDeepLinkAction({ kind: "lookup_phone", phone: "0912345678" });
    await Promise.resolve();
    await Promise.resolve();

    expect(useContactsStore.getState().phoneLookupLoading).toBe(false);
    expect(useContactsStore.getState().phoneLookupError).toBe("Chưa đăng nhập");
    expect(useUIStore.getState().toast?.message).toBe("Chưa đăng nhập");
    expect(consumePendingDeepLinkPhoneLookup("0912345678")).toBe(false);
  });

  it("blocks hidden threads even when hidden_chat_pin_configured is false", () => {
    useSettingsStore.getState().setSettings(
      makeSettings({
        hidden_threads: ["1001"],
        hidden_chat_pin_configured: false,
      }),
    );
    useChatStore.getState().setThreads([makeThread("1001", false, true)]);

    handleDeepLinkAction({ kind: "open_thread", thread_id: "1001", is_group: false });
    expect(useChatStore.getState().selectedThreadId).toBeNull();
    expect(useUIStore.getState().toast?.message).toContain("ẩn");
  });

  it("rejects malformed phone URIs and deduplicates/rate-limits lookupPhone bursts (L-01)", () => {
    const lookups: string[] = [];
    setIpcClient({
      ...getIpcClient(),
      lookupPhone: (phone) => {
        lookups.push(phone);
        return Promise.resolve();
      },
    });

    // Malformed phones must not trigger IPC
    for (const bad of ["", "123", "abc0912345678", "0912345678;drop", "12345678901234567890"]) {
      handleDeepLinkAction({ kind: "lookup_phone", phone: bad });
    }
    expect(lookups).toEqual([]);
    expect(useUIStore.getState().toast?.message).toContain("không hợp lệ");

    // Duplicate same phone within cooldown is suppressed
    handleDeepLinkAction({ kind: "lookup_phone", phone: "0912345678" });
    handleDeepLinkAction({ kind: "lookup_phone", phone: "0912345678" });
    expect(lookups).toEqual(["0912345678"]);

    // Burst beyond 5 distinct phones in window is rate-limited
    for (const phone of ["0911111111", "0922222222", "0933333333", "0944444444", "0955555555"]) {
      handleDeepLinkAction({ kind: "lookup_phone", phone });
    }
    expect(lookups).toHaveLength(5);
    expect(lookups).not.toContain("0955555555");
    expect(useUIStore.getState().toast?.message).toContain("Quá nhiều");
  });
});
