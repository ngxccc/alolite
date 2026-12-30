import { afterEach, beforeEach, describe, expect, it, mock } from "bun:test";
import {
  getIpcClient,
  resetIpcClient,
  setIpcClient,
  type CapturedScreenshot,
} from "@/shared/api/ipc";
import type { Thread } from "@/shared/types/ipc.generated";
import {
  resetAccountSession,
  canAttachScreenshotToChat,
  stageCapturedScreenshot,
  triggerRegionScreenshot,
  useAuthStore,
  useChatStore,
  useUIStore,
} from "@/stores";

const SAMPLE_PNG_BASE64 =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

function makeThread(overrides?: Partial<Thread>): Thread {
  return {
    id: "t1",
    name: "Test Thread",
    is_group: false,
    avatar: "",
    preview: "hello",
    time: "10:00",
    last_ts: 1700000000,
    messages: [],
    unread: {
      unread_ids: [],
      mention_ids: [],
      marked_unread: false,
      muted: false,
      muted_until: null,
    },
    presentation: {
      pinned: false,
      muted: false,
      hidden: false,
      archived: false,
      members: [],
      label_id: null,
    },
    ...overrides,
  } as Thread;
}

describe("screenshot staging and attachment store lifecycle (QC-1, QC-2, QC-5)", () => {
  const revokedUrls: string[] = [];
  const origCreate = URL.createObjectURL;
  const origRevoke = URL.revokeObjectURL;
  let blobSeq = 0;

  beforeEach(() => {
    revokedUrls.length = 0;
    blobSeq = 0;
    URL.createObjectURL = () => `blob:alolite-test-${++blobSeq}`;
    URL.revokeObjectURL = (url: string) => {
      revokedUrls.push(url);
    };
    resetAccountSession();
    useUIStore.getState().clearToast();
    useAuthStore.getState().setLoggedIn({ uin: "1001", displayName: "Tester", avatar: null });
    useChatStore.getState().setThreads([makeThread()]);
    useChatStore.getState().selectThread("t1");
  });

  afterEach(() => {
    resetIpcClient();
    resetAccountSession();
    URL.createObjectURL = origCreate;
    URL.revokeObjectURL = origRevoke;
  });

  it("stages valid base64 PNG into pendingAttachment and switches activeSection to chat", () => {
    useUIStore.getState().setActiveSection("contacts");
    const ok = stageCapturedScreenshot({
      file_name: "screenshot_123.png",
      bytes_base64: SAMPLE_PNG_BASE64,
    });

    expect(ok).toBe(true);
    expect(useUIStore.getState().activeSection).toBe("chat");
    const staged = useChatStore.getState().pendingAttachment;
    expect(staged).not.toBeNull();
    expect(staged?.fileName).toBe("screenshot_123.png");
    expect(staged?.previewUrl).toBe("blob:alolite-test-1");
    expect(staged?.bytes.length).toBeGreaterThan(0);
    expect(useChatStore.getState().annotationEditorOpen).toBe(true);
  });

  it("stages screenshot for edit/save even when logged out or no thread selected, while canAttachScreenshotToChat stays false", () => {
    useUIStore.getState().setActiveSection("contacts");
    useAuthStore.getState().setLoggedOut();
    expect(canAttachScreenshotToChat()).toBe(false);
    expect(stageCapturedScreenshot({ file_name: "s1.png", bytes_base64: SAMPLE_PNG_BASE64 })).toBe(
      true,
    );
    expect(useUIStore.getState().activeSection).toBe("contacts");
    expect(useChatStore.getState().annotationEditorOpen).toBe(true);

    useAuthStore.getState().setLoggedIn({ uin: "1001", displayName: "Tester", avatar: null });
    useChatStore.getState().selectThread(null);
    expect(canAttachScreenshotToChat()).toBe(false);
    expect(stageCapturedScreenshot({ file_name: "s2.png", bytes_base64: SAMPLE_PNG_BASE64 })).toBe(
      true,
    );

    useChatStore.getState().setThreads([
      makeThread({
        id: "g1",
        is_group: true,
        preview: "Chỉ trưởng/phó nhóm mới được gửi tin nhắn",
      }),
    ]);
    useChatStore.getState().selectThread("g1");
    expect(canAttachScreenshotToChat()).toBe(false);
  });

  it("revokes blob URLs on replace, clear, and resetChatSession while skipping non-blob URLs", () => {
    useChatStore.getState().setPendingAttachment({
      fileName: "first.png",
      bytes: new Uint8Array([1, 2]),
      previewUrl: "blob:alolite-first",
    });
    useChatStore.getState().setPendingAttachment({
      fileName: "second.png",
      bytes: new Uint8Array([3, 4]),
      previewUrl: "blob:alolite-second",
    });
    expect(revokedUrls).toEqual(["blob:alolite-first"]);

    useChatStore.getState().clearPendingAttachment();
    expect(revokedUrls).toEqual(["blob:alolite-first", "blob:alolite-second"]);

    useChatStore.getState().setPendingAttachment({
      fileName: "third.png",
      bytes: new Uint8Array([5]),
      previewUrl: "blob:alolite-third",
    });
    useChatStore.getState().resetChatSession();
    expect(revokedUrls).toEqual([
      "blob:alolite-first",
      "blob:alolite-second",
      "blob:alolite-third",
    ]);

    useChatStore.getState().setPendingAttachment({
      fileName: "non-blob.txt",
      bytes: new Uint8Array([6]),
      previewUrl: "",
    });
    useChatStore.getState().clearPendingAttachment();
    expect(revokedUrls).toHaveLength(3);
  });

  it("handles cancelled capture silently and suppresses overlapping capture calls", async () => {
    let resolveCapture: ((val: CapturedScreenshot | null) => void) | undefined;
    const captureMock = mock(
      () =>
        new Promise<CapturedScreenshot | null>((resolve) => {
          resolveCapture = resolve;
        }),
    );
    const base = getIpcClient();
    setIpcClient({
      ...base,
      captureRegionScreenshot: captureMock,
    });

    const first = triggerRegionScreenshot({ delayMs: 0 });
    const second = triggerRegionScreenshot({ delayMs: 0 });
    expect(await second).toBe(false);
    expect(captureMock).toHaveBeenCalledTimes(1);
    expect(useChatStore.getState().screenshotCapturing).toBe(true);

    resolveCapture?.(null);
    expect(await first).toBe(false);
    expect(useChatStore.getState().screenshotCapturing).toBe(false);
    expect(useChatStore.getState().pendingAttachment).toBeNull();
    expect(useUIStore.getState().toast).toBeNull();
  });

  it("selectThread and removeThreadLocal revoke blob URL and clear pendingAttachment", () => {
    const t2 = makeThread({ id: "t2", name: "Bob" });
    useChatStore.getState().setThreads([makeThread(), t2]);
    useChatStore.getState().selectThread("t1");
    expect(
      stageCapturedScreenshot({ file_name: "first.png", bytes_base64: SAMPLE_PNG_BASE64 }),
    ).toBe(true);
    const firstUrl = useChatStore.getState().pendingAttachment?.previewUrl;
    expect(firstUrl).toBeDefined();

    useChatStore.getState().selectThread("t2");
    expect(useChatStore.getState().pendingAttachment).toBeNull();
    expect(revokedUrls).toContain(firstUrl!);

    expect(
      stageCapturedScreenshot({ file_name: "second.png", bytes_base64: SAMPLE_PNG_BASE64 }),
    ).toBe(true);
    const secondUrl = useChatStore.getState().pendingAttachment?.previewUrl;
    useChatStore.getState().removeThreadLocal("t2");
    expect(useChatStore.getState().pendingAttachment).toBeNull();
    expect(revokedUrls).toContain(secondUrl!);
  });
});
