#!/usr/bin/env bun
import { existsSync, readdirSync, statSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import {
  collectThreadMentionNames,
  parseMessageMentions,
} from "../src/features/chat/utils/mentions";
import { getIpcClient, resetIpcClient, setIpcClient } from "../src/shared/api/ipc";
import { sortThreads, trimThreadMessagesToBudget } from "../src/shared/domain/threads";
import type {
  AppSettings,
  ChatMessage,
  CoreBootstrapSnapshot,
  SidebarMember,
  StickerItem,
  Thread,
} from "../src/shared/types/ipc.generated";
import { matchesVnQuery } from "../src/shared/utils/text";
import { bootstrapStores, dispatchCoreEvent } from "../src/stores/core-event-router";
import { selectTotalUnreadCount, useChatStore } from "../src/stores/use-chat-store";

interface BenchStats {
  readonly task: string;
  readonly dataset: string;
  readonly iterations: number;
  readonly min_ms: number;
  readonly avg_ms: number;
  readonly p50_ms: number;
  readonly p95_ms: number;
  readonly p99_ms: number;
  readonly heap_used_mib: number;
  readonly rss_mib: number;
}

interface BundleFootprint {
  readonly built: boolean;
  readonly total_kib: number;
  readonly js_kib: number;
  readonly css_kib: number;
  readonly asset_kib: number;
}

interface UiBenchReport {
  readonly os: string;
  readonly arch: string;
  readonly cpus: number;
  readonly runtime: string;
  readonly dist_bundle: BundleFootprint;
  readonly results: readonly BenchStats[];
}

function round3(value: number): number {
  return Math.round(value * 1000) / 1000;
}

function percentile(sorted: readonly number[], p: number): number {
  if (sorted.length === 0) return 0;
  const idx = Math.floor(((sorted.length - 1) * p) / 100);
  return sorted[idx] ?? 0;
}

function measure(
  task: string,
  dataset: string,
  warmup: number,
  iterations: number,
  fn: (iter: number) => void,
): BenchStats {
  for (let i = 0; i < warmup; i++) {
    fn(i);
  }
  const samples: number[] = [];
  for (let i = 0; i < iterations; i++) {
    const start = performance.now();
    fn(warmup + i);
    samples.push(performance.now() - start);
  }
  samples.sort((a, b) => a - b);
  let sum = 0;
  for (const s of samples) {
    sum += s;
  }
  const mem = process.memoryUsage();
  return {
    task,
    dataset,
    iterations,
    min_ms: round3(samples[0] ?? 0),
    avg_ms: round3(sum / Math.max(samples.length, 1)),
    p50_ms: round3(percentile(samples, 50)),
    p95_ms: round3(percentile(samples, 95)),
    p99_ms: round3(percentile(samples, 99)),
    heap_used_mib: round3(mem.heapUsed / (1024 * 1024)),
    rss_mib: round3(mem.rss / (1024 * 1024)),
  };
}

function makeSettings(): AppSettings {
  return {
    show_all_contacts: false,
    language: "Tiếng Việt",
    autostart_on_boot: false,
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
    anonymise_file_names: false,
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
    pinned_threads: ["thread_0", "thread_1"],
    muted_threads: {},
    hidden_threads: [],
    archived_threads: [],
    thread_labels: {},
    auto_check_updates: true,
    auto_install_updates: false,
    clean_outgoing_links: false,
    skipped_update_version: "",
    multi_profile_name: "bench",
    font_size: "medium",
    info_drawer_open: false,
    archived_chat_status: false,
    display_on_recommend_friend: true,
    show_stranger_msg_directly: true,
    preserve_recalled_messages: false,
  };
}

function makeMessages(threadIdx: number, count: number, baseTs: number): ChatMessage[] {
  const out: ChatMessage[] = [];
  for (let i = 0; i < count; i++) {
    const ts = baseTs + i * 1000;
    const isMention = i % 10 === 0;
    out.push({
      id: `m_${threadIdx}_${i}`,
      sender: i % 2 === 0 ? "Nguyễn Văn An" : "Đỗ Minh Quân",
      sender_id: `u_${i % 12}`,
      text: isMention
        ? `Chào @Đỗ Minh Quân và @All kiểm tra tiến độ mục #${i}`
        : `Tin nhắn trao đổi công việc hàng ngày #${threadIdx}_${i}`,
      time: "10:00",
      is_outgoing: i % 2 === 0,
      ts,
    });
  }
  return out;
}

function makeMembers(count: number): SidebarMember[] {
  const members: SidebarMember[] = [];
  for (let i = 0; i < count; i++) {
    members.push({
      id: `u_${i}`,
      name: i % 3 === 0 ? `Đỗ Minh Quân ${i}` : `Nguyễn Thành viên ${i}`,
      avatar: null,
    });
  }
  return members;
}

function makeThreads(threadCount: number, msgsPerThread: number): Thread[] {
  const baseTs = 1_700_000_000_000;
  const out: Thread[] = [];
  for (let t = 0; t < threadCount; t++) {
    const messages = makeMessages(t, msgsPerThread, baseTs + t * 10_000);
    const last = messages[messages.length - 1];
    const isGroup = t % 3 === 0;
    out.push({
      id: `thread_${t}`,
      name: isGroup ? `Nhóm dự án Alolite #${t}` : `Nguyễn Minh Hoàng ${t}`,
      preview: last?.text ?? "",
      time: "10:00",
      avatar: null,
      phone: null,
      is_group: isGroup,
      messages,
      pinned_messages: [],
      unread: {
        last_seen_id: last?.id ?? null,
        unread_ids: t % 5 === 0 && last ? [last.id] : [],
        mention_ids: [],
        muted: false,
        muted_until: null,
        marked_unread: false,
        last_seen_react_id: null,
        unread_reaction: null,
      },
      presentation: {
        members: isGroup ? makeMembers(15) : [],
        member_count: isGroup ? 15 : null,
        last_message_ts: last?.ts ?? baseTs,
        last_message_id: last?.id ?? "",
        last_sender: last?.sender ?? "",
        last_sender_id: last?.sender_id ?? "",
        last_outgoing: last?.is_outgoing ?? false,
        pinned: t < 2,
        muted: false,
        hidden: false,
        archived: false,
      },
    });
  }
  return out;
}

function inspectDistFootprint(desktopRoot: string): BundleFootprint {
  const distDir = path.join(desktopRoot, "dist");
  if (!existsSync(distDir)) {
    return { built: false, total_kib: 0, js_kib: 0, css_kib: 0, asset_kib: 0 };
  }
  let total = 0;
  let js = 0;
  let css = 0;
  let asset = 0;
  const stack = [distDir];
  while (stack.length > 0) {
    const dir = stack.pop();
    if (!dir) continue;
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) {
        stack.push(full);
      } else {
        const size = statSync(full).size;
        total += size;
        if (entry.name.endsWith(".js")) js += size;
        else if (entry.name.endsWith(".css")) css += size;
        else asset += size;
      }
    }
  }
  const toKib = (b: number): number => Math.round((b / 1024) * 10) / 10;
  return {
    built: true,
    total_kib: toKib(total),
    js_kib: toKib(js),
    css_kib: toKib(css),
    asset_kib: toKib(asset),
  };
}

function runSuite(quick: boolean): UiBenchReport {
  const settings = makeSettings();
  const threadCount = quick ? 80 : 200;
  const msgsPerThread = 20;
  const baseThreads = makeThreads(threadCount, msgsPerThread);
  const sortThreadsPool = makeThreads(quick ? 150 : 500, 1);

  const stickers: StickerItem[] = [];
  for (let i = 0; i < 40; i++) {
    stickers.push({
      sticker_id: i + 1,
      cate_id: (i % 4) + 1,
      sticker_type: 1,
      label: `sticker_${i}`,
    });
  }
  const contactAliases: Record<string, string> = {};
  for (let i = 0; i < 300; i++) {
    contactAliases[`u_${i}`] = `Bạn bè #${i}`;
  }

  const snapshot: CoreBootstrapSnapshot = {
    app_version: "0.4.1",
    dev_mode: false,
    logged_in: true,
    uin: "1000001",
    display_name: "Bench User",
    avatar: null,
    threads: baseThreads,
    contact_aliases: contactAliases,
    conversation_labels: { labels: [], version: 0 },
    quick_messages: { items: [], version: 0, cursor: 0 },
    settings,
    saved_accounts: [],
    popular_stickers: stickers,
    onion_stickers: stickers,
    pinned_packs: [],
    app_logo_data_url: "",
    active_db_path: ":memory:",
    sync_running: false,
    phone_sync_running: false,
    inline_video_supported: true,
    inline_video_reason: null,
    voice_call_supported: true,
    voice_call_reason: null,
  };

  setIpcClient({
    ...getIpcClient(),
    markThreadReadLocal: () => Promise.resolve(),
  });

  try {
    const results: BenchStats[] = [];

    results.push(
      measure("ui_bootstrap_stores", `${threadCount}t_x_${msgsPerThread}m`, 2, 15, () => {
        bootstrapStores(snapshot);
        const unread = selectTotalUnreadCount(useChatStore.getState());
        if (unread < 0) throw new Error("unreachable");
      }),
    );

    results.push(
      measure("ui_sort_threads", `${sortThreadsPool.length}t`, 5, 50, () => {
        const sorted = sortThreads(sortThreadsPool, settings);
        if (sorted.length !== sortThreadsPool.length) throw new Error("unreachable");
      }),
    );

    bootstrapStores(snapshot);
    useChatStore.getState().selectThread("thread_0");

    const incomingUpdates = makeThreads(quick ? 15 : 50, 5);
    results.push(
      measure(
        "ui_dispatch_threads_updated",
        `${threadCount}t_merge_${incomingUpdates.length}`,
        3,
        30,
        (iter) => {
          const stamped = incomingUpdates.map((t, idx) => ({
            ...t,
            presentation: {
              ...t.presentation,
              last_message_ts: 1_800_000_000_000 + iter * 1000 + idx,
            },
          }));
          dispatchCoreEvent({
            type: "ThreadsUpdated",
            payload: { threads: stamped },
          });
        },
      ),
    );

    const firstThread = baseThreads[0];
    if (!firstThread) throw new Error("expected baseThreads[0]");

    const heavyActiveThread: Thread = {
      ...firstThread,
      id: "thread_heavy",
      messages: makeMessages(999, quick ? 200 : 500, 1_700_000_000_000),
    };
    useChatStore.getState().setThreads([heavyActiveThread, ...baseThreads.slice(1)]);
    useChatStore.getState().selectThread("thread_heavy");

    results.push(
      measure(
        "ui_dispatch_message_sent",
        `${heavyActiveThread.messages.length}m_active`,
        5,
        50,
        (iter) => {
          dispatchCoreEvent({
            type: "MessageSent",
            payload: {
              thread_id: "thread_heavy",
              msg_id: `sent_${iter}`,
              client_message_id: `cli_${iter}`,
              text: `Tin nhắn phản hồi #${iter}`,
            },
          });
        },
      ),
    );

    const searchQueries = ["nguyen minh hoang 19", "du an alolite", "khong ton tai"];
    results.push(
      measure("ui_search_vn_threads", `${sortThreadsPool.length}t`, 5, 60, (iter) => {
        const q = searchQueries[iter % searchQueries.length] ?? "";
        let matches = 0;
        for (const t of sortThreadsPool) {
          if (matchesVnQuery(t.name, q)) matches++;
        }
        if (matches < 0) throw new Error("unreachable");
      }),
    );

    const mentionGroupThread: Thread = {
      ...firstThread,
      is_group: true,
      presentation: {
        ...firstThread.presentation,
        members: makeMembers(50),
      },
      messages: makeMessages(888, quick ? 200 : 500, 1_700_000_000_000),
    };
    const mentionNames = collectThreadMentionNames(mentionGroupThread);
    results.push(
      measure(
        "ui_parse_mentions_group50",
        `${mentionGroupThread.messages.length}m_50members`,
        3,
        20,
        () => {
          let segs = 0;
          for (const msg of mentionGroupThread.messages) {
            segs += parseMessageMentions(msg, mentionNames).length;
          }
          if (segs < 0) throw new Error("unreachable");
        },
      ),
    );

    const navThreads = makeThreads(quick ? 20 : 60, quick ? 100 : 250);
    useChatStore.getState().setThreads(navThreads);
    results.push(
      measure("ui_navigation_eviction", `${navThreads.length}t_switch`, 3, 40, (iter) => {
        const target = navThreads[iter % navThreads.length];
        if (target) {
          useChatStore.getState().selectThread(target.id);
        }
      }),
    );

    const oversizeMessages = makeMessages(777, quick ? 600 : 1200, 1_700_000_000_000);
    results.push(
      measure("ui_trim_active_window", `${oversizeMessages.length}m_budget`, 5, 50, () => {
        const trimmed = trimThreadMessagesToBudget(oversizeMessages);
        if (trimmed.length === 0) throw new Error("unreachable");
      }),
    );

    const desktopRoot = path.resolve(import.meta.dir, "..");
    return {
      os: process.platform,
      arch: process.arch,
      cpus: os.cpus().length,
      runtime: `bun ${Bun.version}`,
      dist_bundle: inspectDistFootprint(desktopRoot),
      results,
    };
  } finally {
    resetIpcClient();
  }
}

function writeTable(report: UiBenchReport): void {
  const lines = [
    `Hardware/OS: os=${report.os} arch=${report.arch} cpus=${report.cpus} runtime=${report.runtime}`,
    report.dist_bundle.built
      ? `Dist bundle: total=${report.dist_bundle.total_kib} KiB (js=${report.dist_bundle.js_kib} KiB, css=${report.dist_bundle.css_kib} KiB, assets=${report.dist_bundle.asset_kib} KiB)`
      : "Dist bundle: not built (run 'bun run build' first)",
    `${"task".padEnd(30)} ${"dataset".padEnd(18)} ${"iters".padStart(5)} ${"min_ms".padStart(9)} ${"avg_ms".padStart(9)} ${"p50_ms".padStart(9)} ${"p95_ms".padStart(9)} ${"p99_ms".padStart(9)} ${"heap_mib".padStart(9)} ${"rss_mib".padStart(8)}`,
  ];
  for (const r of report.results) {
    lines.push(
      `${r.task.padEnd(30)} ${r.dataset.padEnd(18)} ${String(r.iterations).padStart(5)} ${r.min_ms.toFixed(3).padStart(9)} ${r.avg_ms.toFixed(3).padStart(9)} ${r.p50_ms.toFixed(3).padStart(9)} ${r.p95_ms.toFixed(3).padStart(9)} ${r.p99_ms.toFixed(3).padStart(9)} ${r.heap_used_mib.toFixed(1).padStart(9)} ${r.rss_mib.toFixed(1).padStart(8)}`,
    );
  }
  process.stdout.write(`${lines.join("\n")}\n`);
}

const args = new Set(process.argv.slice(2));
const jsonMode = args.has("--json") || process.env.ALOLITE_BENCH_FORMAT === "json";
const quick = args.has("--quick");
const started = performance.now();
const report = runSuite(quick);
const elapsedSec = (performance.now() - started) / 1000;

if (jsonMode) {
  process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
} else {
  writeTable(report);
  process.stdout.write(`Total suite elapsed: ${elapsedSec.toFixed(2)}s\n`);
}
