import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { type E2eBrowser, launchE2eBrowser } from "../helpers/browser.helper";
import {
  createFixtureMessage,
  createFixtureThread,
  createLoggedInBootstrapSnapshot,
} from "../helpers/chat-fixtures";
import { emitCoreEvent, getRecordedIpcCalls, installTauriMock } from "../helpers/tauri-mock.helper";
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
        type: "GroupScreenShareChanged",
        payload: {
          group_id: "g-e2e-1",
          call_id: 4242,
          active_sharer_id: "u1",
          active_share_screen_id: "ss-1",
          conflict_sharer_id: null,
        },
      });

      await page.waitForFunction(
        () => document.body.textContent.includes("Đang chia sẻ màn hình"),
        undefined,
        { timeout: 5_000 },
      );

      const badgeCheck = await page.evaluate(() => {
        const tiles = [...document.querySelectorAll(".grid.grid-cols-3 > div")];
        const sharingTiles = tiles.filter((el) => el.textContent.includes("Đang chia sẻ màn hình"));
        return {
          count: sharingTiles.length,
          owner: sharingTiles[0]?.textContent ?? "",
        };
      });
      expect(badgeCheck.count).toBe(1);
      expect(badgeCheck.owner).toContain("Minh Anh");

      // Single-sharer conflict keeps the badge strictly on Minh Anh's tile.
      await emitCoreEvent(page, {
        type: "GroupScreenShareChanged",
        payload: {
          group_id: "g-e2e-1",
          call_id: 4242,
          active_sharer_id: "u1",
          active_share_screen_id: "ss-1",
          conflict_sharer_id: "u2",
        },
      });

      const conflictCheck = await page.evaluate(async (storeUrl: string) => {
        const mod = (await import(storeUrl)) as {
          useCallStore: {
            getState: () => {
              groupScreenShare: {
                active_sharer_id?: string | null;
                conflict_sharer_id?: string | null;
              } | null;
            };
          };
        };
        const tiles = [...document.querySelectorAll(".grid.grid-cols-3 > div")];
        const sharingCount = tiles.filter((el) =>
          el.textContent.includes("Đang chia sẻ màn hình"),
        ).length;
        return {
          sharingCount,
          active: mod.useCallStore.getState().groupScreenShare?.active_sharer_id,
          conflict: mod.useCallStore.getState().groupScreenShare?.conflict_sharer_id,
        };
      }, "/src/stores/index.ts");
      expect(conflictCheck.sharingCount).toBe(1);
      expect(conflictCheck.active).toBe("u1");
      expect(conflictCheck.conflict).toBe("u2");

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

      const remainingState = await page.evaluate(async (storeUrl: string) => {
        const mod = (await import(storeUrl)) as {
          useCallStore: {
            getState: () => { groupParticipants: unknown[]; groupScreenShare: unknown };
          };
        };
        const s = mod.useCallStore.getState();
        return {
          participants: s.groupParticipants.length,
          groupScreenShare: s.groupScreenShare,
        };
      }, "/src/stores/index.ts");
      expect(remainingState.participants).toBe(0);
      expect(remainingState.groupScreenShare).toBeNull();
    } finally {
      await page.close();
    }
  }, 30_000);

  test("drives GroupCallGrid participants directly from GroupCallStateChanged core events", async () => {
    const alice = createFixtureThread("u_alice", "Alice Nguyen", 1_710_000_010_000, [
      createFixtureMessage({
        id: "m_group_sfu_seed",
        sender: "Alice Nguyen",
        text: "Bắt đầu gọi nhóm SFU",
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
          call_id: 9090,
          peer_id: "g-sfu-1",
          peer_name: "Team SFU",
          peer_avatar: null,
          is_incoming: false,
          is_muted: false,
          is_held: false,
          is_video: false,
          is_camera_enabled: false,
          is_screen_sharing: false,
          peer_muted: false,
          started_at_ms: Date.now() - 2000,
          end_reason: null,
        },
      });

      await emitCoreEvent(page, {
        type: "GroupCallStateChanged",
        payload: {
          phase: "joined",
          group_id: "g-sfu-1",
          call_id: 9090,
          is_video: false,
          participants: [
            {
              id: "u1",
              name: "Trọng Hiếu",
              avatar_url: null,
              muted: false,
              video_enabled: false,
              is_sharing_screen: false,
            },
            {
              id: "u2",
              name: "Khánh Linh",
              avatar_url: null,
              muted: true,
              video_enabled: false,
              is_sharing_screen: false,
            },
          ],
        },
      });

      await page.waitForFunction(
        () => {
          const text = document.body.textContent;
          return (
            text.includes("Trọng Hiếu") &&
            text.includes("Khánh Linh") &&
            text.includes("Đang tắt mic")
          );
        },
        undefined,
        { timeout: 5_000 },
      );

      // Participant leaves and remaining peer stays rendered.
      await emitCoreEvent(page, {
        type: "GroupCallStateChanged",
        payload: {
          phase: "joined",
          group_id: "g-sfu-1",
          call_id: 9090,
          is_video: false,
          participants: [
            {
              id: "u1",
              name: "Trọng Hiếu",
              avatar_url: null,
              muted: false,
              video_enabled: false,
              is_sharing_screen: false,
            },
          ],
        },
      });

      await page.waitForFunction(
        () =>
          document.body.textContent.includes("Trọng Hiếu") &&
          !document.body.textContent.includes("Khánh Linh"),
        undefined,
        { timeout: 5_000 },
      );

      // Group call returns to idle -> grid clears cleanly.
      await emitCoreEvent(page, {
        type: "GroupCallStateChanged",
        payload: {
          phase: "idle",
          group_id: null,
          call_id: null,
          is_video: false,
          participants: [],
        },
      });

      await page.waitForFunction(
        () => !document.body.textContent.includes("Trọng Hiếu"),
        undefined,
        {
          timeout: 5_000,
        },
      );
    } finally {
      await page.close();
    }
  }, 30_000);

  test("dispatches StartGroupCall and LeaveGroupCall IPC payloads through Tauri mock", async () => {
    const alice = createFixtureThread("u_alice", "Alice Nguyen", 1_710_000_010_000, [
      createFixtureMessage({
        id: "m_group_ipc",
        sender: "Alice Nguyen",
        text: "Test group call IPC",
        ts: 1_710_000_010_000,
      }),
    ]);

    const page = await browser!.newPage();
    try {
      await installTauriMock(page, {
        bootstrap: createLoggedInBootstrapSnapshot([alice]),
      });
      await page.goto(server!.baseUrl, { waitUntil: "domcontentloaded" });
      await page.waitForFunction(
        () => document.body.textContent.includes("Alice Nguyen"),
        undefined,
        { timeout: 10_000 },
      );

      await page.evaluate(async () => {
        const ipcPath = "/src/shared/api/ipc.ts";
        const mod = (await import(ipcPath)) as {
          ipc: {
            startGroupCall: (
              groupId: string,
              callId: number,
              memberIds: string[],
              isVideo?: boolean,
            ) => Promise<void>;
            leaveGroupCall: (groupId: string, callId: number) => Promise<void>;
          };
        };
        await mod.ipc.startGroupCall("g-e2e-1", 4242, ["u1", "u2"], true);
        await mod.ipc.leaveGroupCall("g-e2e-1", 4242);
      });

      const calls = await getRecordedIpcCalls(page);
      const groupCalls = calls.filter(
        (call) =>
          call.cmd === "dispatch_command" &&
          typeof call.args.cmd === "object" &&
          call.args.cmd !== null &&
          ((call.args.cmd as { type?: string }).type === "StartGroupCall" ||
            (call.args.cmd as { type?: string }).type === "LeaveGroupCall"),
      );

      expect(groupCalls).toEqual([
        {
          cmd: "dispatch_command",
          args: {
            cmd: {
              type: "StartGroupCall",
              payload: {
                group_id: "g-e2e-1",
                call_id: 4242,
                member_ids: ["u1", "u2"],
                is_video: true,
              },
            },
          },
        },
        {
          cmd: "dispatch_command",
          args: {
            cmd: {
              type: "LeaveGroupCall",
              payload: {
                group_id: "g-e2e-1",
                call_id: 4242,
              },
            },
          },
        },
      ]);
    } finally {
      await page.close();
    }
  }, 30_000);
});
