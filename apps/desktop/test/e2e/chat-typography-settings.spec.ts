import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { type E2eBrowser, launchE2eBrowser } from "../helpers/browser.helper";
import {
  createFixtureMessage,
  createFixtureThread,
  createLoggedInBootstrapSnapshot,
} from "../helpers/chat-fixtures";
import { installTauriMock } from "../helpers/tauri-mock.helper";
import { startViteTestServer, type ViteTestServer } from "../helpers/vite-server.helper";

describe("Desktop UI E2E — Chat Typography Settings (#339)", () => {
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

  test("applies saved typography CSS vars on boot and persists font family changes", async () => {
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
      });

      await page.addInitScript(() => {
        if (!window.location.protocol.startsWith("http")) return;
        window.localStorage.setItem(
          "alolite.appearance.chatTypography",
          JSON.stringify({
            fontFamilyId: "mono",
            fontSizePx: 18,
            translateTargetLang: "en",
          }),
        );
      });

      await page.goto(server!.baseUrl, { waitUntil: "domcontentloaded" });

      await page.waitForFunction(
        () => {
          const rootStyle = document.documentElement.style;
          return (
            rootStyle.getPropertyValue("--alolite-chat-font-size") === "18px" &&
            rootStyle.getPropertyValue("--alolite-chat-font-family").includes("monospace")
          );
        },
        undefined,
        { timeout: 10_000 },
      );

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
          return (
            text.includes("Phông chữ chat") &&
            text.includes("18") &&
            text.includes("Xem trước: Tiếng Việt rõ nét")
          );
        },
        undefined,
        { timeout: 5_000 },
      );

      // Reset to default and verify CSS vars & localStorage update.
      await page.evaluate(() => {
        const allButtons = Array.from(document.querySelectorAll("button"));
        const resetBtn = allButtons.find((b) => b.textContent.trim() === "Đặt lại" && !b.disabled);
        resetBtn?.click();
      });

      await page.waitForFunction(
        () =>
          document.documentElement.style.getPropertyValue("--alolite-chat-font-size") === "14px",
        undefined,
        { timeout: 5_000 },
      );

      const savedRaw = await page.evaluate(() =>
        window.localStorage.getItem("alolite.appearance.chatTypography"),
      );
      expect(savedRaw).toContain('"fontFamilyId":"inter"');
      expect(savedRaw).toContain('"fontSizePx":14');
    } finally {
      await page.close();
    }
  }, 30_000);
});
