import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { type E2eBrowser, launchE2eBrowser } from "../helpers/browser.helper";
import {
  createFixtureMessage,
  createFixtureThread,
  createLoggedInBootstrapSnapshot,
} from "../helpers/chat-fixtures";
import { installTauriMock } from "../helpers/tauri-mock.helper";
import { startViteTestServer, type ViteTestServer } from "../helpers/vite-server.helper";

describe("Desktop UI E2E — Custom Ringtone Settings (#338)", () => {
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

  test("renders saved custom ringtone in Call settings and resets to default", async () => {
    const alice = createFixtureThread("u_alice", "Alice Nguyen", 1_710_000_010_000, [
      createFixtureMessage({
        id: "m_alice_1",
        sender: "Alice Nguyen",
        text: "Chao Alice",
        ts: 1_710_000_010_000,
      }),
    ]);

    const page = await browser!.newPage();
    try {
      await installTauriMock(page, {
        bootstrap: createLoggedInBootstrapSnapshot([alice]),
        responses: {
          list_audio_devices: { inputs: [], outputs: [] },
        },
      });

      await page.addInitScript(() => {
        if (!window.location.protocol.startsWith("http")) return;
        window.localStorage.setItem(
          "alolite.call.customRingtones",
          JSON.stringify({
            ringtone: {
              fileName: "morning-chime.wav",
              dataUrl: "data:audio/wav;base64,UklGRg==",
            },
            ringback: null,
          }),
        );
      });

      await page.goto(server!.baseUrl, { waitUntil: "domcontentloaded" });

      await page.waitForSelector("button[aria-label='Cài đặt']", { timeout: 10_000 });
      await page.click("button[aria-label='Cài đặt']");
      await page.waitForSelector("[role='menuitem']", { timeout: 5_000 });
      await page.evaluate(() => {
        const items = Array.from(document.querySelectorAll("[role='menuitem']"));
        const settingsItem = items.find((el) => el.textContent.trim() === "Cài đặt");
        if (settingsItem instanceof HTMLElement) settingsItem.click();
      });

      await page.waitForSelector("[role='tab']:has-text('Cuộc gọi')", { timeout: 5_000 });
      await page.click("[role='tab']:has-text('Cuộc gọi')");

      await page.waitForFunction(
        () => {
          const text = document.body.textContent;
          return (
            text.includes("Tệp nhạc chuông tùy chỉnh") &&
            text.includes("morning-chime.wav") &&
            text.includes("Tệp nhạc chờ cuộc gọi đi")
          );
        },
        undefined,
        { timeout: 5_000 },
      );

      await page.click("button[aria-label='Đặt lại Tệp nhạc chuông tùy chỉnh về mặc định']");

      await page.waitForFunction(
        () => {
          const text = document.body.textContent;
          return !text.includes("morning-chime.wav") && text.includes("Mặc định (âm tổng hợp)");
        },
        undefined,
        { timeout: 5_000 },
      );

      const savedRaw = await page.evaluate(() =>
        window.localStorage.getItem("alolite.call.customRingtones"),
      );
      expect(savedRaw).toContain('"ringtone":null');
    } finally {
      await page.close();
    }
  }, 30_000);
});
