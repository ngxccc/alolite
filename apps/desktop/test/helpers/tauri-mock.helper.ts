import type { CoreBootstrapSnapshot, CoreEventDto } from "../../src/shared/types/ipc.generated";
import type { E2ePage } from "./browser.helper";

export interface RecordedIpcCall {
  cmd: string;
  args: Record<string, unknown>;
}

export interface TauriMockOptions {
  windowLabel?: string;
  bootstrap?: CoreBootstrapSnapshot;
  responses?: Record<string, unknown>;
}

interface TauriMockWindow extends Window {
  __aloliteMock?: {
    calls: RecordedIpcCall[];
    emitEvent: (eventName: string, payload: unknown) => void;
    clearCalls: () => void;
  };
}

/**
 * Installs a deterministic Tauri v2 runtime mock before the React app boots.
 * Stubs core event/window/opener/dialog plugins and records every IPC invoke call.
 */
export async function installTauriMock(page: E2ePage, options: TauriMockOptions): Promise<void> {
  const windowLabel = options.windowLabel ?? "main";
  const responses: Record<string, unknown> = {
    get_system_theme: "dark",
    take_pending_deep_link: null,
    take_pending_screenshot: null,
    get_saved_accounts: [],
    get_screenshot_shortcut_info: {
      global_shortcut_active: true,
      is_wayland: false,
      compositor: null,
      cli_command: "alolite-desktop --screenshot",
    },
    ...(options.bootstrap ? { bootstrap_state: options.bootstrap } : {}),
    ...options.responses,
  };

  const script = `(() => {
    const callbacks = new Map();
    const listeners = new Map();
    const calls = [];
    const responses = ${JSON.stringify(responses)};
    const label = ${JSON.stringify(windowLabel)};
    let nextCallbackId = 1;

    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = {
      unregisterListener(event, id) {
        const list = listeners.get(event);
        if (!list) return;
        listeners.set(event, list.filter((cbId) => cbId !== id));
      },
    };

    window.__TAURI_INTERNALS__ = {
      metadata: {
        currentWindow: { label },
        currentWebview: { windowLabel: label, label },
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
        if (
          cmd.startsWith("plugin:window|") ||
          cmd.startsWith("plugin:opener|") ||
          cmd.startsWith("plugin:dialog|")
        ) {
          return null;
        }
        calls.push({ cmd, args: JSON.parse(JSON.stringify(args ?? {})) });
        if (Object.prototype.hasOwnProperty.call(responses, cmd)) {
          return JSON.parse(JSON.stringify(responses[cmd]));
        }
        return null;
      },
    };

    window.__aloliteMock = {
      calls,
      clearCalls() {
        calls.length = 0;
      },
      emitEvent(eventName, payload) {
        const list = listeners.get(eventName) ?? [];
        for (const id of list) {
          const fn = callbacks.get(id);
          if (typeof fn === "function") {
            fn({ event: eventName, id, payload });
          }
        }
      },
    };
  })();`;

  await page.addInitScript(script);
}

export async function emitCoreEvent(page: E2ePage, event: CoreEventDto): Promise<void> {
  await page.evaluate((payload) => {
    const win = window as TauriMockWindow;
    win.__aloliteMock?.emitEvent("core-event", payload);
  }, event);
}

export async function getRecordedIpcCalls(page: E2ePage): Promise<RecordedIpcCall[]> {
  return page.evaluate(() => {
    const win = window as TauriMockWindow;
    return win.__aloliteMock?.calls ?? [];
  });
}

export async function waitForInvoke(
  page: E2ePage,
  predicate: (call: RecordedIpcCall) => boolean,
  timeoutMs = 10_000,
): Promise<RecordedIpcCall> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const calls = await getRecordedIpcCalls(page);
    const match = calls.find(predicate);
    if (match) {
      return match;
    }
    await page.waitForFunction(() => true);
  }
  const calls = await getRecordedIpcCalls(page);
  throw new Error(
    `Timed out waiting for IPC call after ${timeoutMs}ms. Recorded commands: ${calls.map((c) => c.cmd).join(", ")}`,
  );
}

export async function clickThreadRow(page: E2ePage, threadName: string): Promise<void> {
  await page.waitForFunction((name: string) => {
    const buttons = Array.from(document.querySelectorAll("button"));
    return buttons.some((btn) => btn.textContent.includes(name));
  }, threadName);

  await page.evaluate((name: string) => {
    const buttons = Array.from(document.querySelectorAll("button"));
    const match = buttons.find((btn) => btn.textContent.includes(name));
    if (!match) {
      throw new Error(`Could not locate thread row button for "${name}"`);
    }
    match.click();
  }, threadName);
}
