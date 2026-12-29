import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { type E2eBrowser, launchE2eBrowser } from "../helpers/browser.helper";
import {
  createFixtureMessage,
  createFixtureThread,
  createLoggedInBootstrapSnapshot,
} from "../helpers/chat-fixtures";
import { clickThreadRow, installTauriMock } from "../helpers/tauri-mock.helper";
import { startViteTestServer, type ViteTestServer } from "../helpers/vite-server.helper";

describe("Desktop UI E2E — Recalled Messages Drawer (#368)", () => {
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

  test("filters recalled messages by thread vs all, blocks unsafe media URLs, and clears dismissed keys", async () => {
    const alice = createFixtureThread("u_alice", "Alice Nguyen", 1_710_000_020_000, [
      createFixtureMessage({
        id: "m_alice_ok",
        sender: "Alice Nguyen",
        text: "Tin nhan binh thuong",
        ts: 1_710_000_010_000,
      }),
      {
        ...createFixtureMessage({
          id: "m_alice_rec",
          sender: "Alice Nguyen",
          text: "Noi dung Alice da thu hoi",
          ts: 1_710_000_020_000,
        }),
        is_recalled: true,
        link_thumb: "javascript:alert(1)",
      },
    ]);

    const bob = createFixtureThread("u_bob", "Bob Tran", 1_710_000_030_000, [
      {
        ...createFixtureMessage({
          id: "m_bob_rec",
          sender: "Bob Tran",
          text: "Noi dung Bob da thu hoi",
          ts: 1_710_000_030_000,
        }),
        is_recalled: true,
      },
    ]);

    const page = await browser!.newPage();
    try {
      await installTauriMock(page, {
        bootstrap: createLoggedInBootstrapSnapshot([alice, bob]),
      });

      await page.goto(server!.baseUrl, { waitUntil: "domcontentloaded" });

      await page.waitForFunction(
        () => document.body.textContent.includes("Alice Nguyen"),
        undefined,
        { timeout: 10_000 },
      );

      // Open Alice's thread so the chat header shows the recalled messages button.
      await clickThreadRow(page, "Alice Nguyen");

      await page.waitForSelector("button[aria-label='Nhật ký tin nhắn đã thu hồi']", {
        timeout: 10_000,
      });
      await page.click("button[aria-label='Nhật ký tin nhắn đã thu hồi']");

      await page.waitForSelector("[role='dialog']", { timeout: 5_000 });
      const initialDialogText = await page.evaluate(
        () => document.querySelector("[role='dialog']")?.textContent ?? "",
      );
      expect(initialDialogText).toContain("Hội thoại này (1)");
      expect(initialDialogText).toContain("Tất cả (2)");
      expect(initialDialogText).toContain("Noi dung Alice da thu hoi");
      expect(initialDialogText).not.toContain("Noi dung Bob da thu hoi");

      // Unsafe javascript: thumbnail must never be rendered as an <img>.
      const hasUnsafeImg = await page.evaluate(() => {
        const imgs = Array.from(document.querySelectorAll("[role='dialog'] img"));
        return imgs.some((img) =>
          (img.getAttribute("src") ?? "").toLowerCase().startsWith("javascript:"),
        );
      });
      expect(hasUnsafeImg).toBe(false);

      // Switch to "Tất cả" tab and verify both recalled entries appear.
      await page.evaluate(() => {
        const tabs = Array.from(document.querySelectorAll("[role='dialog'] [role='tab']"));
        const allTab = tabs.find((el) => el.textContent.includes("Tất cả"));
        if (allTab instanceof HTMLElement) {
          allTab.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true }));
          allTab.dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
          allTab.dispatchEvent(new MouseEvent("mouseup", { bubbles: true }));
          allTab.click();
        }
      });
      await page.waitForFunction(
        () => {
          const text = document.querySelector("[role='dialog']")?.textContent ?? "";
          return (
            text.includes("Noi dung Alice da thu hoi") && text.includes("Noi dung Bob da thu hoi")
          );
        },
        undefined,
        { timeout: 5_000 },
      );

      // Clear all entries and verify persistence in localStorage.
      await page.evaluate(() => {
        const dialog = document.querySelector("[role='dialog']");
        const btn = dialog
          ? Array.from(dialog.querySelectorAll("button")).find(
              (el) => el.textContent.trim() === "Xóa tất cả",
            )
          : null;
        btn?.click();
      });

      await page.waitForFunction(
        () => {
          const text = document.querySelector("[role='dialog']")?.textContent ?? "";
          return (
            text.includes("Hội thoại này (0)") &&
            text.includes("Tất cả (0)") &&
            text.includes("Chưa có tin nhắn đã thu hồi nào trong mục này.")
          );
        },
        undefined,
        { timeout: 5_000 },
      );

      const savedRaw = await page.evaluate(() =>
        window.localStorage.getItem("alolite.recalledLog.dismissedKeys"),
      );
      expect(savedRaw).toContain("u_alice::");
      expect(savedRaw).toContain("u_bob::");
    } finally {
      await page.close();
    }
  }, 30_000);
});
