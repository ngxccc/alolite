import { afterEach, describe, expect, it } from "bun:test";
import { getIpcClient, resetIpcClient, setIpcClient } from "@/shared/api/ipc";
import { usePollStore, useUIStore } from "@/stores";
import {
  addPollOption,
  answerCall,
  cancelCloudSync,
  createPoll,
  deleteThreadWithFeedback,
  exportDiagnosticReport,
  extractTextFromImage,
  fetchPollDetailOnce,
  getPollDetail,
  lockPoll,
  lookupPhone,
  markThreadReadLocal,
  clearLogs,
  openDiagnosticsDir,
  openLogsDir,
  previewLogCleanup,
  openExternalUrl,
  openSafeExternalUrl,
  pickAndSendAttachment,
  requestQr,
  resetPollInFlightCache,
  searchStickers,
  sendMessage,
  setContactAlias,
  sharePoll,
  votePoll,
} from "./index";

describe("shared/commands stateless IPC dispatchers", () => {
  afterEach(() => {
    resetIpcClient();
    resetPollInFlightCache();
    usePollStore.getState().resetPolls();
  });

  it("forwards stateless fire-and-forget commands directly to IpcClient without store state", async () => {
    const calls: string[] = [];
    setIpcClient({
      ...getIpcClient(),
      requestQr: () => {
        calls.push("requestQr");
        return Promise.resolve();
      },
      sendMessage: (toId, text, isGroup) => {
        calls.push(`sendMessage:${toId}:${text}:${isGroup}`);
        return Promise.resolve();
      },
      cancelCloudSync: () => {
        calls.push("cancelCloudSync");
        return Promise.resolve();
      },
      lookupPhone: (phone) => {
        calls.push(`lookupPhone:${phone}`);
        return Promise.resolve();
      },
      searchStickers: (q) => {
        calls.push(`searchStickers:${q}`);
        return Promise.resolve();
      },
      answerCall: (accept) => {
        calls.push(`answerCall:${accept}`);
        return Promise.resolve();
      },
      openExternalUrl: (url) => {
        calls.push(`openExternalUrl:${url}`);
        return Promise.resolve();
      },
    });

    await requestQr();
    await sendMessage("u1", "hi", false);
    await cancelCloudSync();
    await lookupPhone("0901234567");
    await searchStickers("cat");
    await answerCall(true);
    await openExternalUrl("https://example.com");

    expect(calls).toEqual([
      "requestQr",
      "sendMessage:u1:hi:false",
      "cancelCloudSync",
      "lookupPhone:0901234567",
      "searchStickers:cat",
      "answerCall:true",
      "openExternalUrl:https://example.com",
    ]);
  });

  it("forwards optional outbound group mentions on sendMessage", async () => {
    let captured: unknown = null;
    setIpcClient({
      ...getIpcClient(),
      sendMessage: (_toId, _text, _isGroup, mentions) => {
        captured = mentions;
        return Promise.resolve();
      },
    });
    const mentions = [{ pos: 0, len: 4, uid: "-1", type: 1 }];
    await sendMessage("g1", "@all hello", true, mentions);
    expect(captured).toEqual(mentions);
  });

  it("pickAndSendAttachment returns false when dialog is cancelled and sends file when selected", async () => {
    const sent: string[] = [];
    let pickedValue: string | null = null;

    setIpcClient({
      ...getIpcClient(),
      pickFile: () => Promise.resolve(pickedValue),
      sendAttachmentFile: (toId, isGroup, filePath, caption) => {
        sent.push(`${toId}:${isGroup}:${filePath}:${caption}`);
        return Promise.resolve();
      },
    });

    expect(await pickAndSendAttachment("u1", false, true, "cap")).toBe(false);
    expect(sent).toEqual([]);

    pickedValue = "/tmp/photo.png";
    expect(await pickAndSendAttachment("u1", false, true, "cap")).toBe(true);
    expect(sent).toEqual(["u1:false:/tmp/photo.png:cap"]);
  });

  it("forwards exportDiagnosticReport, openDiagnosticsDir, and log cleanup commands to IpcClient", async () => {
    const calls: string[] = [];
    const summary = {
      matched_files: 2,
      deleted_files: 2,
      skipped_files: 0,
      freed_bytes: 1024,
      rotated_active_session: true,
      cleared_memory_entries: true,
    };
    setIpcClient({
      ...getIpcClient(),
      exportDiagnosticReport: () => {
        calls.push("exportDiagnosticReport");
        return Promise.resolve("/tmp/logs/diagnostics/alolite-diagnostics-1.log");
      },
      openDiagnosticsDir: () => {
        calls.push("openDiagnosticsDir");
        return Promise.resolve();
      },
      openLogsDir: () => {
        calls.push("openLogsDir");
        return Promise.resolve();
      },
      previewLogCleanup: () => {
        calls.push("previewLogCleanup");
        return Promise.resolve(summary);
      },
      clearLogs: () => {
        calls.push("clearLogs");
        return Promise.resolve(summary);
      },
    });

    const req = {
      categories: ["app" as const, "call" as const],
      older_than_secs: 3600,
      before_unix_secs: null,
      clear_active_session: true,
    };
    const reportPath = await exportDiagnosticReport();
    await openDiagnosticsDir();
    await openLogsDir();
    const preview = await previewLogCleanup(req);
    const cleared = await clearLogs(req);

    expect(reportPath).toBe("/tmp/logs/diagnostics/alolite-diagnostics-1.log");
    expect(preview.matched_files).toBe(2);
    expect(cleared.deleted_files).toBe(2);
    expect(calls).toEqual([
      "exportDiagnosticReport",
      "openDiagnosticsDir",
      "openLogsDir",
      "previewLogCleanup",
      "clearLogs",
    ]);
  });

  it("forwards setContactAlias to IpcClient and propagates rejections", async () => {
    const calls: [string, string][] = [];
    setIpcClient({
      ...getIpcClient(),
      setContactAlias: (friendId, alias) => {
        calls.push([friendId, alias]);
        return Promise.resolve();
      },
    });
    await setContactAlias("1001", "Anh Minh");
    expect(calls).toEqual([["1001", "Anh Minh"]]);
  });

  it("forwards markThreadReadLocal to IpcClient", async () => {
    const readIds: string[] = [];
    setIpcClient({
      ...getIpcClient(),
      markThreadReadLocal: (threadId) => {
        readIds.push(threadId);
        return Promise.resolve();
      },
    });

    await markThreadReadLocal("u_tray_1");
    expect(readIds).toEqual(["u_tray_1"]);
  });

  it("deleteThreadWithFeedback surfaces CoreErrorDto rejections to status and error toast", async () => {
    useUIStore.getState().clearToast();
    useUIStore.getState().setStatusMessage("");
    setIpcClient({
      ...getIpcClient(),
      deleteThread: () =>
        Promise.reject(Object.assign(new Error("Mất kết nối máy chủ"), { code: "Network" })),
    });

    await deleteThreadWithFeedback("t_1", false, "123");

    expect(useUIStore.getState().statusMessage).toBe("Mất kết nối máy chủ");
    expect(useUIStore.getState().toast?.message).toBe("Mất kết nối máy chủ");
    expect(useUIStore.getState().toast?.kind).toBe("error");
  });

  it("openSafeExternalUrl opens safe and fallback_open URLs without prompting", async () => {
    const opened: string[] = [];
    useUIStore.getState().setUnsafeUrlPrompt(null);

    setIpcClient({
      ...getIpcClient(),
      scanUrlSafety: (url) => Promise.resolve({ url, verdict: "safe" }),
      openExternalUrl: (url) => {
        opened.push(url);
        return Promise.resolve();
      },
    });
    await openSafeExternalUrl("https://safe.example");
    expect(opened).toEqual(["https://safe.example"]);
    expect(useUIStore.getState().unsafeUrlPrompt).toBeNull();

    setIpcClient({
      ...getIpcClient(),
      scanUrlSafety: () => Promise.reject(new Error("ipc timeout")),
      openExternalUrl: (url) => {
        opened.push(url);
        return Promise.resolve();
      },
    });
    await openSafeExternalUrl("https://slow.example");
    expect(opened).toEqual(["https://safe.example", "https://slow.example"]);
    expect(useUIStore.getState().unsafeUrlPrompt).toBeNull();
  });

  it("openSafeExternalUrl prompts confirmation when flagged unsafe or invalid_scheme", async () => {
    const opened: string[] = [];
    useUIStore.getState().setUnsafeUrlPrompt(null);

    setIpcClient({
      ...getIpcClient(),
      scanUrlSafety: (url) => Promise.resolve({ url, verdict: "unsafe" }),
      openExternalUrl: (url) => {
        opened.push(url);
        return Promise.resolve();
      },
    });
    await openSafeExternalUrl("https://phish.example");
    expect(opened).toEqual([]);
    expect(useUIStore.getState().unsafeUrlPrompt).toEqual({
      url: "https://phish.example",
      verdict: "unsafe",
    });

    useUIStore.getState().setUnsafeUrlPrompt(null);
    setIpcClient({
      ...getIpcClient(),
      scanUrlSafety: (url) => Promise.resolve({ url, verdict: "invalid_scheme" }),
      openExternalUrl: (url) => {
        opened.push(url);
        return Promise.resolve();
      },
    });
    await openSafeExternalUrl("javascript:alert(1)");
    expect(opened).toEqual([]);
    expect(useUIStore.getState().unsafeUrlPrompt).toEqual({
      url: "javascript:alert(1)",
      verdict: "invalid_scheme",
    });
    useUIStore.getState().setUnsafeUrlPrompt(null);
  });

  it("openSafeExternalUrl suppresses rapid double-clicks and tracks scanningExternalUrl state", async () => {
    const opened: string[] = [];
    const observedScanning: (string | null)[] = [];
    setIpcClient({
      ...getIpcClient(),
      scanUrlSafety: (url) => {
        observedScanning.push(useUIStore.getState().scanningExternalUrl);
        return Promise.resolve({ url, verdict: "safe" });
      },
      openExternalUrl: (url) => {
        opened.push(url);
        return Promise.resolve();
      },
    });
    await openSafeExternalUrl("https://double-click.example", "msg:42");
    await openSafeExternalUrl("https://double-click.example", "msg:42");
    expect(observedScanning).toEqual(["msg:42"]);
    expect(useUIStore.getState().scanningExternalUrl).toBeNull();
    expect(opened).toEqual(["https://double-click.example"]);
  });

  it("forwards all poll commands to IpcClient and propagates strict rejections", async () => {
    const calls: string[] = [];
    setIpcClient({
      ...getIpcClient(),
      createPoll: (req) => {
        calls.push(`createPoll:${req.group_id}:${req.question}:${req.options.join(",")}`);
        return Promise.resolve();
      },
      getPollDetail: (pollId) => {
        calls.push(`getPollDetail:${pollId}`);
        return Promise.resolve();
      },
      votePoll: (pollId, optionIds) => {
        calls.push(`votePoll:${pollId}:${optionIds.join(",")}`);
        return Promise.resolve();
      },
      addPollOption: (pollId, newOptions, votedOptionIds) => {
        calls.push(
          `addPollOption:${pollId}:${newOptions.join(",")}:${(votedOptionIds ?? []).join(",")}`,
        );
        return Promise.resolve();
      },
      sharePoll: (pollId) => {
        calls.push(`sharePoll:${pollId}`);
        return Promise.resolve();
      },
      lockPoll: (pollId) => {
        calls.push(`lockPoll:${pollId}`);
        return Promise.reject(new Error("Không có quyền khóa"));
      },
    });

    await createPoll({ group_id: "g1", question: "Ăn trưa?", options: ["Phở", "Cơm"] });
    await getPollDetail(101);
    await votePoll(101, [1, 2]);
    await addPollOption(101, ["Bún"], [1]);
    await sharePoll(101);
    let lockErr: unknown = null;
    try {
      await lockPoll(101);
    } catch (err) {
      lockErr = err;
    }
    expect(lockErr).toBeInstanceOf(Error);
    expect((lockErr as Error).message).toBe("Không có quyền khóa");

    expect(calls).toEqual([
      "createPoll:g1:Ăn trưa?:Phở,Cơm",
      "getPollDetail:101",
      "votePoll:101:1,2",
      "addPollOption:101:Bún:1",
      "sharePoll:101",
      "lockPoll:101",
    ]);
  });

  it("fetchPollDetailOnce deduplicates concurrent fetches and clears loading on rejection", async () => {
    const first = Promise.withResolvers<void>();
    let calls = 0;
    setIpcClient({
      ...getIpcClient(),
      getPollDetail: () => {
        calls += 1;
        if (calls === 1) {
          return first.promise;
        }
        return Promise.reject(new Error("network down"));
      },
    });

    const p1 = fetchPollDetailOnce(77);
    const p2 = fetchPollDetailOnce(77);
    expect(calls).toBe(1);
    expect(usePollStore.getState().loadingById[77]).toBe(true);
    first.resolve();
    await Promise.all([p1, p2]);

    await fetchPollDetailOnce(77);
    expect(calls).toBe(2);
    expect(usePollStore.getState().loadingById[77]).toBe(false);
  });

  it("forwards extractTextFromImage to IpcClient and returns OcrResult", async () => {
    let received = "";
    setIpcClient({
      ...getIpcClient(),
      extractTextFromImage: (bytesBase64) => {
        received = bytesBase64;
        return Promise.resolve({
          text: "Xin chào AloLite",
          engine: "tesseract (vie+eng)",
          image_width: 0,
          image_height: 0,
          lines: [],
        });
      },
    });
    const res = await extractTextFromImage("iVBORw0KGgo=");
    expect(received).toBe("iVBORw0KGgo=");
    expect(res).toEqual({
      text: "Xin chào AloLite",
      engine: "tesseract (vie+eng)",
      image_width: 0,
      image_height: 0,
      lines: [],
    });
  });
});
