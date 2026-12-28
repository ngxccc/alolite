import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { CoreEventDto } from "@/shared/types/ipc.generated";
import { OCR_PROGRESS_EVENT } from "../ipc.constants";
import type {
  CapturedScreenshot,
  DeepLinkAction,
  OcrProgressDto,
  OcrResult,
  ScreenshotShortcutInfo,
} from "../ipc.types";
import { call, isTauriRuntime } from "./runtime";

export const eventsAndCaptureIpc = {
  onCoreEvent(handler: (event: CoreEventDto) => void): Promise<UnlistenFn> {
    if (!isTauriRuntime()) {
      return Promise.reject(new Error("Ứng dụng cần chạy bên trong cửa sổ Tauri AloLite."));
    }
    return listen<CoreEventDto>("core-event", (ev) => handler(ev.payload));
  },
  onDeepLink(handler: (action: DeepLinkAction) => void): Promise<UnlistenFn> {
    if (!isTauriRuntime()) {
      return Promise.reject(new Error("Ứng dụng cần chạy bên trong cửa sổ Tauri AloLite."));
    }
    return listen<DeepLinkAction>("deep-link", (ev) => handler(ev.payload));
  },
  onSystemIdle(handler: (idle: boolean) => void): Promise<UnlistenFn> {
    if (!isTauriRuntime()) {
      return Promise.resolve(() => undefined);
    }
    return listen<boolean>("system-idle", (ev) => handler(Boolean(ev.payload)));
  },
  onSystemTheme(handler: (theme: "dark" | "light") => void): Promise<UnlistenFn> {
    if (!isTauriRuntime()) {
      return Promise.resolve(() => undefined);
    }
    return listen<"dark" | "light">("alolite://system-theme", (ev) => handler(ev.payload));
  },
  takePendingDeepLink: (): Promise<DeepLinkAction | null> =>
    isTauriRuntime()
      ? call<DeepLinkAction | null>("take_pending_deep_link")
      : Promise.resolve(null),
  takePendingScreenshot: (): Promise<CapturedScreenshot | null> =>
    isTauriRuntime()
      ? call<CapturedScreenshot | null>("take_pending_screenshot")
      : Promise.resolve(null),
  getSystemTheme: (): Promise<"dark" | "light" | null> =>
    isTauriRuntime() ? call<"dark" | "light" | null>("get_system_theme") : Promise.resolve(null),
  setActiveThread: (threadId: string | null): Promise<void> =>
    isTauriRuntime() ? call<void>("set_active_thread", { threadId }) : Promise.resolve(),
  onScreenshotCaptured(handler: (payload: CapturedScreenshot) => void): Promise<UnlistenFn> {
    if (!isTauriRuntime()) {
      return Promise.reject(new Error("Ứng dụng cần chạy bên trong cửa sổ Tauri AloLite."));
    }
    return listen<CapturedScreenshot>("screenshot-captured", (ev) => handler(ev.payload));
  },
  onScreenshotError(handler: (message: string) => void): Promise<UnlistenFn> {
    if (!isTauriRuntime()) {
      return Promise.reject(new Error("Ứng dụng cần chạy bên trong cửa sổ Tauri AloLite."));
    }
    return listen<string>("screenshot-error", (ev) => handler(ev.payload));
  },
  onScreenshotSaved(handler: (savedPath: string) => void): Promise<UnlistenFn> {
    if (!isTauriRuntime()) {
      return Promise.reject(new Error("Ứng dụng cần chạy bên trong cửa sổ Tauri AloLite."));
    }
    return listen<string>("screenshot-saved", (ev) => handler(ev.payload));
  },
  captureRegionScreenshot: (): Promise<CapturedScreenshot | null> =>
    call<CapturedScreenshot | null>("capture_region_screenshot"),
  setScreenshotSilentSave: (enabled: boolean): Promise<void> =>
    isTauriRuntime() ? call<void>("set_screenshot_silent_save", { enabled }) : Promise.resolve(),
  getScreenshotShortcutInfo: (): Promise<ScreenshotShortcutInfo> =>
    isTauriRuntime()
      ? call<ScreenshotShortcutInfo>("get_screenshot_shortcut_info")
      : Promise.resolve({
          global_shortcut_active: true,
          is_wayland: false,
          compositor: null,
          cli_command: "alolite-desktop --screenshot",
        }),
  extractTextFromImage: (bytesBase64: string): Promise<OcrResult> =>
    call<OcrResult>("extract_text_from_image", { bytesBase64 }),
  cancelOcrExtraction: (): Promise<void> =>
    isTauriRuntime() ? call<void>("cancel_ocr_extraction") : Promise.resolve(),
  listenOcrProgress: (cb: (progress: OcrProgressDto) => void): Promise<UnlistenFn> =>
    isTauriRuntime()
      ? listen<OcrProgressDto>(OCR_PROGRESS_EVENT, (event) => cb(event.payload))
      : Promise.resolve(() => undefined),
};
