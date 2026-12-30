import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { type E2eBrowser, launchE2eBrowser } from "../helpers/browser.helper";
import {
  createFixtureMessage,
  createFixtureThread,
  createLoggedInBootstrapSnapshot,
} from "../helpers/chat-fixtures";
import { installTauriMock } from "../helpers/tauri-mock.helper";
import { startViteTestServer, type ViteTestServer } from "../helpers/vite-server.helper";

describe("Desktop UI E2E — Userscripts & Custom CSS Manager (#369)", () => {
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

  test("syncs enabled CSS on boot, flags unsafe URLs, disables JS switches, and turns off all CSS", async () => {
    const alice = createFixtureThread("u_alice", "Alice Nguyen", 1_710_000_010_000, [
      createFixtureMessage({
        id: "m_alice_1",
        sender: "Alice Nguyen",
        text: "Hello CSS test",
        ts: 1_710_000_010_000,
      }),
    ]);

    const page = await browser!.newPage();
    try {
      await installTauriMock(page, {
        bootstrap: createLoggedInBootstrapSnapshot([alice]),
        responses: {
          get_autoreply_rules: [],
          get_storage_usage: {
            database_bytes: 0,
            media_cache_bytes: 0,
            rendered_cache_bytes: 0,
            logs_bytes: 0,
          },
          get_screenshot_shortcut_info: null,
        },
      });

      await page.addInitScript(() => {
        if (!window.location.protocol.startsWith("http")) return;
        window.localStorage.setItem(
          "alolite.extensions.items",
          JSON.stringify([
            {
              id: "css-ext-1",
              kind: "css",
              fileName: "theme.css",
              name: "Custom Theme",
              version: "1.0.0",
              description: "Theme with external url",
              author: "Tester",
              enabled: true,
              source: "body { background-image: url('https://evil.example/bg.png'); }",
              addedAt: 1_710_000_000_000,
            },
            {
              id: "js-ext-1",
              kind: "userscript",
              fileName: "demo.user.js",
              name: "Demo Script",
              version: "2.0.0",
              description: "Sample userscript",
              author: "Tester",
              enabled: false,
              source: "// ==UserScript==\n// @name Demo Script\n// ==/UserScript==",
              addedAt: 1_710_000_000_000,
            },
          ]),
        );
      });

      await page.goto(server!.baseUrl, { waitUntil: "domcontentloaded" });

      // Enabled custom CSS must be synced into document.head on app boot.
      await page.waitForFunction(
        () => {
          const styleEl = document.head.querySelector("style[data-alolite-ext='css-ext-1']");
          return Boolean(styleEl?.textContent.includes("evil.example/bg.png"));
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

      await page.waitForFunction(() => document.body.textContent.includes("Tiện ích"), undefined, {
        timeout: 5_000,
      });
      await page.click("[role='tab']:has-text('Tiện ích')");

      await page.waitForFunction(
        () => {
          const text = document.body.textContent;
          return (
            text.includes("Userscripts & CSS tùy chỉnh") &&
            text.includes("Custom Theme") &&
            text.includes("URL ngoài") &&
            text.includes("Demo Script") &&
            text.includes("Chưa chạy")
          );
        },
        undefined,
        { timeout: 5_000 },
      );

      // Userscript toggle must remain disabled.
      const jsSwitchDisabled = await page.evaluate(() => {
        const el = document.querySelector<HTMLElement>(
          "[aria-label='Demo Script (chưa hỗ trợ chạy JS)']",
        );
        if (!el) return false;
        return el.hasAttribute("disabled") || el.getAttribute("aria-disabled") === "true";
      });
      expect(jsSwitchDisabled).toBe(true);

      // Click "Tắt tất cả CSS" and verify the injected <style> is removed and persisted.
      await page.evaluate(() => {
        const btn = Array.from(document.querySelectorAll("button")).find(
          (el) => el.textContent.trim() === "Tắt tất cả CSS",
        );
        btn?.click();
      });

      await page.waitForFunction(
        () => document.head.querySelector("style[data-alolite-ext='css-ext-1']") === null,
        undefined,
        { timeout: 5_000 },
      );

      const savedRaw = await page.evaluate(() =>
        window.localStorage.getItem("alolite.extensions.items"),
      );
      expect(savedRaw).toContain('"enabled":false');
    } finally {
      await page.close();
    }
  }, 30_000);
});
