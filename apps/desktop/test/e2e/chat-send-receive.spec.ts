import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { type E2eBrowser, launchE2eBrowser } from "../helpers/browser.helper";
import {
  createFixtureMessage,
  createFixtureThread,
  createLoggedInBootstrapSnapshot,
} from "../helpers/chat-fixtures";
import {
  clickThreadRow,
  emitCoreEvent,
  installTauriMock,
  waitForInvoke,
} from "../helpers/tauri-mock.helper";
import { startViteTestServer, type ViteTestServer } from "../helpers/vite-server.helper";

describe("Desktop UI E2E — Send & Live Receive Round-Trip", () => {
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

  test("composes via TipTap, dispatches SendMessage, and reconciles MessageSent + incoming reply", async () => {
    const initialMsg = createFixtureMessage({
      id: "m_alice_seed",
      sender: "Alice Nguyen",
      text: "Tin nhan khoi tao",
      ts: 1_710_000_010_000,
    });
    const alice = createFixtureThread("u_alice", "Alice Nguyen", 1_710_000_010_000, [initialMsg]);

    const page = await browser!.newPage();
    try {
      await installTauriMock(page, {
        bootstrap: createLoggedInBootstrapSnapshot([alice]),
      });
      await page.goto(server!.baseUrl, { waitUntil: "domcontentloaded" });
      await clickThreadRow(page, "Alice Nguyen");

      await page.waitForSelector(".ProseMirror[contenteditable='true']", { timeout: 15_000 });
      await page.click(".ProseMirror[contenteditable='true']");
      await page.keyboard.type("Tin nhan gui tu Playwright E2E");
      await page.keyboard.press("Enter");

      const sendCall = await waitForInvoke(
        page,
        (c) =>
          c.cmd === "dispatch_command" &&
          (c.args.cmd as { type?: string } | undefined)?.type === "SendMessage",
      );
      const sendPayload = (
        sendCall.args.cmd as {
          payload: { to_id: string; text: string; is_group: boolean };
        }
      ).payload;
      expect(sendPayload.to_id).toBe("u_alice");
      expect(sendPayload.text).toBe("Tin nhan gui tu Playwright E2E");
      expect(sendPayload.is_group).toBe(false);

      await emitCoreEvent(page, {
        type: "MessageSent",
        payload: {
          client_message_id: "cli_e2e_1",
          thread_id: "u_alice",
          text: "Tin nhan gui tu Playwright E2E",
          msg_id: "m_alice_sent_1",
        },
      });

      await page.waitForFunction(() =>
        document.body.textContent.includes("Tin nhan gui tu Playwright E2E"),
      );

      const incomingReply = createFixtureMessage({
        id: "m_alice_reply_2",
        sender: "Alice Nguyen",
        text: "Da nhan duoc tin nhan E2E",
        ts: 1_710_000_020_000,
      });
      const updatedAlice = createFixtureThread("u_alice", "Alice Nguyen", 1_710_000_020_000, [
        initialMsg,
        createFixtureMessage({
          id: "m_alice_sent_1",
          sender: "Tôi",
          text: "Tin nhan gui tu Playwright E2E",
          ts: 1_710_000_015_000,
          is_outgoing: true,
        }),
        incomingReply,
      ]);

      await emitCoreEvent(page, {
        type: "ThreadsUpdated",
        payload: { threads: [updatedAlice] },
      });

      await page.waitForFunction(() =>
        document.body.textContent.includes("Da nhan duoc tin nhan E2E"),
      );
    } finally {
      await page.close();
    }
  }, 30_000);
});
