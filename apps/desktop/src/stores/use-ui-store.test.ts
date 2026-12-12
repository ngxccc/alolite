import { afterEach, describe, expect, it, mock } from "bun:test";
import { getIpcClient, resetIpcClient, setIpcClient, type IpcClient } from "@/shared/api/ipc";
import { deleteThreadWithFeedback, openSafeExternalUrl, useUIStore } from "./use-ui-store";

function installMockIpc(overrides: Partial<IpcClient>) {
  setIpcClient({
    ...getIpcClient(),
    ...overrides,
  });
}

describe("useUIStore external URL and thread feedback flows", () => {
  afterEach(() => {
    resetIpcClient();
    useUIStore.setState({
      unsafeUrlPrompt: null,
      scanningExternalUrl: null,
      toast: null,
    });
  });

  it("deleteThreadWithFeedback surfaces CoreErrorDto rejections to status and error toast", async () => {
    const deleteThread = mock(() => Promise.resolve());
    deleteThread.mockRejectedValueOnce({ code: "Network", message: "Mất kết nối máy chủ" });
    installMockIpc({ deleteThread });
    useUIStore.getState().setStatusMessage("");
    useUIStore.getState().clearToast();

    await deleteThreadWithFeedback("t_1", false, "123");
    expect(deleteThread).toHaveBeenCalledWith("t_1", false, "123");
    expect(useUIStore.getState().statusMessage).toBe("Mất kết nối máy chủ");
    expect(useUIStore.getState().toast?.kind).toBe("error");
    expect(useUIStore.getState().toast?.message).toBe("Mất kết nối máy chủ");
  });

  it("openSafeExternalUrl opens safe URLs without prompting and prompts fail-closed on fallback_open or scan error", async () => {
    const scanUrlSafety = mock((url: string) => Promise.resolve({ url, verdict: "safe" as const }));
    const openExternalUrl = mock(() => Promise.resolve());
    installMockIpc({
      scanUrlSafety,
      openExternalUrl,
    });

    await openSafeExternalUrl("https://safe.example");
    expect(scanUrlSafety).toHaveBeenCalledWith("https://safe.example");
    expect(openExternalUrl).toHaveBeenCalledWith("https://safe.example");
    expect(useUIStore.getState().unsafeUrlPrompt).toBeNull();
    expect(useUIStore.getState().scanningExternalUrl).toBeNull();

    openExternalUrl.mockClear();
    scanUrlSafety.mockRejectedValueOnce(new Error("timeout"));
    await openSafeExternalUrl("https://slow.example");
    expect(openExternalUrl).not.toHaveBeenCalled();
    expect(useUIStore.getState().unsafeUrlPrompt).toEqual({
      url: "https://slow.example",
      verdict: "fallback_open",
    });

    useUIStore.getState().setUnsafeUrlPrompt(null);
    scanUrlSafety.mockResolvedValueOnce({
      url: "https://unverified.example",
      verdict: "fallback_open",
    } as never);
    await openSafeExternalUrl("https://unverified.example");
    expect(openExternalUrl).not.toHaveBeenCalled();
    expect(useUIStore.getState().unsafeUrlPrompt).toEqual({
      url: "https://unverified.example",
      verdict: "fallback_open",
    });
  });

  it("openSafeExternalUrl prompts confirmation when flagged unsafe or invalid_scheme", async () => {
    const scanUrlSafety = mock((url: string) =>
      Promise.resolve({ url, verdict: "unsafe" as const }),
    );
    const openExternalUrl = mock(() => Promise.resolve());
    installMockIpc({
      scanUrlSafety,
      openExternalUrl,
    });

    await openSafeExternalUrl("https://phish.example");
    expect(openExternalUrl).not.toHaveBeenCalled();
    expect(useUIStore.getState().unsafeUrlPrompt).toEqual({
      url: "https://phish.example",
      verdict: "unsafe",
    });

    useUIStore.getState().setUnsafeUrlPrompt(null);
    scanUrlSafety.mockResolvedValueOnce({
      url: "javascript:alert(1)",
      verdict: "invalid_scheme",
    } as never);
    await openSafeExternalUrl("javascript:alert(1)");
    expect(openExternalUrl).not.toHaveBeenCalled();
    expect(useUIStore.getState().unsafeUrlPrompt).toEqual({
      url: "javascript:alert(1)",
      verdict: "invalid_scheme",
    });
  });

  it("openSafeExternalUrl suppresses rapid double-clicks and tracks scanningExternalUrl state", async () => {
    const seenScanningDuringCall: (string | null)[] = [];
    const scanUrlSafety = mock((url: string) => {
      seenScanningDuringCall.push(useUIStore.getState().scanningExternalUrl);
      return Promise.resolve({ url, verdict: "safe" as const });
    });
    const openExternalUrl = mock(() => Promise.resolve());
    installMockIpc({
      scanUrlSafety,
      openExternalUrl,
    });

    await openSafeExternalUrl("https://double-click.example", "msg:42");
    await openSafeExternalUrl("https://double-click.example", "msg:42");
    expect(seenScanningDuringCall).toEqual(["msg:42"]);
    expect(scanUrlSafety).toHaveBeenCalledTimes(1);
    expect(openExternalUrl).toHaveBeenCalledTimes(1);
    expect(useUIStore.getState().scanningExternalUrl).toBeNull();
  });
});
