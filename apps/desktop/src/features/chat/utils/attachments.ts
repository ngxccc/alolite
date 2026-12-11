import { getIpcClient } from "@/shared/api/ipc";

export async function pickAndSendAttachment(
  toId: string,
  isGroup: boolean,
  imagesOnly: boolean,
  caption: string,
): Promise<boolean> {
  const client = getIpcClient();
  const picked = await client.pickFile({
    imagesOnly,
    title: imagesOnly ? "Chọn hình ảnh để gửi" : "Chọn tập tin để gửi",
  });
  if (!picked) return false;
  await client.sendAttachmentFile(toId, isGroup, picked, caption);
  return true;
}

export async function pickAndSendGifFile(toId: string, isGroup: boolean): Promise<boolean> {
  const client = getIpcClient();
  const picked = await client.pickFile({
    gifOnly: true,
    title: "Chọn ảnh GIF để gửi",
  });
  if (!picked) return false;
  await client.sendAttachmentFile(toId, isGroup, picked, "");
  return true;
}
