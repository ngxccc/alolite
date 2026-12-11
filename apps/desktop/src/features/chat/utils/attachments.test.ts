import { afterEach, describe, expect, it, mock } from "bun:test";
import { getIpcClient, resetIpcClient, setIpcClient, type IpcClient } from "@/shared/api/ipc";
import { pickAndSendAttachment } from "./attachments";

function installMockIpc(overrides: Partial<IpcClient>) {
  setIpcClient({
    ...getIpcClient(),
    ...overrides,
  });
}

describe("chat attachment helpers", () => {
  afterEach(() => {
    resetIpcClient();
  });

  it("pickAndSendAttachment returns false when dialog is cancelled and sends file when selected", async () => {
    const pickFile = mock(() => Promise.resolve(null as string | null));
    const sendAttachmentFile = mock(() => Promise.resolve());
    installMockIpc({
      pickFile,
      sendAttachmentFile,
    });

    expect(await pickAndSendAttachment("u1", false, true, "cap")).toBe(false);
    expect(sendAttachmentFile).not.toHaveBeenCalled();

    pickFile.mockResolvedValueOnce("/tmp/photo.png");
    expect(await pickAndSendAttachment("u1", false, true, "cap")).toBe(true);
    expect(sendAttachmentFile).toHaveBeenCalledWith("u1", false, "/tmp/photo.png", "cap");
  });
});
