import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { type E2eBrowser, launchE2eBrowser } from "../helpers/browser.helper";
import {
  createFixtureMessage,
  createFixtureThread,
  createLoggedInBootstrapSnapshot,
} from "../helpers/chat-fixtures";
import { installTauriMock } from "../helpers/tauri-mock.helper";
import { startViteTestServer, type ViteTestServer } from "../helpers/vite-server.helper";

describe("Desktop UI E2E — Chat Wallpaper Settings (#333)", () => {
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

  test("selects a wallpaper preset, persists it, and resets to default", async () => {
    const alice = createFixtureThread("u_alice", "Alice Nguyen", 1_710_000_010_000, [
      createFixtureMessage({
        id: "m_alice_1",
        sender: "Alice Nguyen",
        text: "Xin chao Alice",
        ts: 1_710_000_010_000,
      }),
    ]);

    const page = await browser!.newPage();
    try {
      await installTauriMock(page, {
        bootstrap: createLoggedInBootstrapSnapshot([alice]),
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

      await page.waitForFunction(() => document.body.textContent.includes("Giao diện"), undefined, {
        timeout: 5_000,
      });
      await page.click("[role='tab']:has-text('Giao diện')");

      await page.waitForFunction(
        () => {
          const text = document.body.textContent;
          return text.includes("Hình nền cuộc trò chuyện") && text.includes("Đại dương");
        },
        undefined,
        { timeout: 5_000 },
      );

      // Select the "Đại dương" preset and verify localStorage updates.
      await page.evaluate(() => {
        const btn = Array.from(document.querySelectorAll("button")).find((el) =>
          el.textContent.includes("Đại dương"),
        );
        btn?.click();
      });

      await page.waitForFunction(
        () => {
          const raw = window.localStorage.getItem("alolite.appearance.chatWallpapers");
          return typeof raw === "string" && raw.includes('"presetId":"ocean"');
        },
        undefined,
        { timeout: 5_000 },
      );

      // Reset wallpaper back to default using the section's "Đặt lại" button.
      await page.evaluate(() => {
        const heading = Array.from(document.querySelectorAll("h2,h3,h4,span,div")).find(
          (el) =>
            el.childElementCount === 0 && el.textContent.trim() === "Hình nền cuộc trò chuyện",
        );
        let container: HTMLElement | null = heading instanceof HTMLElement ? heading : null;
        while (container) {
          const resetBtn = Array.from(container.querySelectorAll("button")).find(
            (b) => b.textContent.trim() === "Đặt lại" && !b.disabled,
          );
          if (resetBtn) {
            resetBtn.click();
            return;
          }
          container = container.parentElement;
        }
      });

      await page.waitForFunction(
        () => {
          const raw = window.localStorage.getItem("alolite.appearance.chatWallpapers");
          return typeof raw === "string" && raw.includes('"presetId":"default"');
        },
        undefined,
        { timeout: 5_000 },
      );

      const savedRaw = await page.evaluate(() =>
        window.localStorage.getItem("alolite.appearance.chatWallpapers"),
      );
      expect(savedRaw).toContain('"presetId":"default"');
    } finally {
      await page.close();
    }
  }, 30_000);
});
