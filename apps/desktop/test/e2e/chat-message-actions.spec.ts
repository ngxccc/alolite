import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { type E2eBrowser, launchE2eBrowser } from "../helpers/browser.helper";
import {
  createFixtureMessage,
  createFixtureThread,
  createLoggedInBootstrapSnapshot,
} from "../helpers/chat-fixtures";
import { clickThreadRow, emitCoreEvent, installTauriMock } from "../helpers/tauri-mock.helper";
import { startViteTestServer, type ViteTestServer } from "../helpers/vite-server.helper";

describe("Desktop UI E2E — Live Message Actions (React, Recall, Delete)", () => {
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

  test("reflects Reacted, MessageRecalled, and MessageDeleted CoreEventDto updates in timeline", async () => {
    const incomingMsg = createFixtureMessage({
      id: "m_alice_in",
      sender: "Alice Nguyen",
      text: "Tin nhan se bi xoa",
      ts: 1_710_000_010_000,
      is_outgoing: false,
    });
    const outgoingMsg = createFixtureMessage({
      id: "m_alice_out",
      sender: "Tôi",
      text: "Tin nhan se bi thu hoi",
      ts: 1_710_000_015_000,
      is_outgoing: true,
    });
    const alice = createFixtureThread("u_alice", "Alice Nguyen", 1_710_000_015_000, [
      incomingMsg,
      outgoingMsg,
    ]);

    const page = await browser!.newPage();
    try {
      await installTauriMock(page, {
        bootstrap: createLoggedInBootstrapSnapshot([alice]),
      });
      await page.goto(server!.baseUrl, { waitUntil: "domcontentloaded" });
      await clickThreadRow(page, "Alice Nguyen");

      await page.waitForFunction(() => {
        const text = document.body.textContent;
        return text.includes("Tin nhan se bi xoa") && text.includes("Tin nhan se bi thu hoi");
      });

      await emitCoreEvent(page, {
        type: "Reacted",
        payload: {
          thread_id: "u_alice",
          msg_id: "m_alice_in",
          ts: incomingMsg.ts,
          reaction: "/-heart",
        },
      });

      await page.waitForFunction(() => {
        const text = document.body.textContent;
        return text.includes("❤️") || text.includes("❤") || text.includes("/-heart");
      });

      await emitCoreEvent(page, {
        type: "MessageRecalled",
        payload: {
          thread_id: "u_alice",
          msg_id: "m_alice_out",
          ts: outgoingMsg.ts,
        },
      });

      await page.waitForFunction(
        () => !document.body.textContent.includes("Tin nhan se bi thu hoi"),
      );

      await emitCoreEvent(page, {
        type: "MessageDeleted",
        payload: {
          thread_id: "u_alice",
          msg_id: "m_alice_in",
          ts: incomingMsg.ts,
        },
      });

      await page.waitForFunction(() => !document.body.textContent.includes("Tin nhan se bi xoa"));

      const remainingText = await page.evaluate(() => document.body.textContent);
      expect(remainingText).not.toContain("Tin nhan se bi thu hoi");
      expect(remainingText).not.toContain("Tin nhan se bi xoa");
    } finally {
      await page.close();
    }
  }, 30_000);
});
