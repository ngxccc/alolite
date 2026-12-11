import { afterEach, describe, expect, it } from "bun:test";
import type { AppSettings, ChatMessage, Thread } from "@/shared/types/ipc.generated";
import { dispatchCoreEvent, useAuthStore, useChatStore, useSettingsStore } from "@/stores";
import { hasActiveTypingTimer } from "@/stores/use-chat-store";

function makeSettings(overrides: Partial<AppSettings> = {}): AppSettings {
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
    multi_profile_name: "acc1",
    font_size: "medium",
    info_drawer_open: false,
    archived_chat_status: false,
    display_on_recommend_friend: true,
    show_stranger_msg_directly: true,
    preserve_recalled_messages: false,
    ...overrides,
  };
}

function makeMessage(id: string, senderId: string, isOutgoing: boolean): ChatMessage {
  return {
    id,
    sender: isOutgoing ? "Me" : senderId,
    sender_id: senderId,
    text: "hello",
    time: "12:00",
    ts: 1700000000,
    is_outgoing: isOutgoing,
  };
}

function makeThread(id: string, isGroup: boolean, messages: ChatMessage[] = []): Thread {
  return {
    id,
    name: id,
    preview: messages[messages.length - 1]?.text ?? "",
    time: "12:00",
    avatar: null,
    phone: null,
    is_group: isGroup,
    messages,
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
      last_message_ts: 1700000000,
      last_message_id: messages[messages.length - 1]?.id ?? "",
      last_sender: id,
      last_sender_id: id,
      last_outgoing: false,
      pinned: false,
      muted: false,
      hidden: false,
      archived: false,
    },
  };
}

afterEach(() => {
  useChatStore.getState().resetChatSession();
  useAuthStore.setState({ loggedIn: false, uin: "", displayName: "" });
  useSettingsStore.getState().setSettings(makeSettings());
});

describe("useChatStore & core-event-router typing lifecycle (#335)", () => {
  it("QC-1: routes incoming typing events and auto-expires unselected sidebar threads via store timer", async () => {
    useAuthStore.setState({ loggedIn: true, uin: "9999", displayName: "Me" });
    useSettingsStore.getState().setSettings(makeSettings({ show_typing_indicator: true }));
    useChatStore.getState().setThreads([makeThread("t1", false), makeThread("t2", false)]);
    useChatStore.getState().selectThread("t1");

    useChatStore.getState().setTypingStatus("t2", "u2", true, Date.now(), 40);
    expect(useChatStore.getState().typingByThread.t2?.length).toBe(1);
    expect(hasActiveTypingTimer()).toBe(true);

    await Bun.sleep(90);
    expect(useChatStore.getState().typingByThread.t2).toBeUndefined();
    expect(hasActiveTypingTimer()).toBe(false);
  });

  it("QC-1: clears typing on incoming peer message but preserves typing on outgoing echoes or reaction-only updates", () => {
    const existingMsg = makeMessage("m0", "u1", false);
    useChatStore.getState().setThreads([makeThread("u1", false, [existingMsg])]);
    useChatStore.getState().setTypingStatus("u1", "u1", true, Date.now(), 5000);

    const outgoingEcho = makeMessage("m1", "9999", true);
    useChatStore
      .getState()
      .mergeThreadsUpdate([makeThread("u1", false, [existingMsg, outgoingEcho])]);
    expect(useChatStore.getState().typingByThread.u1?.length).toBe(1);

    useChatStore
      .getState()
      .mergeThreadsUpdate([makeThread("u1", false, [existingMsg, outgoingEcho])]);
    expect(useChatStore.getState().typingByThread.u1?.length).toBe(1);

    const peerMsg = makeMessage("m2", "u1", false);
    useChatStore
      .getState()
      .mergeThreadsUpdate([makeThread("u1", false, [existingMsg, outgoingEcho, peerMsg])]);
    expect(useChatStore.getState().typingByThread.u1).toBeUndefined();
    expect(hasActiveTypingTimer()).toBe(false);
  });

  it("QC-2: clears only the group member who sent a new message while keeping other typers", () => {
    useChatStore.getState().setThreads([makeThread("g100", true)]);
    const now = Date.now();
    useChatStore.getState().setTypingStatus("g100", "u1", true, now, 5000);
    useChatStore.getState().setTypingStatus("g100", "u2", true, now, 5000);

    const msgFromU1 = makeMessage("gm1", "u1", false);
    useChatStore.getState().mergeThreadsUpdate([makeThread("g100", true, [msgFromU1])]);

    const remaining = useChatStore.getState().typingByThread.g100 ?? [];
    expect(remaining.map((e) => e.senderId)).toEqual(["u2"]);
  });

  it("QC-3: respects logged-out and show_typing_indicator guards in core-event-router", () => {
    useSettingsStore.getState().setSettings(makeSettings({ show_typing_indicator: true }));
    useAuthStore.setState({ loggedIn: false, uin: "", displayName: "" });

    dispatchCoreEvent({
      type: "TypingStatusReceived",
      payload: { thread_id: "u1", sender_id: "u1", is_group: false, is_typing: true },
    });
    expect(useChatStore.getState().typingByThread.u1).toBeUndefined();

    useAuthStore.setState({ loggedIn: true, uin: "9999", displayName: "Me" });
    dispatchCoreEvent({
      type: "TypingStatusReceived",
      payload: { thread_id: "u1", sender_id: "u1", is_group: false, is_typing: true },
    });
    expect(useChatStore.getState().typingByThread.u1?.length).toBe(1);

    dispatchCoreEvent({
      type: "SettingsUpdated",
      payload: { settings: makeSettings({ show_typing_indicator: false }) },
    });
    expect(useChatStore.getState().typingByThread).toEqual({});
    expect(hasActiveTypingTimer()).toBe(false);

    dispatchCoreEvent({
      type: "TypingStatusReceived",
      payload: { thread_id: "u1", sender_id: "u1", is_group: false, is_typing: true },
    });
    expect(useChatStore.getState().typingByThread.u1).toBeUndefined();
  });

  it("QC-4: clears all typing state and timers on thread switch, bootstrap, and account switch", () => {
    useAuthStore.setState({ loggedIn: true, uin: "9999", displayName: "Me" });
    useSettingsStore.getState().setSettings(makeSettings({ show_typing_indicator: true }));
    useChatStore.getState().setThreads([makeThread("t1", false), makeThread("t2", false)]);

    useChatStore.getState().setTypingStatus("t1", "u1", true, Date.now(), 5000);
    expect(hasActiveTypingTimer()).toBe(true);

    useChatStore.getState().selectThread("t2");
    expect(useChatStore.getState().typingByThread).toEqual({});
    expect(hasActiveTypingTimer()).toBe(false);

    useChatStore.getState().setTypingStatus("t2", "u2", true, Date.now(), 5000);
    expect(hasActiveTypingTimer()).toBe(true);

    useChatStore.getState().hydrateBootstrap({
      threads: [makeThread("t2", false)],
      infoDrawerOpen: false,
      pinnedPacks: [],
      isSyncing: false,
      phoneSyncRunning: false,
    });
    expect(useChatStore.getState().typingByThread).toEqual({});
    expect(hasActiveTypingTimer()).toBe(false);

    useChatStore.getState().setTypingStatus("t2", "u2", true, Date.now(), 5000);
    dispatchCoreEvent({ type: "LoggedOut" });
    expect(useChatStore.getState().typingByThread).toEqual({});
    expect(hasActiveTypingTimer()).toBe(false);
  });

  it("routes MessageSent and MessageDeliveryUpdated monotonically across Sent, Delivered, Read, and ThreadsUpdated", () => {
    useAuthStore.setState({ loggedIn: true, uin: "9999", displayName: "Me" });
    useChatStore.getState().setThreads([makeThread("u1", false)]);

    dispatchCoreEvent({
      type: "MessageSent",
      payload: {
        client_message_id: "c1",
        thread_id: "u1",
        text: "first",
        msg_id: "100",
      },
    });
    dispatchCoreEvent({
      type: "MessageSent",
      payload: {
        client_message_id: "c2",
        thread_id: "u1",
        text: "second",
        msg_id: "200",
      },
    });
    expect(useChatStore.getState().threadsById.u1?.messages.map((m) => m.delivery)).toEqual([
      "ServerAccepted",
      "ServerAccepted",
    ]);

    dispatchCoreEvent({
      type: "MessageDeliveryUpdated",
      payload: {
        thread_id: "u1",
        msg_id: "200",
        delivery: "Delivered",
        seen_uids: [],
        delivered_uids: ["u1"],
      },
    });
    expect(useChatStore.getState().threadsById.u1?.messages.map((m) => m.delivery)).toEqual([
      "Delivered",
      "Delivered",
    ]);

    dispatchCoreEvent({
      type: "MessageDeliveryUpdated",
      payload: {
        thread_id: "u1",
        msg_id: "100",
        delivery: "Read",
        seen_uids: ["u1"],
        delivered_uids: [],
      },
    });
    expect(useChatStore.getState().threadsById.u1?.messages.map((m) => m.delivery)).toEqual([
      "Read",
      "Delivered",
    ]);
    expect(useChatStore.getState().seenByThread.u1).toEqual({ msgId: "100", uids: ["u1"] });

    useChatStore
      .getState()
      .mergeThreadsUpdate([makeThread("u1", false, [makeMessage("100", "9999", true)])]);
    expect(useChatStore.getState().threadsById.u1?.messages[0]?.delivery).toBe("Read");
  });

  it("accumulates group seen_uids on the latest read message", () => {
    useAuthStore.setState({ loggedIn: true, uin: "9999", displayName: "Me" });
    useChatStore
      .getState()
      .setThreads([makeThread("g777", true, [makeMessage("500", "9999", true)])]);
    dispatchCoreEvent({
      type: "MessageDeliveryUpdated",
      payload: {
        thread_id: "g777",
        msg_id: "500",
        delivery: "Read",
        seen_uids: ["3001"],
        delivered_uids: [],
      },
    });
    dispatchCoreEvent({
      type: "MessageDeliveryUpdated",
      payload: {
        thread_id: "g777",
        msg_id: "500",
        delivery: "Read",
        seen_uids: ["3002", "3001"],
        delivered_uids: [],
      },
    });
    expect(useChatStore.getState().seenByThread.g777).toEqual({
      msgId: "500",
      uids: ["3001", "3002"],
    });
    expect(useChatStore.getState().memberDeliveryByThread.g777).toEqual({
      "3001": { seenMsgId: "500", deliveredMsgId: "500" },
      "3002": { seenMsgId: "500", deliveredMsgId: "500" },
    });
  });
});
