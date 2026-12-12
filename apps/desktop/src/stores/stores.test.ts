import { afterEach, describe, expect, it } from "bun:test";
import { getIpcClient, resetIpcClient, setIpcClient } from "@/shared/api/ipc";
import { useAuthStore } from "./use-auth-store";
import { selectTotalUnreadCount, useChatStore } from "./use-chat-store";
import { useUIStore } from "./use-ui-store";
import { useContactsStore } from "./use-contacts-store";
import { useMediaCacheStore } from "./use-media-cache-store";
import { usePickerCatalogStore } from "./use-picker-catalog-store";
import { useSettingsStore } from "./use-settings-store";
import { initStoreHostSync } from "./host-sync";
import { resetAccountSession } from "./session-reset";
import type { AppSettings, ChatMessage, Thread } from "@/shared/types/ipc.generated";
import { isThreadPinned, sortThreads } from "@/shared/domain/threads";

describe("Domain Stores Architecture", () => {
  it("useAuthStore handles login and logout lifecycle", () => {
    useAuthStore.getState().setLoggedOut();
    const auth = useAuthStore.getState();
    expect(auth.loggedIn).toBe(false);

    auth.setLoggedIn({
      uin: "12345678",
      displayName: "Nguyễn Văn A",
      avatar: "https://avatar.test/123.jpg",
    });

    const loggedInState = useAuthStore.getState();
    expect(loggedInState.loggedIn).toBe(true);
    expect(loggedInState.uin).toBe("12345678");
    expect(loggedInState.displayName).toBe("Nguyễn Văn A");

    loggedInState.setLoggedOut();
    const loggedOutState = useAuthStore.getState();
    expect(loggedOutState.loggedIn).toBe(false);
    expect(loggedOutState.uin).toBe("");
  });

  it("useAuthStore setLoggedIn preserves same-account avatar when null arrives and clears on account switch", () => {
    const auth = useAuthStore.getState();
    auth.setLoggedIn({
      uin: "12345678",
      displayName: "Nguyễn Văn A",
      avatar: "https://s160-26-ava-talk.zadn.vn/sample.jpg",
    });

    useAuthStore.getState().setLoggedIn({
      uin: "12345678",
      displayName: "",
      avatar: null,
    });
    expect(useAuthStore.getState().avatar).toBe("https://s160-26-ava-talk.zadn.vn/sample.jpg");
    expect(useAuthStore.getState().displayName).toBe("Nguyễn Văn A");

    useAuthStore.getState().setLoggedIn({
      uin: "99999999",
      displayName: "Tài khoản khác",
      avatar: null,
    });
    expect(useAuthStore.getState().avatar).toBeNull();
    expect(useAuthStore.getState().displayName).toBe("Tài khoản khác");

    useAuthStore.getState().setLoggedOut();
  });

  it("useAuthStore resets qrLoading cleanly across rejection reload, expiry, and tab switch", () => {
    const auth = useAuthStore.getState();
    auth.setLoggedOut();

    auth.setQrLoading(true);
    expect(useAuthStore.getState().qrLoading).toBe(true);
    expect(useAuthStore.getState().loginError).toBe("");

    auth.setQrReady("data:image/png;base64,qr1");
    expect(useAuthStore.getState().qrLoading).toBe(false);
    expect(useAuthStore.getState().qrDataUrl).toBe("data:image/png;base64,qr1");

    auth.setQrScanned("Alice", "https://avatar.test/alice.jpg");
    expect(useAuthStore.getState().qrScannedName).toBe("Alice");
    expect(useAuthStore.getState().qrScannedAvatar).toBe("https://avatar.test/alice.jpg");

    auth.setQrReady("data:image/png;base64,qr2");
    expect(useAuthStore.getState().qrScannedName).toBeNull();
    expect(useAuthStore.getState().qrScannedAvatar).toBeNull();
    expect(useAuthStore.getState().qrDataUrl).toBe("data:image/png;base64,qr2");
    expect(useAuthStore.getState().qrLoading).toBe(false);

    auth.setQrExpired("Bạn đã từ chối đăng nhập");
    expect(useAuthStore.getState().qrLoading).toBe(false);
    expect(useAuthStore.getState().qrDataUrl).toBeNull();
    expect(useAuthStore.getState().qrScannedName).toBeNull();
    expect(useAuthStore.getState().qrScannedAvatar).toBeNull();
    expect(useAuthStore.getState().loginError).toBe("Bạn đã từ chối đăng nhập");

    auth.setLoginProgress(false, "");
    expect(useAuthStore.getState().qrLoading).toBe(false);
    expect(useAuthStore.getState().loginError).toBe("");

    auth.setQrReady("data:image/png;base64,qr3");
    auth.setQrScanned("Bob", "https://avatar.test/bob.jpg");
    auth.setLoginProgress(false, "Lỗi xác thực phiên");
    expect(useAuthStore.getState().loginError).toBe("Lỗi xác thực phiên");
    expect(useAuthStore.getState().qrDataUrl).toBeNull();
    expect(useAuthStore.getState().qrScannedName).toBeNull();
    expect(useAuthStore.getState().qrScannedAvatar).toBeNull();
  });

  it("useUIStore toggles modals and toast", () => {
    const ui = useUIStore.getState();

    ui.setSettingsOpen(true, "privacy");
    expect(useUIStore.getState().settingsOpen).toBe(true);
    expect(useUIStore.getState().activeSettingsTab).toBe("privacy");

    ui.setToast({ message: "Đã lưu cài đặt", kind: "success" });
    expect(useUIStore.getState().toast?.message).toBe("Đã lưu cài đặt");
  });

  it("useChatStore updates threads and messages with Immer", () => {
    const chat = useChatStore.getState();
    expect("unreadCounts" in chat).toBe(false);
    expect("appendMessage" in chat).toBe(false);
    expect("setSending" in chat).toBe(false);
    expect("syncProgress" in chat).toBe(false);
    expect("lastSyncStats" in chat).toBe(false);
    expect("sendingMsgIds" in chat).toBe(false);

    const mockThread: Thread = {
      id: "thread-1",
      name: "Team DevOps",
      preview: "Hello team",
      time: "10:30",
      avatar: null,
      phone: null,
      is_group: true,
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
        archived: false,
      },
      unread: {
        last_seen_id: null,
        unread_ids: ["msg-1"],
        mention_ids: [],
        marked_unread: false,
        last_seen_react_id: null,
        unread_reaction: null,
        muted: false,
        muted_until: null,
      },
    };

    chat.setThreads([mockThread]);
    expect(useChatStore.getState().threads.length).toBe(1);

    const msg: ChatMessage = {
      id: "msg-2",
      client_message_id: "cli-2",
      sender: "Dương",
      text: "Đã triển khai kiến trúc mới!",
      time: "10:35",
      is_outgoing: true,
      ts: Date.now(),
    };

    chat.reconcileSentMessageInThread("thread-1", msg);
    const updated = useChatStore.getState().threads[0];
    expect(updated?.messages.length).toBe(1);
    expect(updated?.preview).toBe("Đã triển khai kiến trúc mới!");

    chat.selectThread("thread-1");
    expect(useChatStore.getState().selectedThreadId).toBe("thread-1");
    expect(useChatStore.getState().threads[0]?.unread.unread_ids).toEqual([]);
  });

  it("useContactsStore updates subtabs and phone lookup", () => {
    const contacts = useContactsStore.getState();
    contacts.setContactsSubTab("groups");
    expect(useContactsStore.getState().contactsSubTab).toBe("groups");

    contacts.setPhoneLookupLoading(true);
    expect(useContactsStore.getState().phoneLookupLoading).toBe(true);

    contacts.setPhoneLookupResult({
      user_id: "uid-888",
      display_name: "Trần B",
      zalo_name: "Trần B",
      phone: "0901234567",
      avatar: "",
      status: "online",
      friendship: "Stranger",
    });
    expect(useContactsStore.getState().phoneLookupResult?.display_name).toBe("Trần B");
    expect(useContactsStore.getState().phoneLookupLoading).toBe(false);
  });

  it("useMediaCacheStore trims media/link caches for background and caps linkMetadataCache", () => {
    const store = useMediaCacheStore.getState();
    store.resetMediaCache();
    for (let i = 0; i < 40; i++) {
      store.putMedia(`k${i}`, `asset://img/${i}.png`);
    }
    for (let i = 0; i < 210; i++) {
      store.setLinkMetadata(`https://example.com/${i}`, {
        url: `https://example.com/${i}`,
        title: `Title ${i}`,
        desc: "",
        thumb: "",
        src: "example.com",
      });
    }
    expect(Object.keys(useMediaCacheStore.getState().linkMetadataCache).length).toBe(200);

    useMediaCacheStore.getState().trimForBackground(8);
    expect(useMediaCacheStore.getState().mediaOrder.length).toBe(8);
    expect(useMediaCacheStore.getState().mediaCache.k39).toBe("asset://img/39.png");
    expect(useMediaCacheStore.getState().mediaCache.k0).toBeUndefined();
    expect(Object.keys(useMediaCacheStore.getState().linkMetadataCache).length).toBe(8);
  });

  it("useMediaCacheStore evicts least-recently-used entries when exceeding maxEntries (INV-FE-3)", () => {
    const media = useMediaCacheStore.getState();
    media.resetMediaCache();
    media.setMaxEntries(2);

    media.putMedia("k1", "data:image/png;base64,1");
    media.putMedia("k2", "data:image/png;base64,2");
    media.putMedia("k1", "data:image/png;base64,1-updated");
    media.putMedia("k3", "data:image/png;base64,3");

    const state = useMediaCacheStore.getState();
    expect(state.mediaCache.k2).toBeUndefined();
    expect(state.mediaCache.k1).toBe("data:image/png;base64,1-updated");
    expect(state.mediaCache.k3).toBe("data:image/png;base64,3");
    expect(state.mediaOrder).toEqual(["k1", "k3"]);
  });

  it("deduplicates and prepends recent stickers", () => {
    const store = usePickerCatalogStore.getState();
    store.recordRecentSticker({ sticker_id: 1, cate_id: 10, sticker_type: 1, label: "hi" });
    store.recordRecentSticker({ sticker_id: 2, cate_id: 10, sticker_type: 1, label: "bye" });
    store.recordRecentSticker({ sticker_id: 1, cate_id: 10, sticker_type: 1, label: "hi" });

    const recent = usePickerCatalogStore.getState().recentStickers;
    expect(recent.map((s) => s.sticker_id)).toEqual([1, 2]);
  });

  it("deduplicates and prepends recent emojis", () => {
    const store = usePickerCatalogStore.getState();
    store.recordRecentEmoji("😀");
    store.recordRecentEmoji("❤️");
    store.recordRecentEmoji("😀");

    expect(usePickerCatalogStore.getState().recentEmojis).toEqual(["😀", "❤️"]);
  });

  it("adds, reorders, and removes local sticker packs without duplicates", () => {
    const store = usePickerCatalogStore.getState();
    const packA = { id: 101, name: "Pack A", total_image: 12, icon_url: "" };
    const packB = { id: 102, name: "Pack B", total_image: 20, icon_url: "" };

    store.addLocalStickerPack(packA);
    store.addLocalStickerPack(packB);
    store.addLocalStickerPack(packA);
    expect(usePickerCatalogStore.getState().localStickerPacks.map((p) => p.id)).toEqual([101, 102]);

    store.moveLocalStickerPack(102, "up");
    expect(usePickerCatalogStore.getState().localStickerPacks.map((p) => p.id)).toEqual([102, 101]);

    store.removeLocalStickerPack(102);
    expect(usePickerCatalogStore.getState().localStickerPacks.map((p) => p.id)).toEqual([101]);
  });
});

function sampleSettings(overrides: Partial<AppSettings> = {}): AppSettings {
  return {
    show_all_contacts: false,
    language: "vi",
    autostart_on_boot: false,
    minimize_to_tray: true,
    unload_webview_in_tray: false,
    remember_login: true,
    download_dir: "/tmp/alolite-downloads",
    show_birthday: "all",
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
    excel_paste_mode: "image",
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
    info_drawer_open: false,
    archived_chat_status: false,
    display_on_recommend_friend: true,
    show_stranger_msg_directly: true,
    preserve_recalled_messages: false,
    ...overrides,
  };
}

describe("useSettingsStore & IpcClient port", () => {
  afterEach(() => {
    resetIpcClient();
    useSettingsStore.getState().setSettings(null);
    useUIStore.getState().clearToast();
  });

  it("applies optimistic settings update and persists via injected IpcClient", async () => {
    const base = sampleSettings();
    useSettingsStore.getState().setSettings(base);

    const savedPayloads: AppSettings[] = [];
    setIpcClient({
      ...getIpcClient(),
      saveSettings: (next) => {
        savedPayloads.push(next);
        return Promise.resolve(next);
      },
    });

    await useSettingsStore.getState().updateSettings({ theme_mode: "light" });

    expect(savedPayloads.length).toBe(1);
    expect(savedPayloads[0]?.theme_mode).toBe("light");
    expect(useSettingsStore.getState().settings?.theme_mode).toBe("light");
  });

  it("rolls back optimistic settings update and surfaces error toast when saveSettings fails", async () => {
    const base = sampleSettings({ theme_mode: "dark" });
    useSettingsStore.getState().setSettings(base);

    setIpcClient({
      ...getIpcClient(),
      saveSettings: () => Promise.reject(new Error("Không thể lưu cấu hình")),
    });

    await useSettingsStore.getState().updateSettings({ theme_mode: "light" });

    expect(useSettingsStore.getState().settings?.theme_mode).toBe("dark");
    expect(useUIStore.getState().toast?.kind).toBe("error");
    expect(useUIStore.getState().toast?.message).toBe("Không thể lưu cấu hình");
  });

  it("rolls back optimistic togglePinThread in memory without calling saveSettings when pinThread rejects", async () => {
    const base = sampleSettings({ pinned_threads: [] });
    useSettingsStore.getState().setSettings(base);
    let saveCalls = 0;

    setIpcClient({
      ...getIpcClient(),
      pinThread: () => Promise.reject(new Error("Chưa đăng nhập")),
      saveSettings: (next) => {
        saveCalls += 1;
        return Promise.resolve(next);
      },
    });

    await useSettingsStore.getState().togglePinThread("thread-1", false);

    expect(saveCalls).toBe(0);
    expect(useSettingsStore.getState().settings?.pinned_threads).toEqual([]);
    expect(useUIStore.getState().toast?.kind).toBe("error");
    expect(useUIStore.getState().toast?.message).toBe("Chưa đăng nhập");
  });

  it("mutates pinned_threads, muted_threads, and hidden_threads via single IPC without saveSettings", async () => {
    const base = sampleSettings({ pinned_threads: [], muted_threads: {}, hidden_threads: [] });
    useSettingsStore.getState().setSettings(base);
    let saveCalls = 0;
    const dispatched: string[] = [];

    setIpcClient({
      ...getIpcClient(),
      saveSettings: (next) => {
        saveCalls += 1;
        return Promise.resolve(next);
      },
      pinThread: (threadId, _isGroup, pin) => {
        dispatched.push(`pin:${threadId}:${pin}`);
        return Promise.resolve();
      },
      muteThread: (threadId, _isGroup, durationSec, mute) => {
        dispatched.push(`mute:${threadId}:${durationSec}:${mute}`);
        return Promise.resolve();
      },
      hideThread: (threadId, _isGroup, hide) => {
        dispatched.push(`hide:${threadId}:${hide}`);
        return Promise.resolve();
      },
    });

    await useSettingsStore.getState().togglePinThread("thread-1", false);
    await useSettingsStore.getState().muteThread("thread-2", true, -1, true, -1);
    await useSettingsStore.getState().hideThread("thread-3", false);

    expect(saveCalls).toBe(0);
    expect(dispatched).toEqual([
      "pin:thread-1:true",
      "mute:thread-2:-1:true",
      "hide:thread-3:true",
    ]);
    expect(useSettingsStore.getState().settings?.pinned_threads).toEqual(["thread-1"]);
    expect(useSettingsStore.getState().settings?.muted_threads).toEqual({ "thread-2": -1 });
    expect(useSettingsStore.getState().settings?.hidden_threads).toEqual(["thread-3"]);
  });

  it("rolls back muteThread and hideThread in memory without calling saveSettings on rejection", async () => {
    const base = sampleSettings({ muted_threads: { "t-1": -1 }, hidden_threads: [] });
    useSettingsStore.getState().setSettings(base);
    let saveCalls = 0;

    setIpcClient({
      ...getIpcClient(),
      saveSettings: (next) => {
        saveCalls += 1;
        return Promise.resolve(next);
      },
      muteThread: () => Promise.reject(new Error("Lỗi tắt thông báo")),
      hideThread: () => Promise.reject(new Error("Lỗi ẩn hội thoại")),
    });

    await useSettingsStore.getState().muteThread("t-1", false, 0, false, null);
    expect(useSettingsStore.getState().settings?.muted_threads).toEqual({ "t-1": -1 });
    expect(useUIStore.getState().toast?.message).toBe("Lỗi tắt thông báo");

    await useSettingsStore.getState().hideThread("t-2", false);
    expect(useSettingsStore.getState().settings?.hidden_threads).toEqual([]);
    expect(useUIStore.getState().toast?.message).toBe("Lỗi ẩn hội thoại");
    expect(saveCalls).toBe(0);
  });

  it("treats expired muted_threads timestamps as unmuted in applyThreadSettings", () => {
    const futureUntil = Math.floor(Date.now() / 1000) + 3600;
    const makeThread = (id: string, ts: number): Thread => ({
      id,
      name: id,
      preview: "",
      time: "10:00",
      avatar: null,
      phone: null,
      is_group: false,
      messages: [],
      pinned_messages: [],
      presentation: {
        members: [],
        member_count: null,
        last_message_ts: ts,
        last_message_id: "",
        last_sender: "",
        last_sender_id: "",
        last_outgoing: false,
        pinned: false,
        muted: true,
        hidden: false,
        archived: false,
      },
      unread: {
        last_seen_id: null,
        unread_ids: [],
        mention_ids: [],
        marked_unread: false,
        last_seen_react_id: null,
        unread_reaction: null,
        muted: true,
        muted_until: 100,
      },
    });

    useChatStore
      .getState()
      .setThreads([
        makeThread("expired", 1000),
        makeThread("indef", 900),
        makeThread("future", 800),
      ]);

    useChatStore.getState().applyThreadSettings(
      sampleSettings({
        muted_threads: {
          expired: 100,
          indef: -1,
          future: futureUntil,
        },
      }),
    );

    const byId = new Map(useChatStore.getState().threads.map((t) => [t.id, t]));
    expect(byId.get("expired")?.presentation.muted).toBe(false);
    expect(byId.get("expired")?.unread.muted).toBe(false);
    expect(byId.get("expired")?.unread.muted_until).toBeNull();

    expect(byId.get("indef")?.presentation.muted).toBe(true);
    expect(byId.get("indef")?.unread.muted).toBe(true);
    expect(byId.get("indef")?.unread.muted_until).toBeNull();

    expect(byId.get("future")?.presentation.muted).toBe(true);
    expect(byId.get("future")?.unread.muted).toBe(true);
    expect(byId.get("future")?.unread.muted_until).toBe(futureUntil);
    useChatStore.getState().resetChatSession();
  });

  it("derives pin sorting from settings.pinned_threads on optimistic unpin before SettingsUpdated arrives", () => {
    const makeThread = (id: string, ts: number, pinned: boolean): Thread => ({
      id,
      name: id,
      preview: "",
      time: "10:00",
      avatar: null,
      phone: null,
      is_group: false,
      messages: [],
      pinned_messages: [],
      presentation: {
        members: [],
        member_count: null,
        last_message_ts: ts,
        last_message_id: "",
        last_sender: "",
        last_sender_id: "",
        last_outgoing: false,
        pinned,
        muted: false,
        hidden: false,
        archived: false,
      },
      unread: {
        last_seen_id: null,
        unread_ids: [],
        mention_ids: [],
        marked_unread: false,
        last_seen_react_id: null,
        unread_reaction: null,
        muted: false,
        muted_until: null,
      },
    });

    const stalePinnedThread = makeThread("t-unpinned-optimistically", 1000, true);
    const newerThread = makeThread("t-newer", 5000, false);
    const optimisticSettings = sampleSettings({ pinned_threads: [] });

    expect(isThreadPinned(stalePinnedThread, optimisticSettings)).toBe(false);
    expect(isThreadPinned(stalePinnedThread, null)).toBe(true);

    const sorted = sortThreads([stalePinnedThread, newerThread], optimisticSettings);
    expect(sorted.map((t) => t.id)).toEqual(["t-newer", "t-unpinned-optimistically"]);
  });

  it("useChatStore deleteMessageLocal updates sidebar preview/time when newest or last message is deleted", () => {
    const older: ChatMessage = {
      id: "m1",
      sender: "Alice",
      text: "Older message",
      time: "09:00",
      is_outgoing: false,
      ts: 1_700_000_000_000,
      reactions: [],
      is_pinned: false,
      is_starred: false,
      client_message_id: "c1",
    };
    const newest: ChatMessage = {
      id: "m2",
      sender: "Me",
      text: "Newest message",
      time: "09:05",
      is_outgoing: true,
      ts: 1_700_000_300_000,
      reactions: [],
      is_pinned: false,
      is_starred: false,
      client_message_id: "c2",
    };
    const thread: Thread = {
      id: "t-del",
      name: "Alice",
      preview: "Newest message",
      time: "09:05",
      avatar: null,
      phone: null,
      is_group: false,
      messages: [older, newest],
      pinned_messages: [],
      presentation: {
        pinned: false,
        muted: false,
        hidden: false,
        archived: false,
        last_message_ts: 1_700_000_300_000,
        last_message_id: "m2",
        last_sender: "Me",
        last_sender_id: "",
        last_outgoing: true,
        members: [],
        member_count: null,
      },
      unread: {
        last_seen_id: null,
        unread_ids: ["m2"],
        mention_ids: ["m2"],
        marked_unread: false,
        last_seen_react_id: null,
        unread_reaction: null,
        muted: false,
        muted_until: null,
      },
    };

    useChatStore.getState().setThreads([thread]);
    useChatStore.getState().deleteMessageLocal("t-del", "m2", newest.ts);

    let updated = useChatStore.getState().threads.find((t) => t.id === "t-del")!;
    expect(updated.messages.map((m) => m.id)).toEqual(["m1"]);
    expect(updated.preview).toBe("Older message");
    expect(updated.time).toBe("09:00");
    expect(updated.presentation.last_message_id).toBe("m1");
    expect(updated.presentation.last_message_ts).toBe(older.ts);
    expect(updated.presentation.last_sender).toBe("Alice");
    expect(updated.presentation.last_outgoing).toBe(false);
    expect(updated.unread.unread_ids).toEqual([]);
    expect(updated.unread.mention_ids).toEqual([]);

    useChatStore.getState().deleteMessageLocal("t-del", "m1", older.ts);
    updated = useChatStore.getState().threads.find((t) => t.id === "t-del")!;
    expect(updated.messages).toEqual([]);
    expect(updated.preview).toBe("");
    expect(updated.time).toBe("");
    expect(updated.presentation.last_message_id).toBe("");
    expect(updated.presentation.last_message_ts).toBe(0);
  });

  it("syncs active thread to backend on selectThread, setActiveSection, and removeThreadLocal", () => {
    useChatStore.getState().resetChatSession();
    useUIStore.getState().setActiveSection("chat");
    const calls: (string | null)[] = [];
    setIpcClient({
      ...getIpcClient(),
      setActiveThread: (threadId) => {
        calls.push(threadId);
        return Promise.resolve();
      },
    });
    const dispose = initStoreHostSync();
    try {
      useChatStore.getState().selectThread("u_notify_1");
      useUIStore.getState().setActiveSection("contacts");
      useUIStore.getState().setActiveSection("chat");
      useChatStore.getState().removeThreadLocal("u_notify_1");
      expect(calls).toEqual(["u_notify_1", null, "u_notify_1", null]);
    } finally {
      dispose();
      resetIpcClient();
    }
  });

  it("keeps threadsById in 100% parity with threads across setThreads, mergeThreadsUpdate, removeThreadLocal, deleteMessageLocal, and resetChatSession", () => {
    const makeThread = (id: string, preview: string, messages: ChatMessage[] = []): Thread => ({
      id,
      name: `Thread ${id}`,
      preview,
      time: "10:00",
      avatar: null,
      phone: null,
      is_group: false,
      messages,
      pinned_messages: [],
      presentation: {
        members: [],
        member_count: null,
        last_message_ts: messages.at(-1)?.ts ?? 1000,
        last_message_id: messages.at(-1)?.id ?? "",
        last_sender: messages.at(-1)?.sender ?? "",
        last_sender_id: "",
        last_outgoing: messages.at(-1)?.is_outgoing ?? false,
        pinned: false,
        muted: false,
        hidden: false,
        archived: false,
      },
      unread: {
        last_seen_id: null,
        unread_ids: [],
        mention_ids: [],
        marked_unread: false,
        last_seen_react_id: null,
        unread_reaction: null,
        muted: false,
        muted_until: null,
      },
    });

    const assertIndexParity = () => {
      const state = useChatStore.getState();
      expect(Object.keys(state.threadsById).toSorted()).toEqual(
        state.threads.map((t) => t.id).toSorted(),
      );
      for (const thread of state.threads) {
        expect(state.threadsById[thread.id]).toBe(thread);
      }
    };

    const msg1: ChatMessage = {
      id: "m-1",
      sender: "Alice",
      text: "First",
      time: "10:00",
      is_outgoing: false,
      ts: 1000,
    };
    const msg2: ChatMessage = {
      id: "m-2",
      sender: "Alice",
      text: "Second",
      time: "10:01",
      is_outgoing: false,
      ts: 2000,
    };

    useChatStore
      .getState()
      .setThreads([makeThread("t-1", "First", [msg1, msg2]), makeThread("t-2", "Hello")]);
    assertIndexParity();
    const untouchedBefore = useChatStore.getState().threadsById["t-1"];

    useChatStore.getState().mergeThreadsUpdate([
      makeThread("t-2", "Updated", [
        {
          id: "m-2-new",
          sender: "Bob",
          text: "Updated",
          time: "10:05",
          is_outgoing: false,
          ts: 3000,
        },
      ]),
      makeThread("t-3", "Brand new"),
    ]);
    assertIndexParity();
    expect(useChatStore.getState().threadsById["t-2"]?.preview).toBe("Updated");
    expect(useChatStore.getState().threadsById["t-3"]?.preview).toBe("Brand new");
    expect(useChatStore.getState().threadsById["t-1"]).toBe(untouchedBefore);

    useChatStore.getState().deleteMessageLocal("t-1", "m-2", msg2.ts);
    assertIndexParity();
    expect(useChatStore.getState().threadsById["t-1"]?.messages.map((m) => m.id)).toEqual(["m-1"]);
    expect(useChatStore.getState().threadsById["t-1"]?.preview).toBe("First");

    useChatStore.getState().removeThreadLocal("t-2");
    assertIndexParity();
    expect(useChatStore.getState().threadsById["t-2"]).toBeUndefined();

    useChatStore.getState().resetChatSession();
    assertIndexParity();
    expect(useChatStore.getState().threadsById).toEqual({});
  });

  it("selectTotalUnreadCount computes the exact unread sum across threads", () => {
    const makeUnreadThread = (
      id: string,
      unreadIds: string[],
      markedUnread = false,
      muted = false,
    ): Thread => ({
      id,
      name: id,
      preview: "",
      time: "10:00",
      avatar: null,
      phone: null,
      is_group: false,
      messages: [],
      pinned_messages: [],
      presentation: {
        members: [],
        member_count: null,
        last_message_ts: 1000,
        last_message_id: "",
        last_sender: "",
        last_sender_id: "",
        last_outgoing: false,
        pinned: false,
        muted,
        hidden: false,
        archived: false,
      },
      unread: {
        last_seen_id: null,
        unread_ids: unreadIds,
        mention_ids: [],
        marked_unread: markedUnread,
        muted,
        muted_until: null,
        last_seen_react_id: null,
        unread_reaction: null,
      },
    });

    useChatStore
      .getState()
      .setThreads([
        makeUnreadThread("u-1", ["m1", "m2"]),
        makeUnreadThread("u-2", [], true),
        makeUnreadThread("u-3", ["m3"], false, true),
        makeUnreadThread("u-4", []),
      ]);

    expect(selectTotalUnreadCount(useChatStore.getState())).toBe(3);

    useChatStore.getState().markThreadRead("u-1");
    expect(selectTotalUnreadCount(useChatStore.getState())).toBe(1);

    // Hidden threads (either via presentation.hidden or threadSettings.hidden_threads)
    // must not inflate the global navigation unread badge.
    useChatStore.getState().setThreads([
      makeUnreadThread("u-visible", ["m1"]),
      makeUnreadThread("u-hidden-settings", ["m2", "m3"]),
      {
        ...makeUnreadThread("u-hidden-pres", ["m4", "m5"]),
        presentation: {
          ...makeUnreadThread("u-hidden-pres", []).presentation,
          hidden: true,
        },
      },
    ]);
    // Before settings arrive, presentation.hidden excludes u-hidden-pres (1 + 2 = 3).
    expect(selectTotalUnreadCount(useChatStore.getState())).toBe(3);

    useChatStore.getState().applyThreadSettings(
      sampleSettings({
        hidden_threads: ["u-hidden-settings", "u-hidden-pres"],
      }),
    );
    expect(selectTotalUnreadCount(useChatStore.getState())).toBe(1);

    useChatStore.getState().resetChatSession();
    expect(selectTotalUnreadCount(useChatStore.getState())).toBe(0);
  });

  it("ignores stale rollback when a newer mutation on the same key supersedes it", async () => {
    const base = sampleSettings({ pinned_threads: [] });
    useSettingsStore.getState().setSettings(base, { authoritative: true });

    let rejectFirst!: (err: Error) => void;
    let resolveSecond!: () => void;
    let call = 0;
    setIpcClient({
      ...getIpcClient(),
      pinThread: () => {
        call += 1;
        if (call === 1) {
          return new Promise<void>((_res, rej) => {
            rejectFirst = rej;
          });
        }
        return new Promise<void>((res) => {
          resolveSecond = res;
        });
      },
    });

    const p1 = useSettingsStore.getState().togglePinThread("t-1", false);
    const p2 = useSettingsStore.getState().togglePinThread("t-1", false);
    resolveSecond();
    await p2;
    expect(useSettingsStore.getState().settings?.pinned_threads).toEqual([]);

    rejectFirst(new Error("stale failure"));
    await p1;
    expect(useSettingsStore.getState().settings?.pinned_threads).toEqual([]);
    resetIpcClient();
  });

  it("clears matching replyingTo, forwardMsg, and quoteHighlightId on deleteMessageLocal", () => {
    const msg: ChatMessage = {
      id: "m-ref",
      sender: "Alice",
      text: "Target",
      time: "10:00",
      is_outgoing: false,
      ts: 1000,
    };
    useChatStore.getState().setThreads([
      {
        id: "t-ref",
        name: "Alice",
        preview: "Target",
        time: "10:00",
        avatar: null,
        phone: null,
        is_group: false,
        messages: [msg],
        pinned_messages: [],
        presentation: {
          members: [],
          member_count: null,
          last_message_ts: 1000,
          last_message_id: "m-ref",
          last_sender: "Alice",
          last_sender_id: "",
          last_outgoing: false,
          pinned: false,
          muted: false,
          hidden: false,
          archived: false,
        },
        unread: {
          last_seen_id: null,
          unread_ids: [],
          mention_ids: [],
          marked_unread: false,
          last_seen_react_id: null,
          unread_reaction: null,
          muted: false,
          muted_until: null,
        },
      },
    ]);
    useChatStore.getState().setReplyingTo(msg);
    useChatStore.getState().setForwardMsg(msg);
    useChatStore.getState().setQuoteHighlightId("m-ref");

    useChatStore.getState().deleteMessageLocal("t-ref", "m-ref", 1000);
    expect(useChatStore.getState().replyingTo).toBeNull();
    expect(useChatStore.getState().forwardMsg).toBeNull();
    expect(useChatStore.getState().quoteHighlightId).toBeNull();
    useChatStore.getState().resetChatSession();
  });

  it("isolates overlapping optimistic mutations so one rejection does not clobber another key", async () => {
    const base = sampleSettings({ pinned_threads: [], muted_threads: {} });
    useSettingsStore.getState().setSettings(base, { authoritative: true });
    useChatStore.getState().setThreads([
      {
        id: "t-a",
        name: "A",
        preview: "",
        time: "10:00",
        avatar: null,
        phone: null,
        is_group: false,
        messages: [],
        pinned_messages: [],
        presentation: {
          members: [],
          member_count: null,
          last_message_ts: 100,
          last_message_id: "",
          last_sender: "",
          last_sender_id: "",
          last_outgoing: false,
          pinned: false,
          muted: false,
          hidden: false,
          archived: false,
        },
        unread: {
          last_seen_id: null,
          unread_ids: [],
          mention_ids: [],
          marked_unread: false,
          last_seen_react_id: null,
          unread_reaction: null,
          muted: false,
          muted_until: null,
        },
      },
      {
        id: "t-b",
        name: "B",
        preview: "",
        time: "10:01",
        avatar: null,
        phone: null,
        is_group: false,
        messages: [],
        pinned_messages: [],
        presentation: {
          members: [],
          member_count: null,
          last_message_ts: 200,
          last_message_id: "",
          last_sender: "",
          last_sender_id: "",
          last_outgoing: false,
          pinned: false,
          muted: false,
          hidden: false,
          archived: false,
        },
        unread: {
          last_seen_id: null,
          unread_ids: [],
          mention_ids: [],
          marked_unread: false,
          last_seen_react_id: null,
          unread_reaction: null,
          muted: false,
          muted_until: null,
        },
      },
    ]);

    let rejectPin!: (err: Error) => void;
    let resolveMute!: () => void;
    setIpcClient({
      ...getIpcClient(),
      pinThread: () =>
        new Promise<void>((_res, rej) => {
          rejectPin = rej;
        }),
      muteThread: () =>
        new Promise<void>((res) => {
          resolveMute = res;
        }),
    });

    const pinPromise = useSettingsStore.getState().togglePinThread("t-a", false);
    expect(useChatStore.getState().threads.map((t) => t.id)).toEqual(["t-a", "t-b"]);
    expect(useChatStore.getState().threadsById["t-a"]?.presentation.pinned).toBe(true);

    const mutePromise = useSettingsStore.getState().muteThread("t-b", false, -1, true, -1);
    expect(useChatStore.getState().threadsById["t-b"]?.presentation.muted).toBe(true);

    useSettingsStore.getState().setSettings(sampleSettings({ theme_mode: "light" }));
    expect(useSettingsStore.getState().settings?.theme_mode).toBe("light");
    expect(useSettingsStore.getState().settings?.pinned_threads).toEqual(["t-a"]);
    expect(useSettingsStore.getState().settings?.muted_threads).toEqual({ "t-b": -1 });

    resolveMute();
    await mutePromise;
    rejectPin(new Error("Pin failed"));
    await pinPromise;

    expect(useSettingsStore.getState().settings?.pinned_threads).toEqual([]);
    expect(useSettingsStore.getState().settings?.muted_threads).toEqual({ "t-b": -1 });
    expect(useSettingsStore.getState().settings?.theme_mode).toBe("light");
    expect(useChatStore.getState().threads.map((t) => t.id)).toEqual(["t-b", "t-a"]);
    expect(useChatStore.getState().threadsById["t-b"]?.presentation.muted).toBe(true);
    expect(useChatStore.getState().threadsById["t-a"]?.presentation.pinned).toBe(false);
    useChatStore.getState().resetChatSession();
  });

  it("resets all account-scoped store fields and ignores stale in-flight autoreply loads across account switch", async () => {
    let resolveRules!: (
      rules: {
        id: string;
        keyword: string;
        match_mode?: string;
        reply_text: string;
        enabled?: boolean;
        scope?: string;
      }[],
    ) => void;
    setIpcClient({
      ...getIpcClient(),
      isTauriRuntime: () => true,
      getAutoreplyRules: () =>
        new Promise((res) => {
          resolveRules = res;
        }),
    });

    useContactsStore.getState().setFriendRequests([
      {
        user_id: "u_req_1",
        display_name: "Alice",
        zalo_name: "Alice",
        avatar: "",
        message: "Hi",
        created_at: 1000,
        recomm_type: 1,
      },
    ]);
    useContactsStore.getState().setContactsSubTab("friend_requests");
    useChatStore.getState().setSearchQuery("secret");
    useChatStore.getState().setThreadFilter("groups");
    useChatStore.getState().setInfoDrawerOpen(true);
    useChatStore.getState().setIsSyncing(true);
    useUIStore.getState().setInChatSearchOpen(true);
    useUIStore.getState().setInChatSearchQuery("private");
    useUIStore.getState().setImageViewerState({
      texKey: "k2",
      fullUrl: "asset://x.png",
      title: "x.png",
      sender: "Me",
      time: "10:00",
    });
    useUIStore.getState().setPhoneSyncOpen(true);
    useUIStore.getState().setWipeConfirmOpen(true);
    useUIStore.getState().setDevDiagnostics({} as never);
    useUIStore.getState().setUnsafeUrlPrompt({ url: "https://bad.example", verdict: "unsafe" });
    useUIStore.getState().setScanningExternalUrl("https://bad.example");
    useSettingsStore.getState().setSettings(sampleSettings({ pinned_threads: ["t1"] }));

    const loadPromise = useSettingsStore.getState().loadAutoreplyRules();
    resetAccountSession();

    resolveRules([
      {
        id: "r1",
        keyword: "hi",
        match_mode: "contains",
        reply_text: "hello",
        enabled: true,
        scope: "all",
      },
    ]);
    await loadPromise;

    expect(useContactsStore.getState().friendRequests).toEqual([]);
    expect(useContactsStore.getState().contactsSubTab).toBe("friends");
    expect(useChatStore.getState().searchQuery).toBe("");
    expect(useChatStore.getState().threadFilter).toBe("all");
    expect(useChatStore.getState().infoDrawerOpen).toBe(false);
    expect(useChatStore.getState().isSyncing).toBe(false);
    expect(useUIStore.getState().inChatSearchOpen).toBe(false);
    expect(useUIStore.getState().inChatSearchQuery).toBe("");
    expect(useUIStore.getState().imageViewerState).toBeNull();
    expect(useUIStore.getState().phoneSyncOpen).toBe(false);
    expect(useUIStore.getState().wipeConfirmOpen).toBe(false);
    expect(useUIStore.getState().devDiagnostics).toBeNull();
    expect(useUIStore.getState().unsafeUrlPrompt).toBeNull();
    expect(useUIStore.getState().scanningExternalUrl).toBeNull();
    expect(useSettingsStore.getState().settings).toBeNull();
    expect(useChatStore.getState().threadSettings).toBeNull();
    expect(useSettingsStore.getState().autoreplyRules).toEqual([]);
  });
});

describe("useChatStore mergeThreadsUpdate fast-path and batched bootstrap hydration", () => {
  const makeTestThread = (id: string, ts: number, pinned = false): Thread => ({
    id,
    name: `Thread ${id}`,
    preview: `Preview ${id}`,
    time: "10:00",
    avatar: null,
    phone: null,
    is_group: false,
    messages: [
      {
        id: `${ts}`,
        sender: `User ${id}`,
        text: `Preview ${id}`,
        time: "10:00",
        is_outgoing: false,
        ts,
      },
    ],
    pinned_messages: [],
    presentation: {
      pinned,
      muted: false,
      hidden: false,
      archived: false,
      last_message_ts: ts,
      last_message_id: `${ts}`,
      last_sender: `User ${id}`,
      last_sender_id: "",
      last_outgoing: false,
      members: [],
      member_count: null,
    },
    unread: {
      last_seen_id: null,
      unread_ids: [],
      mention_ids: [],
      marked_unread: false,
      muted: false,
      muted_until: null,
      last_seen_react_id: null,
      unread_reaction: null,
    },
  });

  it("preserves order on in-place updates and re-sorts when timestamp or new thread changes order", () => {
    useChatStore.getState().resetChatSession();
    useChatStore.getState().applyThreadSettings({
      pinned_threads: ["t1"],
      hidden_threads: [],
      archived_threads: [],
      muted_threads: {},
    });
    useChatStore
      .getState()
      .setThreads([
        makeTestThread("t1", 1000, true),
        makeTestThread("t2", 3000),
        makeTestThread("t3", 2000),
      ]);

    expect(useChatStore.getState().threads.map((t) => t.id)).toEqual(["t1", "t2", "t3"]);

    // In-place update that does not change relative sort order.
    useChatStore.getState().mergeThreadsUpdate([makeTestThread("t2", 3500)]);
    expect(useChatStore.getState().threads.map((t) => t.id)).toEqual(["t1", "t2", "t3"]);
    expect(useChatStore.getState().threadsById.t2?.presentation.last_message_ts).toBe(3500);

    // Update that promotes t3 above t2 (while keeping pinned t1 first).
    useChatStore.getState().mergeThreadsUpdate([makeTestThread("t3", 5000)]);
    expect(useChatStore.getState().threads.map((t) => t.id)).toEqual(["t1", "t3", "t2"]);
    expect(useChatStore.getState().threadsById.t3?.presentation.last_message_ts).toBe(5000);

    // New thread arriving with newest timestamp slots right after pinned t1.
    useChatStore.getState().mergeThreadsUpdate([makeTestThread("t4", 6000)]);
    expect(useChatStore.getState().threads.map((t) => t.id)).toEqual(["t1", "t4", "t3", "t2"]);
    expect(Object.keys(useChatStore.getState().threadsById).length).toBe(4);
  });

  it("hydrates chat and picker catalog bootstrap state atomically", () => {
    useChatStore.getState().resetChatSession();
    useChatStore.getState().applyThreadSettings({
      pinned_threads: ["t2"],
      hidden_threads: [],
      archived_threads: [],
      muted_threads: {},
    });
    useChatStore.getState().hydrateBootstrap({
      threads: [makeTestThread("t1", 5000), makeTestThread("t2", 1000)],
      infoDrawerOpen: true,
      pinnedPacks: [],
      isSyncing: true,
      phoneSyncRunning: false,
    });

    const chatState = useChatStore.getState();
    expect(chatState.threads.map((t) => t.id)).toEqual(["t2", "t1"]);
    expect(chatState.threadsById.t2?.presentation.pinned).toBe(true);
    expect(chatState.selectedThreadId).toBeNull();
    expect(chatState.infoDrawerOpen).toBe(true);
    expect(chatState.isSyncing).toBe(true);

    usePickerCatalogStore.getState().hydrateStickerBootstrap(
      [{ sticker_id: 1, cate_id: 10, sticker_type: 1, label: "wave" }],
      [],
      [
        {
          cate_id: 42,
          name: "Pack 42",
          items: [{ sticker_id: 9, cate_id: 42, sticker_type: 1, label: "wave" }],
        },
      ],
    );
    const catalogState = usePickerCatalogStore.getState();
    expect(catalogState.popularStickers).toHaveLength(1);
    expect(catalogState.stickerPackItems[42]?.[0]?.sticker_id).toBe(9);
  });
});

describe("useSettingsStore.toggleArchiveThread", () => {
  it("optimistically updates archived_threads and rolls back when archiveThread rejects", async () => {
    const calls: { threadId: string; isGroup: boolean; archived: boolean }[] = [];
    setIpcClient({
      ...getIpcClient(),
      archiveThread: (threadId, isGroup, archived) => {
        calls.push({ threadId, isGroup, archived });
        return Promise.reject(new Error("Lỗi chuyển mục"));
      },
    });

    useSettingsStore.getState().setSettings(
      sampleSettings({
        archived_chat_status: true,
        archived_threads: [],
      }),
    );

    await useSettingsStore.getState().toggleArchiveThread("peer-arch", false);
    expect(calls).toEqual([{ threadId: "peer-arch", isGroup: false, archived: true }]);
    expect(useSettingsStore.getState().settings?.archived_threads).toEqual([]);
    expect(useUIStore.getState().toast?.kind).toBe("error");
    expect(useUIStore.getState().toast?.message).toBe("Lỗi chuyển mục");
  });
});

describe("preserve_recalled_messages settings propagation", () => {
  it("propagates preserve_recalled_messages from useSettingsStore to useChatStore and masks preview on toggle OFF", async () => {
    const base = sampleSettings();
    const mockIpc = {
      saveSettings: (next: typeof base) => Promise.resolve(next),
    };
    setIpcClient(mockIpc as unknown as Parameters<typeof setIpcClient>[0]);
    useSettingsStore.getState().setSettings(base);
    useChatStore.getState().setThreads([
      {
        id: "t-prop",
        name: "Alice",
        preview: "Secret text",
        time: "10:00",
        avatar: null,
        phone: null,
        is_group: false,
        messages: [
          {
            id: "m-prop",
            kind: "text",
            sender: "Alice",
            text: "Secret text",
            time: "10:00",
            is_outgoing: false,
            ts: 1000,
          },
        ],
        pinned_messages: [],
        unread: {
          last_seen_id: null,
          last_seen_react_id: null,
          unread_ids: [],
          mention_ids: [],
          unread_reaction: null,
          muted: false,
          muted_until: null,
          marked_unread: false,
        },
        presentation: {
          members: [],
          member_count: null,
          last_message_ts: 1000,
          last_message_id: "m-prop",
          last_sender: "Alice",
          last_sender_id: "u1",
          last_outgoing: false,
          pinned: false,
          muted: false,
          hidden: false,
          archived: false,
        },
      },
    ]);

    await useSettingsStore.getState().updateSettings({ preserve_recalled_messages: true });
    useChatStore.getState().recallMessageLocal("t-prop", "m-prop", 1000);
    const preservedThread = useChatStore.getState().threadsById["t-prop"];
    expect(preservedThread?.messages[0]?.is_recalled).toBe(true);
    expect(preservedThread?.messages[0]?.text).toBe("Secret text");
    expect(preservedThread?.preview).toBe("[Đã thu hồi] Secret text");

    // Toggle OFF immediately masks sidebar preview (INV-R3).
    await useSettingsStore.getState().updateSettings({ preserve_recalled_messages: false });
    const maskedThread = useChatStore.getState().threadsById["t-prop"];
    expect(maskedThread?.preview).toBe("[Tin nhắn đã thu hồi]");

    useChatStore.getState().resetChatSession();
    resetIpcClient();
  });

  it("evicts inactive thread messages on selectThread while preserving sidebar preview and incrementing threadGeneration", () => {
    useChatStore.getState().resetChatSession();
    const mkThread = (id: string, preview: string, ts: number, msgId: string): Thread => ({
      id,
      name: id,
      is_group: false,
      avatar: null,
      phone: null,
      preview,
      time: "10:00",
      messages: [
        {
          id: msgId,
          sender: id,
          text: preview,
          time: "10:00",
          ts,
          is_outgoing: false,
          kind: "text",
          delivery: "Delivered",
          is_pinned: false,
          is_starred: false,
          is_recalled: false,
          reactions: [],
          reaction_summaries: [],
        },
      ],
      pinned_messages: [],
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
      presentation: {
        members: [],
        member_count: null,
        last_message_ts: ts,
        last_message_id: msgId,
        last_sender: id,
        last_sender_id: "",
        last_outgoing: false,
        pinned: false,
        muted: false,
        hidden: false,
        archived: false,
      },
    });
    useChatStore
      .getState()
      .setThreads([
        mkThread("t1", "Tin cuoi T1", 100, "m1"),
        mkThread("t2", "Tin cuoi T2", 200, "m2"),
      ]);

    const gen0 = useChatStore.getState().threadGeneration;
    useChatStore.getState().selectThread("t1");
    expect(useChatStore.getState().threadGeneration).toBe(gen0 + 1);
    expect(useChatStore.getState().threadsById.t1?.messages.length).toBe(1);

    useChatStore.getState().selectThread("t2");
    expect(useChatStore.getState().threadGeneration).toBe(gen0 + 2);
    expect(useChatStore.getState().threadsById.t1?.messages).toEqual([]);
    expect(useChatStore.getState().threadsById.t1?.preview).toBe("Tin cuoi T1");
    expect(useChatStore.getState().threadsById.t1?.presentation.last_message_ts).toBe(100);
    expect(useChatStore.getState().threadsById.t2?.messages.length).toBe(1);
  });
});
