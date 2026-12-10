import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { type E2eBrowser, type E2ePage, launchE2eBrowser } from "../helpers/browser.helper";
import { startViteTestServer, type ViteTestServer } from "../helpers/vite-server.helper";

interface RecordedIpcCall {
  cmd: string;
  args: Record<string, unknown>;
}

interface PipHarnessWindow extends Window {
  __pipMock?: {
    calls: RecordedIpcCall[];
    emitCoreEvent: (payload: Record<string, unknown>) => void;
  };
}

/**
 * Installs a minimal Tauri v2 runtime mock before the app boots so the real
 * `?window=call-pip` route hydrates, subscribes to `core-event`, and records
 * every IPC command invoked by `<CallPipWindow />`.
 */
function buildTauriPipMockInitScript(): string {
  return `(() => {
    const callbacks = new Map();
    const listeners = new Map();
    const calls = [];
    let nextCallbackId = 1;

    const initialSnapshot = {
      theme_mode: "dark",
      call: {
        phase: "active",
        call_id: 901,
        peer_id: "uid-minh-anh",
        peer_name: "Minh Anh",
        peer_avatar: null,
        is_incoming: false,
        is_muted: false,
        is_on_hold: false,
        peer_muted: false,
        peer_on_hold: false,
        is_video: false,
        is_camera_enabled: false,
        started_at_ms: Date.now() - 12000,
        last_error: null,
      },
    };

    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = {
      unregisterListener(event, id) {
        const list = listeners.get(event);
        if (!list) return;
        listeners.set(event, list.filter((cbId) => cbId !== id));
      },
    };

    window.__TAURI_INTERNALS__ = {
      metadata: {
        currentWindow: { label: "call-pip" },
        currentWebview: { windowLabel: "call-pip", label: "call-pip" },
      },
      transformCallback(callback, once) {
        const id = nextCallbackId++;
        callbacks.set(id, (data) => {
          if (once) callbacks.delete(id);
          return callback(data);
        });
        return id;
      },
      unregisterCallback(id) {
        callbacks.delete(id);
      },
      convertFileSrc(filePath) {
        return filePath;
      },
      async invoke(cmd, args = {}) {
        if (cmd === "plugin:event|listen") {
          const ev = String(args.event ?? "");
          const handlerId = Number(args.handler);
          const list = listeners.get(ev) ?? [];
          list.push(handlerId);
          listeners.set(ev, list);
          return handlerId;
        }
        if (cmd === "plugin:event|unlisten") {
          const ev = String(args.event ?? "");
          const eventId = Number(args.eventId);
          const list = listeners.get(ev) ?? [];
          listeners.set(ev, list.filter((id) => id !== eventId));
          return null;
        }
        calls.push({ cmd, args: JSON.parse(JSON.stringify(args ?? {})) });
        if (cmd === "get_call_pip_snapshot") {
          return initialSnapshot;
        }
        return null;
      },
    };

    window.__pipMock = {
      calls,
      emitCoreEvent(payload) {
        const list = listeners.get("core-event") ?? [];
        for (const id of list) {
          const fn = callbacks.get(id);
          if (typeof fn === "function") {
            fn({ event: "core-event", id, payload });
          }
        }
      },
    };
  })();`;
}

async function getRecordedCalls(page: E2ePage): Promise<RecordedIpcCall[]> {
  return page.evaluate(() => {
    const win = window as PipHarnessWindow;
    return win.__pipMock?.calls ?? [];
  });
}

describe("Native Call PiP Window E2E (?window=call-pip)", () => {
  let server: ViteTestServer | null = null;
  let browser: E2eBrowser | null = null;
  let page: E2ePage | null = null;

  beforeAll(async () => {
    server = await startViteTestServer(4181);
    browser = await launchE2eBrowser();
    page = await browser.newPage();
    await page.addInitScript(buildTauriPipMockInitScript());
    await page.goto(`${server.baseUrl}/?window=call-pip`, { waitUntil: "domcontentloaded" });
    await page.waitForSelector('main[aria-label="Cửa sổ cuộc gọi thoại nổi"]', { timeout: 15_000 });
  }, 30_000);

  afterAll(async () => {
    await page?.close();
    await browser?.close();
    server?.stop();
  });

  test("mounts audio mini-pill mode, requests 304x76 resize, and dispatches mute/camera controls", async () => {
    if (!page) {
      throw new Error("Browser page not initialized");
    }

    const peerVisible = await page.evaluate(() => document.body.textContent.includes("Minh Anh"));
    expect(peerVisible).toBe(true);

    const initialCalls = await getRecordedCalls(page);
    expect(initialCalls.some((c) => c.cmd === "get_call_pip_snapshot")).toBe(true);
    expect(
      initialCalls.some(
        (c) => c.cmd === "resize_call_pip_window" && c.args.width === 304 && c.args.height === 76,
      ),
    ).toBe(true);

    await page.click('button[aria-label="Tắt mic"]');
    await page.click('button[aria-label="Bật camera"]');

    const afterControls = await getRecordedCalls(page);
    expect(
      afterControls.some((c) => {
        const action = c.args.action as
          | { type?: string; payload?: { muted?: boolean } }
          | undefined;
        return (
          c.cmd === "dispatch_action" &&
          action?.type === "SetCallMuted" &&
          action.payload?.muted === true
        );
      }),
    ).toBe(true);
    expect(
      afterControls.some((c) => {
        const dispatched = c.args.cmd as
          | { type?: string; payload?: { enabled?: boolean } }
          | undefined;
        return (
          c.cmd === "dispatch_command" &&
          dispatched?.type === "SetCallCameraEnabled" &&
          dispatched.payload?.enabled === true
        );
      }),
    ).toBe(true);

    // Push live CoreEvent confirming mic muted state
    await page.evaluate(() => {
      const win = window as PipHarnessWindow;
      win.__pipMock?.emitCoreEvent({
        type: "CallStateChanged",
        payload: {
          phase: "active",
          call_id: 901,
          peer_id: "uid-minh-anh",
          peer_name: "Minh Anh",
          peer_avatar: null,
          is_incoming: false,
          is_muted: true,
          is_on_hold: false,
          peer_muted: false,
          peer_on_hold: false,
          is_video: false,
          is_camera_enabled: false,
          started_at_ms: Date.now() - 15_000,
          last_error: null,
        },
      });
    });

    await page.waitForSelector('button[aria-label="Bật mic"][aria-pressed="true"]', {
      timeout: 5_000,
    });
  });

  test("auto-resizes from audio pill to video PiP (360x240) and toggles expanded size (520x340)", async () => {
    if (!page) {
      throw new Error("Browser page not initialized");
    }

    await page.evaluate(() => {
      const win = window as PipHarnessWindow;
      win.__pipMock?.emitCoreEvent({
        type: "CallStateChanged",
        payload: {
          phase: "active",
          call_id: 901,
          peer_id: "uid-minh-anh",
          peer_name: "Minh Anh",
          peer_avatar: null,
          is_incoming: false,
          is_muted: false,
          is_on_hold: false,
          peer_muted: false,
          peer_on_hold: false,
          is_video: true,
          is_camera_enabled: true,
          started_at_ms: Date.now() - 20_000,
          last_error: null,
        },
      });
    });

    await page.waitForSelector('main[aria-label="Cửa sổ cuộc gọi video nổi"]', { timeout: 5_000 });

    await page.click('button[aria-label="Mở rộng cửa sổ nổi"]');
    await page.waitForSelector('button[aria-label="Thu gọn cửa sổ nổi"]', { timeout: 5_000 });
    await page.click('button[aria-label="Thu gọn cửa sổ nổi"]');
    await page.waitForSelector('button[aria-label="Mở rộng cửa sổ nổi"]', { timeout: 5_000 });

    const calls = await getRecordedCalls(page);
    expect(
      calls.some(
        (c) => c.cmd === "resize_call_pip_window" && c.args.width === 360 && c.args.height === 240,
      ),
    ).toBe(true);
    expect(
      calls.some(
        (c) => c.cmd === "resize_call_pip_window" && c.args.width === 520 && c.args.height === 340,
      ),
    ).toBe(true);
    expect(calls.some((c) => c.cmd === "subscribe_call_video_stream")).toBe(true);
  });

  test("returns to main window on Escape/button, dispatches EndCall, and auto-closes on idle", async () => {
    if (!page) {
      throw new Error("Browser page not initialized");
    }

    await page.keyboard.press("Escape");
    await page.click('button[aria-label="Thu về cửa sổ chính"]');
    await page.click('button[aria-label="Kết thúc cuộc gọi"]');

    await page.evaluate(() => {
      const win = window as PipHarnessWindow;
      win.__pipMock?.emitCoreEvent({
        type: "CallStateChanged",
        payload: {
          phase: "idle",
          call_id: null,
          peer_id: null,
          peer_name: null,
          peer_avatar: null,
          is_incoming: false,
          is_muted: false,
          is_on_hold: false,
          peer_muted: false,
          peer_on_hold: false,
          is_video: false,
          is_camera_enabled: false,
          started_at_ms: null,
          last_error: null,
        },
      });
    });

    const calls = await getRecordedCalls(page);
    const returnCalls = calls.filter((c) => c.cmd === "return_from_call_pip");
    expect(returnCalls.length).toBeGreaterThanOrEqual(2);
    expect(
      calls.some((c) => {
        const dispatched = c.args.cmd as { type?: string } | undefined;
        return c.cmd === "dispatch_command" && dispatched?.type === "EndCall";
      }),
    ).toBe(true);
    expect(calls.some((c) => c.cmd === "close_call_pip_window")).toBe(true);
  });
});
