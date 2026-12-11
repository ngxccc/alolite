import { describe, expect, it } from "bun:test";
import {
  type CapturedScreenshot,
  type DeepLinkAction,
  getIpcClient,
  type IpcClient,
} from "@/shared/api/ipc";
import type {
  AppSettings,
  CoreBootstrapSnapshot,
  CoreEventDto,
} from "@/shared/types/ipc.generated";
import { startDesktopRuntime } from "./desktop-runtime";

const noop = () => undefined;
const noopDispose = () => noop;

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function sampleSnapshot(overrides: Partial<CoreBootstrapSnapshot> = {}): CoreBootstrapSnapshot {
  const settings: AppSettings = {
    show_all_contacts: false,
    language: "Tiếng Việt",
    autostart_on_boot: false,
    minimize_to_tray: false,
    unload_webview_in_tray: false,
    remember_login: true,
    download_dir: "",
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
    font_size: "medium",
    info_drawer_open: false,
    archived_chat_status: false,
    display_on_recommend_friend: true,
    show_stranger_msg_directly: true,
    preserve_recalled_messages: false,
  };
  return {
    app_version: "0.4.1",
    dev_mode: false,
    logged_in: true,
    uin: "100",
    display_name: "Me",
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
    active_db_path: ":memory:",
    sync_running: false,
    phone_sync_running: false,
    inline_video_supported: true,
    inline_video_reason: null,
    voice_call_supported: true,
    voice_call_reason: null,
    ...overrides,
  };
}

function statusEvent(message: string): CoreEventDto {
  return { type: "StatusUpdate", payload: { message, code: null } };
}

describe("startDesktopRuntime", () => {
  it("buffers pre-hydration CoreEvents and live deep links, sequences takePendingDeepLink after hydration, and tears down cleanly", async () => {
    const timeline: string[] = [];
    const bootDeferred = deferred<CoreBootstrapSnapshot>();
    let emitCore: ((ev: CoreEventDto) => void) | undefined;
    let emitDeepLink: ((action: DeepLinkAction) => void) | undefined;
    let emitScreenshotCaptured: ((payload: CapturedScreenshot) => void) | undefined;
    let emitScreenshotError: ((message: string) => void) | undefined;
    let unlistenCoreCalls = 0;
    let unlistenDeepLinkCalls = 0;
    let unlistenScreenshotCapturedCalls = 0;
    let unlistenScreenshotErrorCalls = 0;
    const screenshotErrors: string[] = [];
    let stopHostSyncCalls = 0;
    const errorHandlers: (((msg: string) => void) | null)[] = [];
    const updateChecks: boolean[] = [];

    const client: IpcClient = {
      ...getIpcClient(),
      isTauriRuntime: () => true,
      onCoreEvent: (cb) => {
        emitCore = cb;
        return Promise.resolve(() => {
          unlistenCoreCalls += 1;
        });
      },
      onDeepLink: (cb) => {
        emitDeepLink = cb;
        return Promise.resolve(() => {
          unlistenDeepLinkCalls += 1;
        });
      },
      onScreenshotCaptured: (cb) => {
        emitScreenshotCaptured = cb;
        return Promise.resolve(() => {
          unlistenScreenshotCapturedCalls += 1;
        });
      },
      onScreenshotSaved: () => Promise.resolve(noop),
      setScreenshotSilentSave: () => Promise.resolve(),
      onScreenshotError: (cb) => {
        emitScreenshotError = cb;
        return Promise.resolve(() => {
          unlistenScreenshotErrorCalls += 1;
        });
      },
      bootstrapState: () => bootDeferred.promise,
      takePendingDeepLink: () => {
        timeline.push("takePendingDeepLink");
        return Promise.resolve({
          kind: "open_thread",
          thread_id: "cold_start_1",
          is_group: false,
        });
      },
    };

    const dispose = startDesktopRuntime({
      client,
      setIpcErrorHandler: (handler) => {
        errorHandlers.push(handler);
      },
      bootstrapStores: () => {
        timeline.push("bootstrapStores");
      },
      initStoreHostSync: () => {
        timeline.push("initStoreHostSync");
        return () => {
          stopHostSyncCalls += 1;
        };
      },
      dispatchCoreEvent: (ev) => {
        if (ev.type === "StatusUpdate") timeline.push(`core:${ev.payload.message}`);
      },
      handleDeepLinkAction: (action) => {
        if (action.kind === "open_thread") timeline.push(`dl:${action.thread_id}`);
      },
      stageCapturedScreenshot: (payload) => {
        timeline.push(`shot:${payload.file_name}`);
        return true;
      },
      showErrorToast: (msg) => {
        screenshotErrors.push(msg);
      },
      checkForUpdates: (silent) => {
        updateChecks.push(silent);
        return Promise.resolve();
      },
      onBootError: (msg) => {
        timeline.push(`bootError:${msg}`);
      },
    });

    await Promise.resolve();

    emitCore?.(statusEvent("early-1"));
    emitDeepLink?.({ kind: "open_thread", thread_id: "live_during_boot", is_group: false });
    expect(timeline).toEqual([]);

    bootDeferred.resolve(sampleSnapshot());
    await new Promise((r) => setTimeout(r, 0));

    expect(timeline).toEqual([
      "bootstrapStores",
      "initStoreHostSync",
      "core:early-1",
      "takePendingDeepLink",
      "dl:cold_start_1",
      "dl:live_during_boot",
    ]);
    expect(updateChecks).toEqual([true]);

    emitCore?.(statusEvent("after-boot"));
    emitDeepLink?.({ kind: "open_thread", thread_id: "after_boot_dl", is_group: true });
    emitScreenshotCaptured?.({ file_name: "shot.png", bytes_base64: "AA==" });
    emitScreenshotError?.("capture failed");
    expect(timeline.slice(-3)).toEqual(["core:after-boot", "dl:after_boot_dl", "shot:shot.png"]);
    expect(screenshotErrors).toEqual(["capture failed"]);

    dispose();
    expect(unlistenCoreCalls).toBe(1);
    expect(unlistenDeepLinkCalls).toBe(1);
    expect(unlistenScreenshotCapturedCalls).toBe(1);
    expect(unlistenScreenshotErrorCalls).toBe(1);
    expect(stopHostSyncCalls).toBe(1);
    expect(errorHandlers.at(-1)).toBeNull();
  });

  it("does not let high-volume startup CoreEvents evict buffered deep links", async () => {
    const bootDeferred = deferred<CoreBootstrapSnapshot>();
    let emitCore: ((ev: CoreEventDto) => void) | undefined;
    let emitDeepLink: ((action: DeepLinkAction) => void) | undefined;
    const dispatchedCore: string[] = [];
    const dispatchedDl: string[] = [];

    const client: IpcClient = {
      ...getIpcClient(),
      isTauriRuntime: () => true,
      onCoreEvent: (cb) => {
        emitCore = cb;
        return Promise.resolve(noop);
      },
      onDeepLink: (cb) => {
        emitDeepLink = cb;
        return Promise.resolve(noop);
      },
      onScreenshotCaptured: () => Promise.resolve(noop),
      onScreenshotSaved: () => Promise.resolve(noop),
      setScreenshotSilentSave: () => Promise.resolve(),
      onScreenshotError: () => Promise.resolve(noop),
      bootstrapState: () => bootDeferred.promise,
      takePendingDeepLink: () => Promise.resolve(null),
    };

    const origWarn = console.warn;
    console.warn = noop;
    const dispose = startDesktopRuntime({
      client,
      maxEventBufferSize: 2,
      bootstrapStores: noop,
      initStoreHostSync: noopDispose,
      dispatchCoreEvent: (ev) => {
        if (ev.type === "StatusUpdate") dispatchedCore.push(ev.payload.message);
      },
      handleDeepLinkAction: (action) => {
        if (action.kind === "open_thread") dispatchedDl.push(action.thread_id);
      },
      checkForUpdates: () => Promise.resolve(),
      onBootError: noop,
    });

    try {
      await Promise.resolve();
      emitDeepLink?.({ kind: "open_thread", thread_id: "important_dl", is_group: false });
      emitCore?.(statusEvent("ev-1"));
      emitCore?.(statusEvent("ev-2"));
      emitCore?.(statusEvent("ev-3"));
      emitCore?.(statusEvent("ev-4"));

      bootDeferred.resolve(sampleSnapshot({ logged_in: false }));
      await new Promise((r) => setTimeout(r, 0));

      expect(dispatchedCore).toEqual(["ev-3", "ev-4"]);
      expect(dispatchedDl).toEqual(["important_dl"]);
    } finally {
      dispose();
      console.warn = origWarn;
    }
  });

  it("cleans up Tauri listeners without leaking when bootstrapState rejects or dispose runs early", async () => {
    const bootDeferred = deferred<CoreBootstrapSnapshot>();
    const coreListenDeferred = deferred<() => void>();
    const dlListenDeferred = deferred<() => void>();
    const shotListenDeferred = deferred<() => void>();
    const shotErrListenDeferred = deferred<() => void>();
    let unlistenCoreCalls = 0;
    let unlistenDlCalls = 0;
    let unlistenShotCalls = 0;
    let unlistenShotErrCalls = 0;
    let takePendingCalls = 0;
    const bootErrors: string[] = [];

    const client: IpcClient = {
      ...getIpcClient(),
      isTauriRuntime: () => true,
      onCoreEvent: () => coreListenDeferred.promise,
      onDeepLink: () => dlListenDeferred.promise,
      onScreenshotCaptured: () => shotListenDeferred.promise,
      onScreenshotSaved: () => Promise.resolve(noop),
      setScreenshotSilentSave: () => Promise.resolve(),
      onScreenshotError: () => shotErrListenDeferred.promise,
      bootstrapState: () => bootDeferred.promise,
      takePendingDeepLink: () => {
        takePendingCalls += 1;
        return Promise.resolve(null);
      },
    };

    const dispose = startDesktopRuntime({
      client,
      bootstrapStores: noop,
      initStoreHostSync: noopDispose,
      onBootError: (msg) => bootErrors.push(msg),
    });

    coreListenDeferred.resolve(() => {
      unlistenCoreCalls += 1;
    });
    dlListenDeferred.resolve(() => {
      unlistenDlCalls += 1;
    });
    shotListenDeferred.resolve(() => {
      unlistenShotCalls += 1;
    });
    shotErrListenDeferred.resolve(() => {
      unlistenShotErrCalls += 1;
    });
    await Promise.resolve();

    bootDeferred.reject(new Error("Core init failed"));
    await new Promise((r) => setTimeout(r, 0));

    expect(bootErrors).toEqual(["Error: Core init failed"]);
    expect(takePendingCalls).toBe(0);
    expect(unlistenCoreCalls).toBe(1);
    expect(unlistenDlCalls).toBe(1);
    expect(unlistenShotCalls).toBe(1);
    expect(unlistenShotErrCalls).toBe(1);

    dispose();
    expect(unlistenCoreCalls).toBe(1);
    expect(unlistenDlCalls).toBe(1);
  });

  it("reports boot error immediately outside Tauri runtime", () => {
    const errors: string[] = [];
    const handlers: (((msg: string) => void) | null)[] = [];
    const client: IpcClient = {
      ...getIpcClient(),
      isTauriRuntime: () => false,
    };

    const dispose = startDesktopRuntime({
      client,
      setIpcErrorHandler: (h) => handlers.push(h),
      onBootError: (msg) => errors.push(msg),
    });

    expect(errors).toHaveLength(1);
    expect(errors[0]).toContain("Tauri");
    dispose();
    expect(handlers.at(-1)).toBeNull();
  });
});
