import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { type E2eBrowser, launchE2eBrowser } from "../helpers/browser.helper";
import {
  createFixtureMessage,
  createFixtureThread,
  createLoggedInBootstrapSnapshot,
} from "../helpers/chat-fixtures";
import { clickThreadRow, installTauriMock, waitForInvoke } from "../helpers/tauri-mock.helper";
import { startViteTestServer, type ViteTestServer } from "../helpers/vite-server.helper";

describe("Desktop UI E2E — Boot Hydration & Thread Switching", () => {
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

  test("hydrates logged-in sidebar threads and switches active thread via IPC", async () => {
    const alice = createFixtureThread("u_alice", "Alice Nguyen", 1_710_000_010_000, [
      createFixtureMessage({
        id: "m_alice_1",
        sender: "Alice Nguyen",
        text: "Chao Alice tu E2E",
        ts: 1_710_000_010_000,
      }),
    ]);
    const bob = createFixtureThread("u_bob", "Bob Tran", 1_710_000_005_000, [
      createFixtureMessage({
        id: "m_bob_1",
        sender: "Bob Tran",
        text: "Hen gap o quan ca phe",
        ts: 1_710_000_005_000,
      }),
    ]);

    const page = await browser!.newPage();
    try {
      await installTauriMock(page, {
        bootstrap: createLoggedInBootstrapSnapshot([alice, bob]),
      });
      await page.goto(server!.baseUrl, { waitUntil: "domcontentloaded" });

      await page.waitForFunction(() => {
        const text = document.body.textContent;
        return (
          text.includes("Alice Nguyen") &&
          text.includes("Bob Tran") &&
          text.includes("Chao Alice tu E2E")
        );
      });

      const bootstrapCall = await waitForInvoke(page, (c) => c.cmd === "bootstrap_state");
      expect(bootstrapCall.cmd).toBe("bootstrap_state");

      await clickThreadRow(page, "Bob Tran");

      await page.waitForFunction(() => {
        const selected = document.querySelector("button[aria-current='true']");
        return Boolean(selected?.textContent.includes("Bob Tran"));
      });

      const switchCall = await waitForInvoke(
        page,
        (c) =>
          (c.cmd === "set_active_thread" && c.args.threadId === "u_bob") ||
          (c.cmd === "dispatch_command" &&
            (c.args.cmd as { type?: string; payload?: { group_id?: string } } | undefined)?.type ===
              "LoadGroupHistory" &&
            (c.args.cmd as { payload?: { group_id?: string } }).payload?.group_id === "u_bob"),
      );
      expect(switchCall).toBeDefined();

      await page.waitForFunction(() => document.body.textContent.includes("Hen gap o quan ca phe"));
    } finally {
      await page.close();
    }
  }, 30_000);
});
