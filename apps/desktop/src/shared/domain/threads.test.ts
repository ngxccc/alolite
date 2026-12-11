import { describe, expect, it } from "bun:test";
import type { AppSettings, Thread } from "@/shared/types/ipc.generated";
import {
  GROUP_ADMIN_DELETE_WINDOW_MS,
  canAdminDeleteMessage,
  deleteMessageFromThread,
  resolveLastValidClientMessageId,
  countUnreadByInboxTab,
  filterVisibleThreads,
  isThreadArchived,
  isCloudThread,
  isThreadHidden,
  isThreadMuted,
  mergeThreadInto,
  projectThreadsWithSettings,
  reconcileSentMessage,
  resolveNewestSeenMessageId,
  resolveThreadMuteState,
  buildThreadLabelMap,
  getLabelBadgeForeground,
  resolveLabelThreadIds,
  sortThreads,
  trimThreadMessagesToBudget,
} from "./threads";

const baseSettings: AppSettings = {
  show_all_contacts: false,
  language: "Tiếng Việt",
  autostart_on_boot: true,
  minimize_to_tray: true,
  unload_webview_in_tray: false,
  remember_login: true,
  download_dir: "/tmp",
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
  pinned_threads: ["b"],
  muted_threads: { b: -1, c: 100 },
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

function thread(id: string, ts: number): Thread {
  return {
    id,
    name: id,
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
      last_message_ts: ts,
      last_message_id: "",
      last_sender: "",
      last_sender_id: "",
      last_outgoing: false,
      pinned: false,
      muted: false,
      hidden: false,
      archived: false,
    },
  };
}

describe("threads domain utils", () => {
  it("orders pinned threads above newer unpinned threads", () => {
    const sorted = sortThreads([thread("a", 5000), thread("b", 1000)], baseSettings);
    expect(sorted.map((t) => t.id)).toEqual(["b", "a"]);
  });

  it("checks mute timestamps against current unix time", () => {
    expect(isThreadMuted(thread("b", 1), baseSettings, 200)).toBe(true);
    expect(isThreadMuted(thread("c", 1), baseSettings, 200)).toBe(false);
  });

  it("merges and deduplicates messages across sync updates", () => {
    const t1: Thread = {
      ...thread("a", 1000),
      messages: [
        {
          id: "out_1",
          client_message_id: "1",
          sender: "Tôi",
          text: "Hi",
          time: "10:00",
          is_outgoing: true,
          ts: 1000,
        },
      ],
    };
    const reconciled = reconcileSentMessage(t1, {
      id: "srv_1",
      client_message_id: "1",
      sender: "Tôi",
      text: "Hi",
      time: "10:00",
      is_outgoing: true,
      ts: 1005,
    });
    expect(reconciled.messages).toHaveLength(1);
    expect(reconciled.messages[0]?.id).toBe("srv_1");
    const merged = mergeThreadInto(reconciled, {
      ...thread("a", 2000),
      messages: [
        {
          id: "srv_2",
          sender: "A",
          text: "Yo",
          time: "10:01",
          is_outgoing: false,
          ts: 2000,
        },
      ],
    });
    expect(merged.messages.map((m) => m.id)).toEqual(["srv_1", "srv_2"]);
  });

  it("merges realtime thread updates when mention_ids is omitted in serialized UnreadState", () => {
    const existing = {
      ...thread("a", 1000),
      unread: {
        last_seen_id: "srv_1",
        unread_ids: [],
        muted: false,
        marked_unread: false,
        last_seen_react_id: null,
        unread_reaction: null,
      },
      messages: [
        {
          id: "srv_1",
          sender: "Alice",
          text: "First",
          time: "10:00",
          is_outgoing: false,
          ts: 1000,
        },
      ],
    } as unknown as Thread;

    const incoming = {
      ...thread("a", 2000),
      unread: {
        last_seen_id: null,
        unread_ids: [],
        muted: false,
        marked_unread: false,
        last_seen_react_id: null,
        unread_reaction: null,
      },
      messages: [
        {
          id: "srv_2",
          sender: "Alice",
          text: "Realtime!",
          time: "10:01",
          is_outgoing: false,
          ts: 2000,
        },
      ],
    } as unknown as Thread;

    const merged = mergeThreadInto(existing, incoming);
    expect(merged.messages.map((m) => m.id)).toEqual(["srv_1", "srv_2"]);
    expect(merged.unread.mention_ids).toEqual([]);
    expect(merged.unread.muted_until).toBeNull();
  });

  it("keeps newest photo preview, time, and outgoing presentation when an older batch arrives", () => {
    const existing: Thread = {
      ...thread("grp-1", 1796139231165),
      is_group: true,
      preview: "[Hình ảnh]",
      time: "22:33",
      messages: [
        {
          id: "8551018856434",
          sender: "Tôi",
          text: "[Hình ảnh]",
          time: "22:33",
          is_outgoing: true,
          ts: 1796139231165,
          link_src: "Hình ảnh Zalo",
        },
      ],
      presentation: {
        ...thread("grp-1", 1796139231165).presentation,
        last_message_id: "8551018856434",
        last_sender: "Tôi",
        last_outgoing: true,
      },
    };

    const olderBatch: Thread = {
      ...thread("grp-1", 0),
      is_group: true,
      preview: "@User tin cu",
      time: "23:24",
      messages: [
        {
          id: "8504410877945",
          sender: "User",
          text: "@User tin cu",
          time: "23:24",
          is_outgoing: false,
          ts: 1795019063228,
        },
      ],
    };

    const merged = mergeThreadInto(existing, olderBatch);
    expect(merged.preview).toBe("[Hình ảnh]");
    expect(merged.time).toBe("22:33");
    expect(merged.presentation.last_outgoing).toBe(true);
    expect(merged.presentation.last_message_ts).toBe(1796139231165);
    expect(merged.messages.at(-1)?.id).toBe("8551018856434");
  });

  it("updates preview, time, and presentation when a newer message arrives", () => {
    const existing: Thread = {
      ...thread("grp-1", 1796139231165),
      is_group: true,
      preview: "[Hình ảnh]",
      time: "22:33",
      messages: [
        {
          id: "8551018856434",
          sender: "Tôi",
          text: "[Hình ảnh]",
          time: "22:33",
          is_outgoing: true,
          ts: 1796139231165,
        },
      ],
      presentation: {
        ...thread("grp-1", 1796139231165).presentation,
        last_message_id: "8551018856434",
        last_sender: "Tôi",
        last_outgoing: true,
      },
    };

    const newerBatch: Thread = {
      ...thread("grp-1", 0),
      is_group: true,
      preview: "Tin moi nhat",
      time: "22:35",
      messages: [
        {
          id: "8551029999999",
          sender: "Alice",
          text: "Tin moi nhat",
          time: "22:35",
          is_outgoing: false,
          ts: 1796139351000,
        },
      ],
    };

    const merged = mergeThreadInto(existing, newerBatch);
    expect(merged.preview).toBe("Tin moi nhat");
    expect(merged.time).toBe("22:35");
    expect(merged.presentation.last_message_ts).toBe(1796139351000);
    expect(merged.presentation.last_sender).toBe("Alice");
    expect(merged.presentation.last_outgoing).toBe(false);
  });

  it("reflects server unpin in mergeThreadInto instead of staying stuck true", () => {
    const existing: Thread = {
      ...thread("u-100", 1000),
      presentation: {
        ...thread("u-100", 1000).presentation,
        pinned: true,
      },
    };
    const incomingUnpinned: Thread = {
      ...thread("u-100", 2000),
      presentation: {
        ...thread("u-100", 2000).presentation,
        pinned: false,
      },
    };

    const merged = mergeThreadInto(existing, incomingUnpinned);
    expect(merged.presentation.pinned).toBe(false);
  });

  it("updates resolved non-numeric sender when contact alias changes", () => {
    const existing: Thread = {
      ...thread("g_1", 1000),
      is_group: true,
      messages: [
        {
          id: "m1",
          sender: "Nguyen Van A",
          sender_id: "1001",
          text: "hello",
          time: "10:00",
          is_outgoing: false,
          ts: 1000,
        },
      ],
    };
    const incoming: Thread = {
      ...thread("g_1", 1000),
      is_group: true,
      messages: [
        {
          id: "m1",
          sender: "Anh Minh",
          sender_id: "1001",
          text: "hello",
          time: "10:00",
          is_outgoing: false,
          ts: 1000,
        },
      ],
    };
    const merged = mergeThreadInto(existing, incoming);
    expect(merged.messages[0]?.sender).toBe("Anh Minh");
  });

  it("preserves resolved reply_to_sender against numeric UID and updates last_sender on equal ts", () => {
    const existing: Thread = {
      ...thread("g_1", 1000),
      is_group: true,
      presentation: {
        ...thread("g_1", 1000).presentation,
        last_message_ts: 2000,
        last_sender: "Anh Minh",
        last_sender_id: "1001",
      },
      messages: [
        {
          id: "m1",
          sender: "Anh Minh",
          sender_id: "1001",
          reply_to_sender: "Em Lan",
          text: "hello",
          time: "10:00",
          is_outgoing: false,
          ts: 1000,
        },
      ],
    };
    const incoming: Thread = {
      ...thread("g_1", 1000),
      is_group: true,
      presentation: {
        ...thread("g_1", 1000).presentation,
        last_message_ts: 2000,
        last_sender: "Nguyen Van A",
        last_sender_id: "1001",
      },
      messages: [
        {
          id: "m1",
          sender: "Nguyen Van A",
          sender_id: "1001",
          reply_to_sender: "1002003",
          text: "hello",
          time: "10:00",
          is_outgoing: false,
          ts: 1000,
        },
      ],
    };
    const merged = mergeThreadInto(existing, incoming);
    expect(merged.messages[0]?.sender).toBe("Nguyen Van A");
    expect(merged.messages[0]?.reply_to_sender).toBe("Em Lan");
    expect(merged.presentation.last_sender).toBe("Nguyen Van A");
  });

  it("preserves reply_to_id and reply_to_text when incoming update has null or omitted quote fields", () => {
    const existing: Thread = {
      ...thread("g_1", 1000),
      is_group: true,
      messages: [
        {
          id: "m1",
          client_message_id: "c1",
          sender: "Tôi",
          reply_to_id: "q1",
          reply_to_sender: "Duy Lam",
          reply_to_text: "mà chưa thấy gì",
          text: "chắc tối mới tb",
          time: "16:39",
          is_outgoing: true,
          ts: 1000,
        },
      ],
    };
    const incoming: Thread = {
      ...thread("g_1", 1000),
      is_group: true,
      messages: [
        {
          id: "m1",
          client_message_id: "c1",
          sender: "Tôi",
          reply_to_id: null,
          reply_to_sender: null,
          reply_to_text: null,
          text: "chắc tối mới tb",
          time: "16:39",
          is_outgoing: true,
          ts: 1000,
        },
      ],
    };
    const merged = mergeThreadInto(existing, incoming);
    expect(merged.messages[0]?.reply_to_id).toBe("q1");
    expect(merged.messages[0]?.reply_to_sender).toBe("Duy Lam");
    expect(merged.messages[0]?.reply_to_text).toBe("mà chưa thấy gì");
  });

  it("resolves mute state for indefinite, active future, expired, and absent entries", () => {
    const prefs = { muted_threads: { indef: -1, active: 500, expired: 100 } };
    expect(resolveThreadMuteState("indef", prefs, 200)).toEqual({ muted: true, muted_until: null });
    expect(resolveThreadMuteState("active", prefs, 200)).toEqual({ muted: true, muted_until: 500 });
    expect(resolveThreadMuteState("expired", prefs, 200)).toEqual({
      muted: false,
      muted_until: null,
    });
    expect(resolveThreadMuteState("none", prefs, 200)).toEqual({ muted: false, muted_until: null });
  });

  it("projects thread flags and preserves object identity for unchanged threads", () => {
    const unchanged = thread("a", 5000);
    const toPin = thread("b", 1000);
    const toHide = thread("c", 2000);
    const prefs = {
      pinned_threads: ["b"],
      hidden_threads: ["c"],
      archived_threads: [],
      muted_threads: { c: -1 },
    };

    const projected = projectThreadsWithSettings([unchanged, toPin, toHide], prefs, 200);
    expect(projected.map((t) => t.id)).toEqual(["b", "a", "c"]);
    expect(projected[1]).toBe(unchanged);
    expect(projected[0]?.presentation.pinned).toBe(true);
    expect(projected[2]?.presentation.hidden).toBe(true);
    expect(projected[2]?.presentation.muted).toBe(true);
    expect(projected[2]?.unread.muted).toBe(true);
  });

  it("deletes target message purely and recomputes summary only when newest changes", () => {
    const older = {
      id: "m1",
      sender: "Alice",
      text: "Older",
      time: "09:00",
      is_outgoing: false,
      ts: 1000,
    };
    const newest = {
      id: "m2",
      sender: "Me",
      text: "Line1\nLine2",
      time: "09:05",
      is_outgoing: true,
      ts: 2000,
    };
    const base: Thread = {
      ...thread("t-1", 2000),
      preview: "Line1 Line2",
      time: "09:05",
      messages: [older, newest],
      presentation: {
        ...thread("t-1", 2000).presentation,
        last_message_id: "m2",
        last_message_ts: 2000,
        last_sender: "Me",
        last_outgoing: true,
      },
      unread: {
        ...thread("t-1", 2000).unread,
        unread_ids: ["m1", "m2"],
        mention_ids: ["m2"],
      },
    };

    const afterDeleteOld = deleteMessageFromThread(base, "m1", older.ts);
    expect(afterDeleteOld.messages.map((m) => m.id)).toEqual(["m2"]);
    expect(afterDeleteOld.preview).toBe("Line1 Line2");
    expect(afterDeleteOld.unread.unread_ids).toEqual(["m2"]);

    const afterDeleteNewest = deleteMessageFromThread(base, "m2", newest.ts);
    expect(afterDeleteNewest.messages.map((m) => m.id)).toEqual(["m1"]);
    expect(afterDeleteNewest.preview).toBe("Older");
    expect(afterDeleteNewest.time).toBe("09:00");
    expect(afterDeleteNewest.presentation.last_message_id).toBe("m1");
    expect(afterDeleteNewest.unread.mention_ids).toEqual([]);
  });

  it("detects Cloud threads, hidden status from settings or presentation, and newest numeric seen ID", () => {
    expect(isCloudThread({ name: "Cloud của tôi" })).toBe(true);
    expect(isCloudThread({ name: "Alice" })).toBe(false);

    const hiddenByPres = thread("h1", 1000);
    hiddenByPres.presentation.hidden = true;
    expect(isThreadHidden(hiddenByPres, { hidden_threads: [] })).toBe(true);
    expect(isThreadHidden(thread("h2", 1000), { hidden_threads: ["h2"] })).toBe(true);
    expect(isThreadHidden(thread("v1", 1000), { hidden_threads: [] })).toBe(false);

    const withMsgs: Thread = {
      ...thread("m1", 2000),
      messages: [
        { id: "100", sender: "A", text: "a", time: "10:00", is_outgoing: false, ts: 1000 },
        { id: "out_999", sender: "Me", text: "b", time: "10:01", is_outgoing: true, ts: 2000 },
      ],
    };
    expect(resolveNewestSeenMessageId(withMsgs)).toBe("100");
    expect(
      resolveNewestSeenMessageId({
        messages: [
          { id: "out_1", sender: "Me", text: "a", time: "10:00", is_outgoing: true, ts: 1000 },
        ],
      }),
    ).toBe("out_1");
    expect(resolveNewestSeenMessageId({ messages: [] })).toBe("");
  });

  it("filters visible threads by hidden flag, group/direct tab, unread state, and Vietnamese search", () => {
    const directUnread = {
      ...thread("d1", 3000),
      name: "Nguyễn Văn An",
      preview: "Chào buổi sáng",
      unread: { ...thread("d1", 3000).unread, unread_ids: ["501"] },
    };
    const groupRead = {
      ...thread("g1", 2000),
      name: "Nhóm Đồ Án",
      is_group: true,
      messages: [
        {
          id: "601",
          sender: "Lan",
          text: "Báo cáo tuần",
          time: "09:00",
          is_outgoing: false,
          ts: 2000,
        },
      ],
    };
    const hidden = thread("h1", 4000);
    hidden.presentation.hidden = true;
    const all = [hidden, directUnread, groupRead];

    expect(filterVisibleThreads(all, null, "all", false, "", false).map((t) => t.id)).toEqual([
      "d1",
      "g1",
    ]);
    expect(filterVisibleThreads(all, null, "all", false, "", true).map((t) => t.id)).toEqual([
      "h1",
    ]);
    expect(filterVisibleThreads(all, null, "direct", false, "", false).map((t) => t.id)).toEqual([
      "d1",
    ]);
    expect(filterVisibleThreads(all, null, "groups", false, "", false).map((t) => t.id)).toEqual([
      "g1",
    ]);
    expect(filterVisibleThreads(all, null, "all", true, "", false).map((t) => t.id)).toEqual([
      "d1",
    ]);
    expect(
      filterVisibleThreads(all, null, "all", false, "bao cao tuan", false).map((t) => t.id),
    ).toEqual(["g1"]);
  });
});

describe("threads hot-path equivalence", () => {
  it("reuses existing messages array when incoming update carries no messages", () => {
    const existing: Thread = {
      ...thread("t_keep", 2000),
      messages: [
        {
          id: "100",
          sender: "Lan",
          text: "Tin cũ",
          time: "09:00",
          is_outgoing: false,
          ts: 2000,
        },
      ],
    };
    const incoming: Thread = {
      ...thread("t_keep", 2000),
      name: "Lan (Updated)",
      messages: [],
    };
    const merged = mergeThreadInto(existing, incoming);
    expect(merged.messages).toBe(existing.messages);
    expect(merged.name).toBe("Lan (Updated)");
  });

  it("produces identical ordering for already-sorted and unsorted thread lists", () => {
    const a = thread("a", 5000);
    const b = thread("b", 4000);
    const c = thread("c", 3000);
    const settings = { pinned_threads: ["c"] };

    expect(sortThreads([c, a, b], settings).map((t) => t.id)).toEqual(["c", "a", "b"]);
    expect(sortThreads([b, a, c], settings).map((t) => t.id)).toEqual(["c", "a", "b"]);
  });

  it("evaluates group admin delete eligibility by creator/admin hierarchy and message state", () => {
    const groupThread: Thread = {
      ...thread("g555001", 2000),
      is_group: true,
      presentation: {
        ...thread("g555001", 2000).presentation,
        creator_id: "100",
        admin_ids: ["200", "201"],
      },
    };
    const now = 1_800_000_000_000;
    const recentTs = now - 60_000;
    const expiredTs = now - GROUP_ADMIN_DELETE_WINDOW_MS - 1;
    const memberMsg = {
      id: "9001",
      sender: "Member",
      sender_id: "300",
      text: "Hello",
      time: "09:00",
      is_outgoing: false,
      ts: recentTs,
    };
    const adminMsg = { ...memberMsg, id: "9002", sender_id: "201" };
    const creatorMsg = { ...memberMsg, id: "9003", sender_id: "100" };
    const recalledMsg = { ...memberMsg, id: "9004", kind: "recall" as const };
    const localMsg = { ...memberMsg, id: "out_999" };
    const expiredMsg = { ...memberMsg, id: "9005", ts: expiredTs };

    expect(canAdminDeleteMessage(groupThread, "100", memberMsg, now)).toBe(true);
    expect(canAdminDeleteMessage(groupThread, "100", adminMsg, now)).toBe(true);
    expect(canAdminDeleteMessage(groupThread, "200", memberMsg, now)).toBe(true);
    expect(canAdminDeleteMessage(groupThread, "200", adminMsg, now)).toBe(false);
    expect(canAdminDeleteMessage(groupThread, "200", creatorMsg, now)).toBe(false);
    expect(canAdminDeleteMessage(groupThread, "300", memberMsg, now)).toBe(false);
    expect(canAdminDeleteMessage(groupThread, "100", recalledMsg, now)).toBe(false);
    expect(canAdminDeleteMessage(groupThread, "100", localMsg, now)).toBe(false);
    expect(canAdminDeleteMessage(groupThread, "100", expiredMsg, now)).toBe(false);
    expect(canAdminDeleteMessage({ ...groupThread, is_group: false }, "100", memberMsg, now)).toBe(
      false,
    );
  });

  it("resolves the latest valid server client_message_id for conversation delete anchors", () => {
    const t: Thread = {
      ...thread("g555001", 3000),
      is_group: true,
      messages: [
        {
          id: "8001",
          client_message_id: "1796304718670",
          sender: "Alice",
          text: "Valid server message",
          time: "09:00",
          is_outgoing: false,
          ts: 1000,
        },
        {
          id: "out_1796304718999",
          client_message_id: "out_1796304718999",
          sender: "Me",
          text: "Pending local message",
          time: "09:01",
          is_outgoing: true,
          ts: 2000,
        },
      ],
    };

    expect(resolveLastValidClientMessageId(t)).toBe("1796304718670");
  });

  it("resolves and filters conversation labels across direct and group IDs (#296)", () => {
    const labels = [
      {
        id: 1,
        text: "Khách hàng",
        emoji: "💼",
        color: "#2563eb",
        conversations: ["u_1", "g_200"],
      },
    ];
    const t1 = thread("u_1", 1000);
    const t2 = thread("200", 900);
    const t3 = thread("g200", 850);
    const t4 = thread("u_3", 800);

    const lookupMap = buildThreadLabelMap(labels);
    expect(lookupMap.get("u_1")?.text).toBe("Khách hàng");
    expect(lookupMap.get("200")?.id).toBe(1);
    expect(lookupMap.get("g200")?.id).toBe(1);
    expect(lookupMap.get("group_200")?.id).toBe(1);
    expect(lookupMap.get("u_3")).toBeUndefined();

    const ids = resolveLabelThreadIds(labels, 1);
    const filtered = filterVisibleThreads([t1, t2, t3, t4], null, "all", false, "", false, ids);
    expect(filtered.map((t) => t.id)).toEqual(["u_1", "200", "g200"]);

    expect(getLabelBadgeForeground("#eab308")).toBe("#0f172a");
    expect(getLabelBadgeForeground("#2563eb")).toBe("#ffffff");
  });
});

describe("priority / other inbox tabs (archivedchat)", () => {
  it("filters priority vs other tabs when archived_chat_status is enabled and enforces hidden > archived", () => {
    const priorityThread: Thread = {
      ...thread("p1", 3000),
      name: "Khách VIP",
      unread: { ...thread("p1", 3000).unread, unread_ids: ["m1", "m2"] },
    };
    const otherThread: Thread = {
      ...thread("o1", 2500),
      name: "Báo cáo tuần",
      unread: { ...thread("o1", 2500).unread, unread_ids: ["m3"] },
    };
    const hiddenAndArchived: Thread = {
      ...thread("ha1", 2000),
      name: "Nhóm bí mật",
      unread: { ...thread("ha1", 2000).unread, unread_ids: ["m4"] },
    };
    const all = [priorityThread, otherThread, hiddenAndArchived];
    const enabledSettings = {
      ...baseSettings,
      archived_chat_status: true,
      archived_threads: ["o1", "ha1"],
      hidden_threads: ["ha1"],
    };

    expect(isThreadArchived(otherThread, enabledSettings)).toBe(true);
    expect(isThreadArchived(hiddenAndArchived, enabledSettings)).toBe(false);
    expect(isThreadArchived(hiddenAndArchived, { ...enabledSettings, hidden_threads: [] })).toBe(
      true,
    );

    expect(
      filterVisibleThreads(all, enabledSettings, "all", false, "", false, null, "priority").map(
        (t) => t.id,
      ),
    ).toEqual(["p1"]);
    expect(
      filterVisibleThreads(all, enabledSettings, "all", false, "", false, null, "other").map(
        (t) => t.id,
      ),
    ).toEqual(["o1"]);
    expect(
      filterVisibleThreads(all, enabledSettings, "all", true, "bao cao", false, null, "other").map(
        (t) => t.id,
      ),
    ).toEqual(["o1"]);
    expect(
      filterVisibleThreads(
        all,
        enabledSettings,
        "all",
        false,
        "",
        false,
        new Set(["o1"]),
        "priority",
      ).map((t) => t.id),
    ).toEqual([]);
    expect(
      filterVisibleThreads(
        all,
        enabledSettings,
        "all",
        false,
        "",
        false,
        new Set(["o1"]),
        "other",
      ).map((t) => t.id),
    ).toEqual(["o1"]);
    expect(
      filterVisibleThreads(all, enabledSettings, "all", false, "", true, null, "other").map(
        (t) => t.id,
      ),
    ).toEqual(["ha1"]);

    const disabledSettings = { ...enabledSettings, archived_chat_status: false };
    expect(
      filterVisibleThreads(all, disabledSettings, "all", false, "", false, null, "priority").map(
        (t) => t.id,
      ),
    ).toEqual(["p1", "o1"]);

    expect(countUnreadByInboxTab(all, enabledSettings)).toEqual({
      priorityUnread: 2,
      otherUnread: 1,
    });
  });
});

describe("mergeThreadInto recall preservation", () => {
  it("preserves original content, kind, and timestamp on incoming recall when enabled", () => {
    const original = {
      id: "m-1",
      kind: "text" as const,
      sender: "Alice",
      sender_id: "u1",
      text: "Tin nhan truoc khi thu hoi",
      time: "10:00",
      is_outgoing: false,
      ts: 1000,
      link_url: "https://example.com",
    };
    const recallStub = {
      id: "m-1",
      kind: "recall" as const,
      sender: "Alice",
      sender_id: "u1",
      text: "[Tin nhắn đã thu hồi]",
      time: "10:05",
      is_outgoing: false,
      ts: 5000,
      is_recalled: true,
    };
    const existing = { ...thread("t1", 1000), messages: [original] };
    const incoming = { ...thread("t1", 5000), messages: [recallStub] };

    const preserved = mergeThreadInto(existing, incoming, true);
    expect(preserved.messages[0]?.is_recalled).toBe(true);
    expect(preserved.messages[0]?.text).toBe("Tin nhan truoc khi thu hoi");
    expect(preserved.messages[0]?.kind).toBe("text");
    expect(preserved.messages[0]?.ts).toBe(1000);
    expect(preserved.messages[0]?.link_url).toBe("https://example.com");
    expect(preserved.preview).toBe("[Đã thu hồi] Tin nhan truoc khi thu hoi");

    const overwritten = mergeThreadInto(existing, incoming, false);
    expect(overwritten.messages[0]?.is_recalled).toBe(true);
    expect(overwritten.messages[0]?.text).toBe("[Tin nhắn đã thu hồi]");
    expect(overwritten.messages[0]?.kind).toBe("recall");
    expect(overwritten.messages[0]?.ts).toBe(1000);
    expect(overwritten.messages[0]?.link_url).toBeUndefined();
    expect(overwritten.preview).toBe("[Tin nhắn đã thu hồi]");
  });

  it("blocks group admin delete for preserved recalled message with text kind", () => {
    const groupThread = {
      ...thread("group_1", 1000),
      is_group: true,
      presentation: {
        members: [],
        member_count: 2,
        last_message_ts: 1000,
        last_message_id: "m1",
        last_sender: "Member",
        last_sender_id: "u2",
        last_outgoing: false,
        pinned: false,
        muted: false,
        hidden: false,
        archived: false,
        creator_id: "u1",
        admin_ids: [],
      },
    };
    const preservedRecalled = {
      id: "m1",
      kind: "text" as const,
      sender: "Member",
      sender_id: "u2",
      text: "Noi dung goc",
      time: "10:00",
      is_outgoing: false,
      ts: Date.now(),
      is_recalled: true,
    };
    expect(canAdminDeleteMessage(groupThread, "u1", preservedRecalled)).toBe(false);
  });

  it("matches peer recall by client_message_id without appending a duplicate recalled bubble", () => {
    const original = {
      id: "7777777777",
      client_message_id: "1764996390000",
      kind: "text" as const,
      sender: "ND",
      sender_id: "u1",
      text: "test",
      time: "11:46",
      is_outgoing: false,
      ts: 1000,
    };
    const recallViaCliId = {
      id: "8888888888",
      client_message_id: "1764996390000",
      kind: "recall" as const,
      sender: "ND",
      sender_id: "u1",
      text: "[Tin nhắn đã thu hồi]",
      time: "11:46",
      is_outgoing: false,
      ts: 2000,
      is_recalled: true,
    };
    const existing = { ...thread("t1", 1000), messages: [original] };
    const incoming = { ...thread("t1", 2000), messages: [recallViaCliId] };

    const merged = mergeThreadInto(existing, incoming, true);
    expect(merged.messages).toHaveLength(1);
    expect(merged.messages[0]?.id).toBe("7777777777");
    expect(merged.messages[0]?.text).toBe("test");
    expect(merged.messages[0]?.is_recalled).toBe(true);
    expect(merged.preview).toBe("[Đã thu hồi] test");
  });
});

describe("OA search exclusion", () => {
  it("excludes MSG_OA messages from sidebar message-body search", () => {
    const oaOnly = {
      ...thread("t-oa", 100),
      name: "General Chat",
      preview: "Hello",
      messages: [
        {
          id: "oa-m1",
          sender: "Brand OA",
          text: "Khuyen mai bi mat 999",
          time: "10:00",
          is_outgoing: false,
          ts: 100,
          kind: "oa" as const,
        },
      ],
    };
    const userMatch = {
      ...thread("t-user", 101),
      name: "Alice",
      preview: "Hi",
      messages: [
        {
          id: "u-m1",
          sender: "Alice",
          text: "Khuyen mai bi mat 999",
          time: "10:01",
          is_outgoing: false,
          ts: 101,
          kind: "text" as const,
        },
      ],
    };
    const res = filterVisibleThreads(
      [oaOnly, userMatch],
      { hidden_threads: [], archived_threads: [], archived_chat_status: false },
      "all",
      false,
      "Khuyen mai bi mat 999",
      false,
      null,
      "priority",
    );
    expect(res.map((t) => t.id)).toEqual(["t-user"]);
  });

  it("updates phone from incoming thread without dropping existing phone", () => {
    const existing = { ...thread("u1", 100), phone: null };
    const withPhone = mergeThreadInto(existing, { ...thread("u1", 101), phone: "0964362980" });
    expect(withPhone.phone).toBe("0964362980");

    const withoutPhoneUpdate = mergeThreadInto(withPhone, { ...thread("u1", 102), phone: null });
    expect(withoutPhoneUpdate.phone).toBe("0964362980");
  });

  it("trims active thread messages to count and byte budgets while preserving newest", () => {
    const mk = (id: string, text: string, ts: number) => ({
      id,
      sender: "An",
      text,
      time: "10:00",
      ts,
      is_outgoing: false,
      kind: "text" as const,
      delivery: "Delivered" as const,
      is_pinned: false,
      is_starred: false,
      is_recalled: false,
      reactions: [],
      reaction_summaries: [],
    });
    const msgs = Array.from({ length: 10 }, (_, idx) => mk(`m-${idx}`, `msg-${idx}`, idx + 1));
    expect(trimThreadMessagesToBudget(msgs, 10, 1024 * 1024)).toBe(msgs);
    const byCount = trimThreadMessagesToBudget(msgs, 3, 1024 * 1024);
    expect(byCount.map((m) => m.id)).toEqual(["m-7", "m-8", "m-9"]);

    const heavy = Array.from({ length: 5 }, (_, idx) => mk(`h-${idx}`, "x".repeat(600), idx + 1));
    const byBytes = trimThreadMessagesToBudget(heavy, 500, 3000);
    expect(byBytes.length).toBe(2);
    expect(byBytes.map((m) => m.id)).toEqual(["h-3", "h-4"]);
  });
});
