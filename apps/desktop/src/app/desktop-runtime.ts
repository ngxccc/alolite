import {
  type CapturedScreenshot,
  type DeepLinkAction,
  formatIpcError,
  getIpcClient,
  type IpcClient,
  setIpcErrorHandler,
} from "@/shared/api/ipc";
import { checkForUpdates } from "@/shared/commands";
import type { CoreBootstrapSnapshot, CoreEventDto } from "@/shared/types/ipc.generated";
import {
  bootstrapStores,
  dispatchCoreEvent,
  handleDeepLinkAction,
  initStoreHostSync,
  stageCapturedScreenshot,
  useUIStore,
} from "@/stores";
import { BootstrapEventBuffer, MAX_BOOTSTRAP_BUFFER_SIZE } from "./bootstrap-buffer";

const MAX_PENDING_DEEP_LINKS = 32;

export interface DesktopRuntimeDeps {
  client?: IpcClient;
  setIpcErrorHandler?: typeof setIpcErrorHandler;
  bootstrapStores?: (snapshot: CoreBootstrapSnapshot) => void;
  dispatchCoreEvent?: (event: CoreEventDto) => void;
  handleDeepLinkAction?: (action: DeepLinkAction) => void;
  stageCapturedScreenshot?: (payload: CapturedScreenshot) => boolean;
  initStoreHostSync?: () => () => void;
  checkForUpdates?: (silent: boolean) => Promise<void>;
  showErrorToast?: (message: string) => void;
  onBootError: (message: string) => void;
  maxEventBufferSize?: number;
}

/**
 * Starts the desktop frontend runtime outside React: registers Tauri listeners,
 * buffers pre-hydration CoreEvents and deep links without cross-eviction, hydrates
 * stores, starts host sync, and returns a deterministic teardown function.
 */
export function startDesktopRuntime(deps: DesktopRuntimeDeps): () => void {
  const client = deps.client ?? getIpcClient();
  const bindErrorHandler = deps.setIpcErrorHandler ?? setIpcErrorHandler;
  const hydrate = deps.bootstrapStores ?? bootstrapStores;
  const dispatchEvent = deps.dispatchCoreEvent ?? dispatchCoreEvent;
  const dispatchDeepLink = deps.handleDeepLinkAction ?? handleDeepLinkAction;
  const handleScreenshot = deps.stageCapturedScreenshot ?? stageCapturedScreenshot;
  const startHostSync = deps.initStoreHostSync ?? initStoreHostSync;
  const runUpdateCheck = deps.checkForUpdates ?? checkForUpdates;
  const showErrorToast =
    deps.showErrorToast ?? ((message: string) => useUIStore.getState().showToast(message, "error"));
  const maxEventBufferSize = deps.maxEventBufferSize ?? MAX_BOOTSTRAP_BUFFER_SIZE;

  bindErrorHandler(showErrorToast);
  if (!client.isTauriRuntime()) {
    deps.onBootError("Giao diện cần chạy bên trong cửa sổ ứng dụng Tauri AloLite.");
    return () => {
      bindErrorHandler(null);
    };
  }

  let active = true;
  let unlistenCore: (() => void) | undefined;
  let unlistenDeepLink: (() => void) | undefined;
  let unlistenScreenshotCaptured: (() => void) | undefined;
  let unlistenScreenshotError: (() => void) | undefined;
  let unlistenScreenshotSaved: (() => void) | undefined;
  let unlistenSystemIdle: (() => void) | undefined;
  let stopHostSync: (() => void) | undefined;

  const isActive = () => active;

  const teardownListeners = () => {
    active = false;
    unlistenCore?.();
    unlistenCore = undefined;
    unlistenDeepLink?.();
    unlistenDeepLink = undefined;
    unlistenScreenshotCaptured?.();
    unlistenScreenshotCaptured = undefined;
    unlistenScreenshotError?.();
    unlistenScreenshotError = undefined;
    unlistenScreenshotSaved?.();
    unlistenScreenshotSaved = undefined;
    unlistenSystemIdle?.();
    unlistenSystemIdle = undefined;
    stopHostSync?.();
    stopHostSync = undefined;
  };

  const eventBuffer = new BootstrapEventBuffer<CoreEventDto>(maxEventBufferSize, (dropped) => {
    console.warn(
      `[bootstrap] event buffer full (${maxEventBufferSize}), dropping oldest event:`,
      dropped.type,
    );
  });

  // Dedicated deep-link buffer prevents high-volume startup events from evicting user deep links.
  const deepLinkBuffer = new BootstrapEventBuffer<DeepLinkAction>(
    MAX_PENDING_DEEP_LINKS,
    (dropped) => {
      console.warn(
        `[bootstrap] deep-link buffer full (${MAX_PENDING_DEEP_LINKS}), dropping oldest kind:`,
        dropped.kind,
      );
    },
  );

  // Capture each unlisten handle eagerly so rejecting bootstrapState() never leaks Tauri listeners.
  const registerCore = client
    .onCoreEvent((event) => {
      if (isActive()) eventBuffer.push(event, dispatchEvent);
    })
    .then((fn) => {
      if (!isActive()) {
        fn();
        return;
      }
      unlistenCore = fn;
    });

  const registerDeepLink = client
    .onDeepLink((action) => {
      if (isActive()) deepLinkBuffer.push(action, dispatchDeepLink);
    })
    .then((fn) => {
      if (!isActive()) {
        fn();
        return;
      }
      unlistenDeepLink = fn;
    });

  const registerScreenshotCaptured = client
    .onScreenshotCaptured((payload) => {
      if (isActive()) handleScreenshot(payload);
    })
    .then((fn) => {
      if (!isActive()) {
        fn();
        return;
      }
      unlistenScreenshotCaptured = fn;
    });

  const registerScreenshotError = client
    .onScreenshotError((message) => {
      if (isActive()) showErrorToast(message);
    })
    .then((fn) => {
      if (!isActive()) {
        fn();
        return;
      }
      unlistenScreenshotError = fn;
    });

  const registerScreenshotSaved = client
    .onScreenshotSaved((savedPath) => {
      if (isActive()) {
        useUIStore.getState().showToast(`Đã lưu ảnh chụp: ${savedPath}`, "success");
      }
    })
    .then((fn) => {
      if (!isActive()) {
        fn();
        return;
      }
      unlistenScreenshotSaved = fn;
    });

  const registerSystemIdle = client
    .onSystemIdle((idle) => {
      if (isActive()) {
        useUIStore.getState().setSystemIdle(idle);
      }
    })
    .then((fn) => {
      if (!isActive()) {
        fn();
        return;
      }
      unlistenSystemIdle = fn;
    });

  void client.setScreenshotSilentSave(useUIStore.getState().screenshotSilentSave);

  void (async () => {
    try {
      const [, , , , , , snapshot] = await Promise.all([
        registerCore,
        registerDeepLink,
        registerScreenshotCaptured,
        registerScreenshotError,
        registerScreenshotSaved,
        registerSystemIdle,
        client.bootstrapState(),
      ]);
      if (!isActive()) return;

      eventBuffer.hydrateAndDrain(() => {
        hydrate(snapshot);
        stopHostSync = startHostSync();
      }, dispatchEvent);

      // Call takePendingDeepLink() only after onDeepLink is registered and stores are hydrated,
      // because Rust atomically flips `frontend_ready = true` and pops the cold-start link.
      let pendingDeepLink: DeepLinkAction | null = null;
      try {
        pendingDeepLink = await client.takePendingDeepLink();
      } catch (err) {
        if (isActive()) showErrorToast(formatIpcError(err));
      }
      if (!isActive()) return;

      deepLinkBuffer.hydrateAndDrain(() => {
        if (pendingDeepLink) {
          dispatchDeepLink(pendingDeepLink);
        }
      }, dispatchDeepLink);

      if (typeof client.takePendingScreenshot === "function") {
        try {
          const pendingScreenshot = await client.takePendingScreenshot();
          if (isActive() && pendingScreenshot) {
            handleScreenshot(pendingScreenshot);
          }
        } catch (err) {
          if (isActive()) showErrorToast(formatIpcError(err));
        }
      }
      if (!isActive()) return;

      if (snapshot.logged_in && snapshot.settings.auto_check_updates) {
        void runUpdateCheck(true);
      }
    } catch (err) {
      if (isActive()) {
        teardownListeners();
        deps.onBootError(String(err));
      }
    }
  })();

  return () => {
    teardownListeners();
    bindErrorHandler(null);
  };
}
