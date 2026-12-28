import { describe, expect, it } from "bun:test";
import { getIpcClient, resetIpcClient, setIpcClient } from "@/shared/api/ipc";
import type {
  AppSettings,
  ChatMessage,
  CoreBootstrapSnapshot,
  Thread,
} from "@/shared/types/ipc.generated";
import { matchesVnQuery, normalizeAvatarUrl } from "@/shared/utils/text";
import { uniqueReferenceIndex } from "@/shared/domain/messages";
import {
  bootstrapStores,
  dispatchCoreEvent,
  useAuthStore,
  useCallStore,
  useChatStore,
  useContactsStore,
  useMediaCacheStore,
  usePickerCatalogStore,
  useUIStore,
} from "./index";

function makeSettings(): AppSettings {
  return {
    show_all_contacts: false,
    language: "Tiếng Việt",
    autostart_on_boot: true,
    minimize_to_tray: true,
    unload_webview_in_tray: false,
    remember_login: true,
    download_dir: "/tmp/dl",
    show_birthday: "Không hiện",
    show_online_status: true,
    show_seen_status: true,
    allow_message_from: "Tất cả mọi người",
    block_typing: false,
    block_delivered: false,
    block_seen: false,
    allow_call_from: "Bạn bè",
    allow_search_by_phone: true,
    friend_src_qr: true,
    friend_src_group: true,
    friend_src_card: true,
    theme_mode: "dark",
    use_avatar_as_wallpaper: false,
    enable_notifications: true,
    play_notification_sound: false,
    notification_show_avatar: true,
    quick_messages_enabled: true,
    hidden_chat_pin_enabled: true,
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
    multi_profile_name: "acc2",
    font_size: "medium",
    info_drawer_open: false,
    archived_chat_status: false,
    display_on_recommend_friend: true,
    show_stranger_msg_directly: true,
    preserve_recalled_messages: false,
  };
}

function makeThread(id: string, name: string, ts: number, msgs: ChatMessage[] = []): Thread {
  return {
    id,
    name,
    preview: msgs[msgs.length - 1]?.text ?? "",
    time: "12:00",
    avatar: null,
    phone: null,
    is_group: false,
    messages: msgs,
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
      last_message_id: msgs[msgs.length - 1]?.id ?? "",
      last_sender: name,
      last_sender_id: id,
      last_outgoing: false,
      pinned: false,
      muted: false,
      hidden: false,
      archived: false,
    },
  };
}

describe("coreEventRouter + feature domain invariants", () => {
  it("folds Vietnamese diacritics accurately in search", () => {
    expect(matchesVnQuery("Nguyễn Văn Đông", "nguyen van dong")).toBe(true);
    expect(matchesVnQuery("Nhóm Đồ Án KLTN", "do an kltn")).toBe(true);
    expect(matchesVnQuery("Trần Minh", "pham")).toBe(false);
  });

  it("preserves exact selectedThreadId across ThreadsUpdated refreshes even with duplicate names (#63)", () => {
    const settings = makeSettings();
    const t1 = makeThread("u_100", "Minh Anh", 1000, [
      {
        id: "m1",
        sender: "Minh Anh",
        text: "Hi",
        time: "10:00",
        is_outgoing: false,
        ts: 1000,
      },
    ]);
    const t2 = makeThread("u_200", "Minh Anh", 900, [
      {
        id: "m2",
        sender: "Minh Anh",
        text: "Hello",
        time: "09:00",
        is_outgoing: false,
        ts: 900,
      },
    ]);

    const snapshot: CoreBootstrapSnapshot = {
      app_version: "0.0.1",
      dev_mode: false,
      logged_in: true,
      uin: "999",
      display_name: "Test",
      avatar: null,
      contact_aliases: {},
      conversation_labels: { labels: [], version: 0 },
      quick_messages: { items: [], version: 0, cursor: 0 },
      threads: [t1, t2],
      settings,
      saved_accounts: [],
      popular_stickers: [],
      onion_stickers: [],
      pinned_packs: [],
      app_logo_data_url: "",
      active_db_path: "test.db",
      sync_running: false,
      phone_sync_running: false,
      inline_video_supported: true,
      inline_video_reason: null,
      voice_call_supported: true,
      voice_call_reason: null,
    };

    bootstrapStores(snapshot);
    expect(useChatStore.getState().selectedThreadId).toBeNull();
    useChatStore.getState().selectThread("u_200");
    expect(useChatStore.getState().selectedThreadId).toBe("u_200");

    const updatedThread = makeThread("u_100", "Minh Anh", 2000, [
      {
        id: "m3",
        sender: "Minh Anh",
        text: "Ping",
        time: "10:05",
        is_outgoing: false,
        ts: 2000,
      },
    ]);
    updatedThread.unread.unread_ids = ["m3"];

    dispatchCoreEvent({
      type: "ThreadsUpdated",
      payload: {
        threads: [updatedThread],
      },
    });

    const chat = useChatStore.getState();
    expect(chat.selectedThreadId).toBe("u_200");
    expect(chat.threads.find((t) => t.id === "u_100")?.unread.unread_ids.length).toBe(1);
    expect(chat.threads[0]?.id).toBe("u_100");
  });

  it("does not fabricate unread_ids from message array growth when UnreadState is empty (#74)", () => {
    const settings = makeSettings();
    const t1 = makeThread("u_100", "Minh Anh", 1000, [
      {
        id: "100",
        sender: "Minh Anh",
        text: "Old 1",
        time: "10:00",
        is_outgoing: false,
        ts: 1000,
      },
    ]);
    t1.unread.last_seen_id = "100";
    const t2 = makeThread("u_200", "Binh", 500);
    bootstrapStores({
      app_version: "0.0.1",
      dev_mode: false,
      logged_in: true,
      uin: "999",
      display_name: "Me",
      avatar: null,
      contact_aliases: {},
      conversation_labels: { labels: [], version: 0 },
      quick_messages: { items: [], version: 0, cursor: 0 },
      threads: [t1, t2],
      settings,
      saved_accounts: [],
      popular_stickers: [],
      onion_stickers: [],
      pinned_packs: [],
      app_logo_data_url: "",
      active_db_path: "test.db",
      sync_running: false,
      phone_sync_running: false,
      inline_video_supported: true,
      inline_video_reason: null,
      voice_call_supported: true,
      voice_call_reason: null,
    });
    useChatStore.getState().selectThread("u_200");

    const hydratedUpdate = makeThread("u_100", "Minh Anh", 1500, [
      {
        id: "99",
        sender: "Minh Anh",
        text: "Older",
        time: "09:59",
        is_outgoing: false,
        ts: 900,
      },
      {
        id: "100",
        sender: "Minh Anh",
        text: "Old 1",
        time: "10:00",
        is_outgoing: false,
        ts: 1000,
      },
    ]);
    dispatchCoreEvent({
      type: "ThreadsUpdated",
      payload: { threads: [hydratedUpdate] },
    });

    const chat = useChatStore.getState();
    expect(chat.threads.find((t) => t.id === "u_100")?.unread.unread_ids.length).toBe(0);
    expect(chat.threads.find((t) => t.id === "u_100")?.unread.last_seen_id).toBe("100");
  });

  it("syncs SettingsUpdated into useSettingsStore and re-sorts pinned threads", () => {
    const settings = makeSettings();
    const older = makeThread("u_old", "Older", 100);
    const newer = makeThread("u_new", "Newer", 200);
    bootstrapStores({
      app_version: "0.0.1",
      dev_mode: false,
      logged_in: true,
      uin: "999",
      display_name: "Me",
      avatar: null,
      contact_aliases: {},
      conversation_labels: { labels: [], version: 0 },
      quick_messages: { items: [], version: 0, cursor: 0 },
      threads: [newer, older],
      settings,
      saved_accounts: [],
      popular_stickers: [],
      onion_stickers: [],
      pinned_packs: [],
      app_logo_data_url: "",
      active_db_path: "test.db",
      sync_running: false,
      phone_sync_running: false,
      inline_video_supported: true,
      inline_video_reason: null,
      voice_call_supported: true,
      voice_call_reason: null,
    });
    expect(useChatStore.getState().threads.map((t) => t.id)).toEqual(["u_new", "u_old"]);

    dispatchCoreEvent({
      type: "SettingsUpdated",
      payload: {
        settings: {
          ...settings,
          pinned_threads: ["u_old"],
        },
      },
    });

    expect(useChatStore.getState().threads.map((t) => t.id)).toEqual(["u_old", "u_new"]);
    expect(useChatStore.getState().threads[0]?.presentation.pinned).toBe(true);
  });

  it("reconciles MessageSent, Reacted, MessageRecalled, and MessageDeleted cleanly (INV-4)", () => {
    const settings = makeSettings();
    const baseThread = makeThread("u_1", "Alice", 100);
    bootstrapStores({
      app_version: "0.0.1",
      dev_mode: false,
      logged_in: true,
      uin: "999",
      display_name: "Me",
      avatar: null,
      contact_aliases: {},
      conversation_labels: { labels: [], version: 0 },
      quick_messages: { items: [], version: 0, cursor: 0 },
      threads: [baseThread],
      settings,
      saved_accounts: [],
      popular_stickers: [],
      onion_stickers: [],
      pinned_packs: [],
      app_logo_data_url: "",
      active_db_path: "test.db",
      sync_running: false,
      phone_sync_running: false,
      inline_video_supported: true,
      inline_video_reason: null,
      voice_call_supported: true,
      voice_call_reason: null,
    });

    dispatchCoreEvent({
      type: "MessageSent",
      payload: {
        client_message_id: "c1",
        thread_id: "u_1",
        text: "Xin chào",
        msg_id: "srv_1",
      },
    });
    expect(useChatStore.getState().threads[0]?.messages).toHaveLength(1);
    expect(useChatStore.getState().threads[0]?.messages[0]?.id).toBe("srv_1");

    dispatchCoreEvent({
      type: "Reacted",
      payload: { thread_id: "u_1", msg_id: "srv_1", ts: 0, reaction: "\u{1F44D}" },
    });
    expect(useChatStore.getState().threads[0]?.messages[0]?.reactions).toEqual(["\u{1F44D}"]);

    dispatchCoreEvent({
      type: "MessageRecalled",
      payload: { thread_id: "u_1", msg_id: "srv_1", ts: 0 },
    });
    expect(useChatStore.getState().threads[0]?.messages[0]?.text).toBe("[Tin nhắn đã thu hồi]");

    dispatchCoreEvent({
      type: "MessageDeleted",
      payload: { thread_id: "u_1", msg_id: "srv_1", ts: 0 },
    });
    expect(useChatStore.getState().threads[0]?.messages).toHaveLength(0);
  });

  it("appends CallHistoryRecorded messages to the target thread", () => {
    useChatStore.getState().setThreads([
      {
        id: "u_1",
        name: "Alice",
        preview: "",
        time: "10:00",
        avatar: null,
        phone: null,
        is_group: false,
        messages: [],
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
      },
    ]);

    dispatchCoreEvent({
      type: "CallHistoryRecorded",
      payload: {
        thread_id: "u_1",
        msg: {
          id: "call_777",
          kind: "call",
          sender: "Tôi",
          text: "Cuộc gọi thoại (01:23)",
          time: "12:00",
          is_outgoing: true,
          ts: 5000,
          call_outcome: "completed",
          call_duration_secs: 83,
        },
      },
    });

    const msgs = useChatStore.getState().threads[0]?.messages ?? [];
    expect(msgs).toHaveLength(1);
    expect(msgs[0]?.id).toBe("call_777");
    expect(msgs[0]?.kind).toBe("call");
    expect(msgs[0]?.call_outcome).toBe("completed");
    expect(msgs[0]?.call_duration_secs).toBe(83);
  });

  it("resets chat, contacts, call, and media cache on LoggedOut to isolate accounts", () => {
    useMediaCacheStore.getState().putMedia("img_1", "data:image/png;base64,abc");
    useContactsStore.getState().setFriendStatus("u_1", "Friend");
    dispatchCoreEvent({
      type: "CallStateChanged",
      payload: {
        phase: "incoming_ringing",
        call_id: 9001,
        peer_id: "u_1",
        peer_name: "Alice",
        peer_avatar: null,
        is_incoming: true,
        is_muted: false,
        is_held: false,
        is_video: false,
        is_camera_enabled: false,
        is_screen_sharing: false,
        peer_muted: false,
        started_at_ms: null,
        end_reason: null,
      },
    });
    expect(useCallStore.getState().phase).toBe("incoming_ringing");
    expect(useCallStore.getState().callId).toBe(9001);

    dispatchCoreEvent({ type: "LoggedOut" });

    expect(useAuthStore.getState().loggedIn).toBe(false);
    expect(useChatStore.getState().threads).toHaveLength(0);
    expect(useChatStore.getState().selectedThreadId).toBeNull();
    expect(useContactsStore.getState().friendStatusByUid).toEqual({});
    expect(useMediaCacheStore.getState().mediaCache).toEqual({});
    expect(useCallStore.getState().phase).toBe("idle");
    expect(useCallStore.getState().callId).toBeNull();
  });

  it("refuses ambiguous quote-jump text references just like Rust unique_reference_index", () => {
    const dupMessages: ChatMessage[] = [
      {
        id: "1",
        sender: "A",
        text: "ok",
        time: "10:00",
        is_outgoing: false,
        ts: 1,
      },
      {
        id: "2",
        sender: "B",
        text: "ok",
        time: "10:01",
        is_outgoing: true,
        ts: 2,
      },
    ];
    expect(uniqueReferenceIndex(dupMessages, "ok")).toBeNull();
    expect(uniqueReferenceIndex(dupMessages, "2")).toBe(1);
  });

  it("propagates voice_call_supported and voice_call_reason from bootstrap snapshot into call store", () => {
    const settings = makeSettings();
    bootstrapStores({
      app_version: "0.0.1",
      dev_mode: false,
      logged_in: false,
      uin: "",
      display_name: "",
      avatar: null,
      contact_aliases: {},
      conversation_labels: { labels: [], version: 0 },
      quick_messages: { items: [], version: 0, cursor: 0 },
      threads: [],
      settings,
      saved_accounts: [],
      popular_stickers: [],
      onion_stickers: [],
      pinned_packs: [],
      app_logo_data_url: "",
      active_db_path: "test.db",
      sync_running: false,
      phone_sync_running: false,
      inline_video_supported: true,
      inline_video_reason: null,
      voice_call_supported: false,
      voice_call_reason: "Gọi thoại hiện chưa hỗ trợ trên nền tảng này.",
    });

    expect(useCallStore.getState().voiceCallSupported).toBe(false);
    expect(useCallStore.getState().voiceCallReason).toBe(
      "Gọi thoại hiện chưa hỗ trợ trên nền tảng này.",
    );
  });

  it("normalizes QR and profile avatar URLs cleanly", () => {
    expect(normalizeAvatarUrl("http://s120-ava-talk.zadn.vn/jxl/avatar.jxl?jxlstatus=1")).toBe(
      "https://s120-ava-talk.zadn.vn/jpg/avatar.jpg?jxlstatus=1",
    );
    expect(normalizeAvatarUrl("data:image/png;base64,iVBORw0KGgo=")).toBe(
      "data:image/png;base64,iVBORw0KGgo=",
    );
    expect(normalizeAvatarUrl("https://s120-ava-talk.zadn.vn/default")).toBe("");
    expect(normalizeAvatarUrl("   ")).toBe("");
  });

  it("formats PhoneSyncFinished toast cleanly without showing +0 messages", () => {
    dispatchCoreEvent({
      type: "PhoneSyncFinished",
      payload: {
        threads: [],
        added: 0,
        active_threads: 33,
        cancelled: false,
        error: null,
        code: null,
      },
    });
    expect(useUIStore.getState().toast?.message).toBe("Đồng bộ hoàn tất (33 hội thoại)");

    dispatchCoreEvent({
      type: "PhoneSyncFinished",
      payload: {
        threads: [],
        added: 120,
        active_threads: 33,
        cancelled: false,
        error: null,
        code: null,
      },
    });
    expect(useUIStore.getState().toast?.message).toBe("Đã đồng bộ 120 tin nhắn (33 hội thoại)");
  });

  it("resets chat, contacts, media, and call stores when LoginSuccess switches to a different uin", () => {
    useAuthStore.getState().setLoggedIn({
      uin: "111",
      displayName: "Acc A",
      avatar: null,
    });
    useAuthStore.getState().setSavedAccounts([
      { uin: "111", display_name: "Acc A", avatar: null, last_active_ts: 1, is_current: true },
      { uin: "222", display_name: "Acc B", avatar: null, last_active_ts: 2, is_current: false },
    ]);
    useChatStore.getState().setThreads([makeThread("t_a", "Thread A", 1000)]);
    useChatStore.getState().selectThread("t_a");
    useContactsStore.getState().setFriendStatus("u_a", "Friend");
    useMediaCacheStore.getState().putMedia("k_a", "data:image/png;base64,aaa");

    dispatchCoreEvent({
      type: "LoginSuccess",
      payload: { name: "Acc B", uin: "222", avatar: null },
    });

    expect(useAuthStore.getState().uin).toBe("222");
    expect(useChatStore.getState().threads).toHaveLength(0);
    expect(useChatStore.getState().selectedThreadId).toBeNull();
    expect(useContactsStore.getState().friendStatusByUid).toEqual({});
    expect(useMediaCacheStore.getState().mediaCache).toEqual({});
    expect(useCallStore.getState().phase).toBe("idle");
    expect(useAuthStore.getState().savedAccounts.find((a) => a.uin === "222")?.is_current).toBe(
      true,
    );
    expect(useAuthStore.getState().savedAccounts.find((a) => a.uin === "111")?.is_current).toBe(
      false,
    );
  });

  it("preserves chat threads and selection when LoginSuccess repeats the same uin", () => {
    useAuthStore.getState().setLoggedIn({
      uin: "111",
      displayName: "Acc A",
      avatar: null,
    });
    useChatStore.getState().setThreads([makeThread("t_a", "Thread A", 1000)]);
    useChatStore.getState().selectThread("t_a");

    dispatchCoreEvent({
      type: "LoginSuccess",
      payload: { name: "Acc A Updated", uin: "111", avatar: null },
    });

    expect(useChatStore.getState().threads).toHaveLength(1);
    expect(useChatStore.getState().selectedThreadId).toBe("t_a");
  });

  it("removes deleted thread and clears selectedThreadId on ThreadDeleted", () => {
    const groupThread: Thread = { ...makeThread("g77", "Group 77", 1000), is_group: true };
    const keepThread = makeThread("u88", "Keep", 1001);
    useChatStore.getState().setThreads([groupThread, keepThread]);
    useChatStore.getState().selectThread("g77");

    dispatchCoreEvent({
      type: "ThreadDeleted",
      payload: { thread_id: "g77", aliases: ["77", "g77", "group_77"] },
    });

    expect(useChatStore.getState().threads.map((t) => t.id)).toEqual(["u88"]);
    expect(useChatStore.getState().selectedThreadId).toBeNull();
    expect(useUIStore.getState().statusMessage).toBe("Đã xóa hội thoại");
  });

  it("keeps selectedThreadId null on initial ThreadsUpdated when no thread is selected", () => {
    useChatStore.getState().setThreads([]);
    useChatStore.getState().selectThread(null);
    const t1 = makeThread("u_100", "Minh Anh", 1000);
    dispatchCoreEvent({
      type: "ThreadsUpdated",
      payload: { threads: [t1] },
    });

    expect(useChatStore.getState().threads.map((t) => t.id)).toEqual(["u_100"]);
    expect(useChatStore.getState().selectedThreadId).toBeNull();
  });

  it("routes TrendingGifsLoaded, GifSearchResults, and GifSent into media and chat stores", () => {
    const settings = makeSettings();
    const t1 = makeThread("u_gif", "Minh Anh", 1000);
    bootstrapStores({
      app_version: "0.0.1",
      dev_mode: false,
      logged_in: true,
      uin: "999",
      display_name: "Me",
      avatar: null,
      contact_aliases: {},
      conversation_labels: { labels: [], version: 0 },
      quick_messages: { items: [], version: 0, cursor: 0 },
      threads: [t1],
      settings,
      saved_accounts: [],
      popular_stickers: [],
      onion_stickers: [],
      pinned_packs: [],
      app_logo_data_url: "",
      active_db_path: "test.db",
      sync_running: false,
      phone_sync_running: false,
      inline_video_supported: true,
      inline_video_reason: null,
      voice_call_supported: true,
      voice_call_reason: null,
    });

    const gif = {
      id: "giphy_01",
      url: "https://media.giphy.com/media/01/giphy.gif",
      thumb_url: "https://media.giphy.com/media/01/200w.gif",
      width: 480,
      height: 270,
    };

    const gif2 = {
      id: "giphy_02",
      url: "https://media.giphy.com/media/02/giphy.gif",
      thumb_url: "https://media.giphy.com/media/02/200w.gif",
      width: 320,
      height: 240,
    };

    usePickerCatalogStore.getState().recordRecentGif(gif);
    usePickerCatalogStore.getState().recordRecentGif(gif2);
    usePickerCatalogStore.getState().recordRecentGif(gif);
    expect(usePickerCatalogStore.getState().recentGifs.map((g) => g.id)).toEqual([
      "giphy_01",
      "giphy_02",
    ]);

    usePickerCatalogStore.getState().setTrendingGifsLoading(true);
    dispatchCoreEvent({
      type: "TrendingGifsLoaded",
      payload: { items: [gif], offset: 0, has_more: true, error: null },
    });
    dispatchCoreEvent({
      type: "TrendingGifsLoaded",
      payload: { items: [gif, gif2], offset: 1, has_more: false, error: null },
    });
    expect(usePickerCatalogStore.getState().trendingGifs).toEqual([gif, gif2]);
    expect(usePickerCatalogStore.getState().trendingGifsLoading).toBe(false);
    expect(usePickerCatalogStore.getState().trendingGifsLoaded).toBe(true);
    expect(usePickerCatalogStore.getState().trendingGifsHasMore).toBe(false);

    dispatchCoreEvent({
      type: "GifCategoriesLoaded",
      payload: {
        categories: [{ id: 10, name: "Hài hước", thumb_url: "https://cdn.zdn.vn/c10.png" }],
        error: null,
      },
    });
    dispatchCoreEvent({
      type: "GifCategoryItemsLoaded",
      payload: { cate_id: 10, items: [gif2], offset: 0, has_more: true, error: null },
    });
    expect(usePickerCatalogStore.getState().gifCategories.length).toBe(1);
    expect(usePickerCatalogStore.getState().gifCategoryItems[10]).toEqual([gif2]);
    expect(usePickerCatalogStore.getState().gifCategoryHasMore[10]).toBe(true);

    // Out-of-order search results for an older query must be ignored.
    usePickerCatalogStore.getState().beginGifSearch("dog");
    dispatchCoreEvent({
      type: "GifSearchResults",
      payload: { keyword: "cat", items: [gif], offset: 0, has_more: false, error: null },
    });
    expect(usePickerCatalogStore.getState().gifSearchResults).toEqual([]);
    expect(usePickerCatalogStore.getState().gifSearchLoading).toBe(true);

    dispatchCoreEvent({
      type: "GifSearchResults",
      payload: { keyword: "dog", items: [gif], offset: 0, has_more: true, error: null },
    });
    expect(usePickerCatalogStore.getState().gifSearchQuery).toBe("dog");
    expect(usePickerCatalogStore.getState().gifSearchResults).toEqual([gif]);
    expect(usePickerCatalogStore.getState().gifSearchLoading).toBe(false);
    expect(usePickerCatalogStore.getState().gifSearchHasMore).toBe(true);

    dispatchCoreEvent({
      type: "GifSent",
      payload: {
        client_message_id: "1731215400123",
        thread_id: "u_gif",
        msg_id: "88001",
        gif,
      },
    });
    // Server echo with unknown kind preserves kind: "gif".
    dispatchCoreEvent({
      type: "ThreadsUpdated",
      payload: {
        threads: [
          makeThread("u_gif", "Minh Anh", 2000, [
            {
              id: "88001",
              client_message_id: "1731215400123",
              kind: "unknown",
              sender: "Tôi",
              text: "[GIF]",
              time: "10:05",
              is_outgoing: true,
              ts: 2000,
              link_url: gif.url,
              link_thumb: gif.thumb_url,
            },
          ]),
        ],
      },
    });
    const updated = useChatStore.getState().threads.find((t) => t.id === "u_gif");
    const sent = updated?.messages.find((m) => m.id === "88001");
    expect(sent?.kind).toBe("gif");
    expect(sent?.text).toBe("[GIF]");
    expect(sent?.link_url).toBe(gif.url);
    expect(sent?.link_thumb).toBe(gif.thumb_url);

    usePickerCatalogStore.getState().resetPickerCatalog();
    expect(usePickerCatalogStore.getState().recentGifs).toEqual([]);
    expect(usePickerCatalogStore.getState().trendingGifs).toEqual([]);
    expect(usePickerCatalogStore.getState().trendingGifsLoaded).toBe(false);
    expect(usePickerCatalogStore.getState().gifCategories).toEqual([]);
    expect(usePickerCatalogStore.getState().gifSearchResults).toEqual([]);
  });

  it("preserves presentation.pinned on partial WS ThreadsUpdated and clears it on server unpin SettingsUpdated", () => {
    const settings = { ...makeSettings(), pinned_threads: ["u_old"] };
    const pinnedThread = {
      ...makeThread("u_old", "Older", 100),
      presentation: {
        ...makeThread("u_old", "Older", 100).presentation,
        pinned: true,
      },
    };
    const newerThread = makeThread("u_new", "Newer", 200);
    bootstrapStores({
      app_version: "0.0.1",
      dev_mode: false,
      logged_in: true,
      uin: "999",
      display_name: "Me",
      avatar: null,
      contact_aliases: {},
      conversation_labels: { labels: [], version: 0 },
      quick_messages: { items: [], version: 0, cursor: 0 },
      threads: [pinnedThread, newerThread],
      settings,
      saved_accounts: [],
      popular_stickers: [],
      onion_stickers: [],
      pinned_packs: [],
      app_logo_data_url: "",
      active_db_path: "",
      sync_running: false,
      phone_sync_running: false,
      inline_video_supported: true,
      inline_video_reason: null,
      voice_call_supported: true,
      voice_call_reason: null,
    });

    dispatchCoreEvent({
      type: "ThreadsUpdated",
      payload: {
        threads: [makeThread("u_old", "Older", 150)],
      },
    });
    expect(useChatStore.getState().threads.find((t) => t.id === "u_old")?.presentation.pinned).toBe(
      true,
    );
    expect(useChatStore.getState().threads.map((t) => t.id)).toEqual(["u_old", "u_new"]);

    dispatchCoreEvent({
      type: "SettingsUpdated",
      payload: {
        settings: {
          ...settings,
          pinned_threads: [],
        },
      },
    });
    expect(useChatStore.getState().threads.find((t) => t.id === "u_old")?.presentation.pinned).toBe(
      false,
    );
    expect(useChatStore.getState().threads.map((t) => t.id)).toEqual(["u_new", "u_old"]);
  });

  it("hydrates and updates contactAliases on bootstrapStores and ContactAliasesSynced", () => {
    bootstrapStores({
      app_version: "0.4.0",
      dev_mode: false,
      logged_in: true,
      uin: "100",
      display_name: "Me",
      avatar: null,
      threads: [],
      contact_aliases: { "1001": "Anh Minh" },
      conversation_labels: { labels: [], version: 0 },
      quick_messages: { items: [], version: 0, cursor: 0 },
      settings: makeSettings(),
      saved_accounts: [],
      popular_stickers: [],
      onion_stickers: [],
      pinned_packs: [],
      app_logo_data_url: "",
      active_db_path: "",
      sync_running: false,
      phone_sync_running: false,
      inline_video_supported: true,
      inline_video_reason: null,
      voice_call_supported: true,
      voice_call_reason: null,
    });
    expect(useContactsStore.getState().contactAliases).toEqual({ "1001": "Anh Minh" });

    dispatchCoreEvent({
      type: "ContactAliasesSynced",
      payload: { aliases: { "1001": "Minh Dev", "1002": "Em Lan" } },
    });
    expect(useContactsStore.getState().contactAliases).toEqual({
      "1001": "Minh Dev",
      "1002": "Em Lan",
    });
  });

  it("clears and re-hydrates contactAliases on LoggedOut, LoginSuccess switch, and AccountSwitched", () => {
    dispatchCoreEvent({
      type: "ContactAliasesSynced",
      payload: { aliases: { "1001": "Old Alias" } },
    });
    expect(useContactsStore.getState().contactAliases).toEqual({ "1001": "Old Alias" });

    dispatchCoreEvent({
      type: "AccountSwitched",
      payload: {
        uin: "200",
        name: "Account 2",
        avatar: null,
        threads: [],
        contact_aliases: { "2001": "New Account Alias" },
      },
    });
    expect(useContactsStore.getState().contactAliases).toEqual({ "2001": "New Account Alias" });

    dispatchCoreEvent({ type: "LoggedOut" });
    expect(useContactsStore.getState().contactAliases).toEqual({});
  });

  it("syncs markThreadReadLocal and sendSeen when ThreadsUpdated delivers unread items for the active thread", () => {
    const readCalls: string[] = [];
    const seenCalls: { threadId: string; isGroup: boolean; lastMsgId: string }[] = [];
    setIpcClient({
      ...getIpcClient(),
      markThreadReadLocal: (threadId) => {
        readCalls.push(threadId);
        return Promise.resolve();
      },
      sendSeen: (threadId, isGroup, lastMsgId) => {
        seenCalls.push({ threadId, isGroup, lastMsgId });
        return Promise.resolve();
      },
    });

    try {
      useAuthStore.getState().setLoggedIn({ uin: "100", displayName: "Me", avatar: null });
      useChatStore.getState().setThreads([makeThread("t_active", "Active", 1000)]);
      useChatStore.getState().selectThread("t_active");

      const incoming = makeThread("t_active", "Active", 1000);
      incoming.messages = [
        {
          id: "101",
          sender: "Peer",
          text: "hi",
          time: "09:40",
          is_outgoing: false,
          ts: 1000,
          kind: "text",
          wire_ref: { fields: {} },
          unread_policy: { params_ext_present: false },
          delivery: "Unknown",
          reactions: [],
          reaction_summaries: [],
          reaction_snapshot: false,
          reaction_authoritative_snapshot: false,
          reaction_snapshot_provenance: {},
          reaction_versions: {},
          client_message_id: "",
          is_pinned: false,
          is_starred: false,
          is_recalled: false,
        },
      ];
      incoming.unread = {
        last_seen_id: "100",
        unread_ids: ["101"],
        mention_ids: [],
        muted: false,
        muted_until: null,
        marked_unread: false,
        last_seen_react_id: null,
        unread_reaction: null,
      };
      dispatchCoreEvent({ type: "ThreadsUpdated", payload: { threads: [incoming] } });
      expect(readCalls).toEqual(["t_active"]);
      expect(seenCalls).toEqual([{ threadId: "t_active", isGroup: false, lastMsgId: "101" }]);
    } finally {
      resetIpcClient();
    }
  });

  it("handles StickerImageReady with asset-protocol cache busting and ignores empty paths", () => {
    const globalWithTauri = globalThis as { window?: { __TAURI_INTERNALS__?: unknown } };
    const prevWindow = globalWithTauri.window;
    globalWithTauri.window = {
      __TAURI_INTERNALS__: {
        convertFileSrc: (filePath: string, protocol = "asset") =>
          `${protocol}://localhost/${encodeURIComponent(filePath)}`,
      },
    };
    try {
      useMediaCacheStore.getState().resetMediaCache();

      // Empty or whitespace-only paths must not poison mediaCache with "".
      dispatchCoreEvent({
        type: "StickerImageReady",
        payload: { key: "ava_empty", path: "   " },
      });
      expect(useMediaCacheStore.getState().mediaCache.ava_empty).toBeUndefined();

      dispatchCoreEvent({
        type: "StickerImageReady",
        payload: { key: "ava_42", path: "/tmp/stickers_cache/v2/ava_42.png" },
      });
      const first = useMediaCacheStore.getState().mediaCache.ava_42;
      expect(first).toMatch(
        /^asset:\/\/localhost\/%2Ftmp%2Fstickers_cache%2Fv2%2Fava_42\.png\?v=\d+$/,
      );

      // Re-emitting the same path produces a distinct revision URL to bust WebView cache.
      dispatchCoreEvent({
        type: "StickerImageReady",
        payload: { key: "ava_42", path: "/tmp/stickers_cache/v2/ava_42.png" },
      });
      const second = useMediaCacheStore.getState().mediaCache.ava_42;
      expect(second).toBeDefined();
      expect(second).not.toBe(first);
    } finally {
      if (prevWindow === undefined) {
        delete globalWithTauri.window;
      } else {
        globalWithTauri.window = prevWindow;
      }
    }
  });

  it("preserves asset protocol URLs in normalizeAvatarUrl without upgrading scheme", () => {
    expect(normalizeAvatarUrl("http://asset.localhost/ava_1.png")).toBe(
      "http://asset.localhost/ava_1.png",
    );
    expect(normalizeAvatarUrl("asset://localhost/ava_1.png")).toBe("asset://localhost/ava_1.png");
  });

  it("tracks local cursor pagination state on ThreadHistoryPageLoaded and resets on session reset", () => {
    useChatStore.getState().resetChatSession();
    dispatchCoreEvent({
      type: "ThreadHistoryPageLoaded",
      payload: {
        thread_id: "thread-page-1",
        has_more_local: true,
        next_before_ts: 1700000123000,
        next_before_msg_id: "msg-0099",
      },
    });
    expect(useChatStore.getState().localHistoryPageByThread["thread-page-1"]).toEqual({
      hasMore: true,
      beforeTs: 1700000123000,
      beforeMsgId: "msg-0099",
    });

    dispatchCoreEvent({
      type: "ThreadHistoryPageLoaded",
      payload: {
        thread_id: "thread-page-1",
        has_more_local: false,
        next_before_ts: null,
        next_before_msg_id: null,
      },
    });
    expect(useChatStore.getState().localHistoryPageByThread["thread-page-1"]).toEqual({
      hasMore: false,
      beforeTs: null,
      beforeMsgId: null,
    });

    useChatStore.getState().resetChatSession();
    expect(useChatStore.getState().localHistoryPageByThread).toEqual({});
  });

  it("ignores stale ThreadHistoryPageLoaded and HistoryReachedStart for non-active threads", () => {
    useChatStore.getState().resetChatSession();
    useChatStore
      .getState()
      .setThreads([makeThread("t-active", "Active", 1), makeThread("t-stale", "Stale", 1)]);
    useChatStore.getState().selectThread("t-active");

    dispatchCoreEvent({
      type: "ThreadHistoryPageLoaded",
      payload: {
        thread_id: "t-stale",
        has_more_local: true,
        next_before_ts: 100,
        next_before_msg_id: "m1",
      },
    });
    dispatchCoreEvent({
      type: "HistoryReachedStart",
      payload: { thread_id: "t-stale" },
    });

    expect(useChatStore.getState().localHistoryPageByThread["t-stale"]).toBeUndefined();
    expect(useChatStore.getState().historyReachedStart["t-stale"]).toBeUndefined();
  });

  it("clears friendRequests, UI modals/viewer/search, and chat session filters on LoggedOut", () => {
    useContactsStore.getState().setFriendRequests([
      {
        user_id: "u-req",
        display_name: "Requester",
        zalo_name: "Requester",
        avatar: "",
        message: "Xin chào",
        created_at: 1700000000,
        recomm_type: 2,
      },
    ]);
    useContactsStore.getState().setContactsSubTab("friend_requests");
    useChatStore.getState().setSearchQuery("secret");
    useChatStore.getState().setThreadFilter("groups");
    useChatStore.getState().setInfoDrawerOpen(true);
    useUIStore.getState().setImageViewerState({
      texKey: "k1",
      fullUrl: "asset://private.png",
      title: "Private",
      sender: "Alice",
      time: "10:00",
    });
    useUIStore.getState().setInChatSearchOpen(true);
    useUIStore.getState().setInChatSearchQuery("private query");
    useUIStore.getState().setPhoneSyncOpen(true);
    useUIStore.getState().setWipeConfirmOpen(true);

    dispatchCoreEvent({ type: "LoggedOut" });

    expect(useContactsStore.getState().friendRequests).toEqual([]);
    expect(useContactsStore.getState().contactsSubTab).toBe("friends");
    expect(useChatStore.getState().searchQuery).toBe("");
    expect(useChatStore.getState().threadFilter).toBe("all");
    expect(useChatStore.getState().infoDrawerOpen).toBe(false);
    expect(useUIStore.getState().imageViewerState).toBeNull();
    expect(useUIStore.getState().inChatSearchOpen).toBe(false);
    expect(useUIStore.getState().inChatSearchQuery).toBe("");
    expect(useUIStore.getState().phoneSyncOpen).toBe(false);
    expect(useUIStore.getState().wipeConfirmOpen).toBe(false);
  });

  it("resets auth and all stores on AppDataReset", () => {
    useAuthStore.getState().setLoggedIn({ uin: "u_1", displayName: "Alice", avatar: null });
    useUIStore.getState().setWipeConfirmOpen(true, "all");
    useChatStore.getState().setThreads([]);

    dispatchCoreEvent({ type: "AppDataReset" });

    expect(useAuthStore.getState().loggedIn).toBe(false);
    expect(useAuthStore.getState().uin).toBe("");
    expect(useUIStore.getState().wipeConfirmOpen).toBe(false);
    expect(useUIStore.getState().wipeConfirmMode).toBe("messages");
    expect(useUIStore.getState().statusMessage).toBe("Đã đặt lại toàn bộ dữ liệu ứng dụng");
  });

  it("hydrates and updates conversationLabels on bootstrapStores and ConversationLabelsSynced (#296)", () => {
    bootstrapStores({
      app_version: "0.1.0",
      dev_mode: false,
      logged_in: true,
      uin: "u_1",
      display_name: "Minh",
      avatar: null,
      threads: [],
      contact_aliases: {},
      conversation_labels: {
        version: 5,
        labels: [
          { id: 1, text: "Công việc", emoji: "", color: "#2563eb", conversations: ["1001"] },
        ],
      },
      quick_messages: { items: [], version: 0, cursor: 0 },
      settings: makeSettings(),
      saved_accounts: [],
      popular_stickers: [],
      onion_stickers: [],
      pinned_packs: [],
      app_logo_data_url: "",
      active_db_path: "/tmp/test.db",
      sync_running: false,
      phone_sync_running: false,
      inline_video_supported: true,
      inline_video_reason: null,
      voice_call_supported: true,
      voice_call_reason: null,
    });

    expect(useChatStore.getState().conversationLabels).toHaveLength(1);
    expect(useChatStore.getState().conversationLabelsVersion).toBe(5);
    useChatStore.getState().setSelectedLabelId(1);

    dispatchCoreEvent({
      type: "ConversationLabelsSynced",
      payload: {
        snapshot: {
          version: 6,
          labels: [],
        },
      },
    });
    expect(useChatStore.getState().conversationLabels).toHaveLength(0);
    expect(useChatStore.getState().conversationLabelsVersion).toBe(6);
    expect(useChatStore.getState().selectedLabelId).toBeNull();

    dispatchCoreEvent({
      type: "ConversationLabelsSynced",
      payload: {
        snapshot: {
          version: 7,
          labels: [
            { id: 2, text: "Gia đình", emoji: "", color: "#16a34a", conversations: ["1002"] },
          ],
        },
      },
    });
    useChatStore.getState().setSelectedLabelId(2);
    dispatchCoreEvent({ type: "LoggedOut" });
    expect(useChatStore.getState().conversationLabels).toHaveLength(0);
    expect(useChatStore.getState().conversationLabelsVersion).toBe(0);
    expect(useChatStore.getState().selectedLabelId).toBeNull();
  });

  it("routes StickerDetailLoaded and StickerPackItemsLoaded into stickerDetails cache (#254)", () => {
    dispatchCoreEvent({
      type: "StickerDetailLoaded",
      payload: {
        item: {
          sticker_id: 101001,
          cate_id: 12815,
          sticker_type: 7,
          label: "Bé Hai #1",
          sprite_url: "https://stc-stick.zdn.vn/sprites/101001.png",
          total_frames: 10,
          duration_ms: 80,
          fkey: 0,
          ext: 1,
        },
      },
    });
    expect(usePickerCatalogStore.getState().stickerDetails[101001]?.total_frames).toBe(10);

    dispatchCoreEvent({
      type: "StickerPackItemsLoaded",
      payload: {
        cate_id: 12815,
        name: "Bé Hai",
        items: [
          {
            sticker_id: 101002,
            cate_id: 12815,
            sticker_type: 7,
            label: "Bé Hai #2",
            sprite_url: "https://stc-stick.zdn.vn/sprites/101002.png",
            total_frames: 8,
            duration_ms: 100,
            fkey: 0,
            ext: 1,
          },
        ],
      },
    });
    expect(usePickerCatalogStore.getState().stickerDetails[101002]?.sprite_url).toBe(
      "https://stc-stick.zdn.vn/sprites/101002.png",
    );

    expect(usePickerCatalogStore.getState().beginStickerDetailFetch(101003)).toBe(true);
    expect(usePickerCatalogStore.getState().beginStickerDetailFetch(101003)).toBe(false);
    dispatchCoreEvent({ type: "StickerDetailFailed", payload: { sticker_id: 101003 } });
    expect(usePickerCatalogStore.getState().beginStickerDetailFetch(101003)).toBe(true);

    dispatchCoreEvent({ type: "LoggedOut" });
    expect(usePickerCatalogStore.getState().stickerDetails[101001]).toBeUndefined();
    expect(usePickerCatalogStore.getState().stickerDetailInFlight[101003]).toBeUndefined();
  });

  it("preserves server-only MuteEventsReceived with null settings_until across unrelated SettingsUpdated", () => {
    const settings = makeSettings();
    bootstrapStores({
      app_version: "0.4.1",
      dev_mode: false,
      logged_in: true,
      uin: "100",
      display_name: "Me",
      avatar: null,
      contact_aliases: {},
      conversation_labels: { labels: [], version: 0 },
      quick_messages: { items: [], version: 0, cursor: 0 },
      threads: [makeThread("t_mute", "Muted Peer", 1000)],
      settings,
      saved_accounts: [],
      popular_stickers: [],
      onion_stickers: [],
      pinned_packs: [],
      app_logo_data_url: "",
      active_db_path: "",
      sync_running: false,
      phone_sync_running: false,
      inline_video_supported: true,
      inline_video_reason: null,
      voice_call_supported: true,
      voice_call_reason: null,
    });

    dispatchCoreEvent({
      type: "MuteEventsReceived",
      payload: {
        events: [
          {
            thread_id: "t_mute",
            is_group: false,
            muted: true,
            muted_until: null,
            settings_until: null,
          },
        ],
      },
    });
    expect(useChatStore.getState().threadsById.t_mute?.presentation.muted).toBe(true);

    dispatchCoreEvent({
      type: "SettingsUpdated",
      payload: {
        settings: {
          ...settings,
          theme_mode: "light",
        },
      },
    });
    expect(useChatStore.getState().threadsById.t_mute?.presentation.muted).toBe(true);
    useChatStore.getState().resetChatSession();
  });
});

it("MessageRecalled preserves original text and updates preview when preserve_recalled_messages is enabled", () => {
  const settings = { ...makeSettings(), preserve_recalled_messages: true };
  useChatStore.getState().applyThreadSettings(settings);
  useChatStore.getState().setThreads([
    makeThread("t-preserve", "Alice", 1000, [
      {
        id: "m-keep",
        kind: "text",
        sender: "Me",
        text: "Noi dung giu lai",
        time: "10:00",
        is_outgoing: true,
        ts: 1000,
      },
    ]),
  ]);

  dispatchCoreEvent({
    type: "MessageRecalled",
    payload: { thread_id: "t-preserve", msg_id: "m-keep", ts: 1000 },
  });

  const t = useChatStore.getState().threads.find((x) => x.id === "t-preserve");
  expect(t?.messages[0]?.is_recalled).toBe(true);
  expect(t?.messages[0]?.text).toBe("Noi dung giu lai");
  expect(t?.preview).toBe("[Đã thu hồi] Noi dung giu lai");
  useChatStore.getState().resetChatSession();
});
