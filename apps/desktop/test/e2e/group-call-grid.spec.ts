import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { type E2eBrowser, launchE2eBrowser } from "../helpers/browser.helper";
import {
  createFixtureMessage,
  createFixtureThread,
  createLoggedInBootstrapSnapshot,
} from "../helpers/chat-fixtures";
import { emitCoreEvent, installTauriMock } from "../helpers/tauri-mock.helper";
import { startViteTestServer, type ViteTestServer } from "../helpers/vite-server.helper";

describe("Desktop UI E2E — Group Call Grid & Lifecycle Reset", () => {
  let server: ViteTestServer | undefined;
  let browser: E2eBrowser | undefined;

  beforeAll(async () => {
    server = await startViteTestServer();
    browser = await launchE2eBrowser();
  }, 60_000);

  afterAll(async () => {
    await browser?.close();
    await server?.stop();
  });

  test("renders GroupCallGrid participants during active call and clears on idle", async () => {
    const alice = createFixtureThread("u_alice", "Alice Nguyen", 1_710_000_010_000, [
      createFixtureMessage({
        id: "m_group_seed",
        sender: "Alice Nguyen",
        text: "Bắt đầu cuộc gọi nhóm",
        ts: 1_710_000_010_000,
      }),
    ]);

    const page = await browser!.newPage();
    try {
      await installTauriMock(page, {
        bootstrap: createLoggedInBootstrapSnapshot([alice]),
      });
      await page.goto(server!.baseUrl, { waitUntil: "domcontentloaded" });

      await page.waitForFunction(() => document.body.textContent.includes("Alice Nguyen"));

      await emitCoreEvent(page, {
        type: "CallStateChanged",
        payload: {
          phase: "active",
          call_id: 4242,
          peer_id: "g-e2e-1",
          peer_name: "Nhóm Đồ Án",
          peer_avatar: null,
          is_incoming: false,
          is_muted: false,
          is_held: false,
          is_video: false,
          is_camera_enabled: false,
          is_screen_sharing: false,
          peer_muted: false,
          started_at_ms: Date.now() - 3000,
          end_reason: null,
        },
      });

      await page.waitForFunction(
        () => document.body.textContent.includes("Nhóm Đồ Án"),
        undefined,
        { timeout: 5_000 },
      );

      await page.evaluate(async (storeUrl: string) => {
        const mod = (await import(storeUrl)) as {
          useCallStore: {
            getState: () => {
              setGroupParticipants: (list: { id: string; name: string; muted?: boolean }[]) => void;
            };
          };
        };
        mod.useCallStore.getState().setGroupParticipants([
          { id: "u1", name: "Minh Anh", muted: false },
          { id: "u2", name: "Quốc Bảo", muted: true },
          { id: "u3", name: "Lan Chi", muted: false },
        ]);
      }, "/src/stores/index.ts");

      await page.waitForFunction(
        () => {
          const text = document.body.textContent;
          return (
            text.includes("Minh Anh") &&
            text.includes("Quốc Bảo") &&
            text.includes("Lan Chi") &&
            text.includes("Đang tắt mic")
          );
        },
        undefined,
        { timeout: 5_000 },
      );

      const hasThreeColGrid = await page.evaluate(() =>
        Boolean(document.querySelector(".grid.grid-cols-3")),
      );
      expect(hasThreeColGrid).toBe(true);

      await emitCoreEvent(page, {
        type: "CallStateChanged",
        payload: {
          phase: "idle",
          call_id: null,
          peer_id: null,
          peer_name: null,
          peer_avatar: null,
          is_incoming: false,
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

      await page.waitForFunction(() => !document.body.textContent.includes("Quốc Bảo"));

      const remainingParticipants = await page.evaluate(async (storeUrl: string) => {
        const mod = (await import(storeUrl)) as {
          useCallStore: { getState: () => { groupParticipants: unknown[] } };
        };
        return mod.useCallStore.getState().groupParticipants.length;
      }, "/src/stores/index.ts");
      expect(remainingParticipants).toBe(0);
    } finally {
      await page.close();
    }
  }, 30_000);
});
