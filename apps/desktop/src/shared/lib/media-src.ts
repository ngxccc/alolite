import { convertFileSrc } from "@tauri-apps/api/core";
import { isTauriRuntime } from "@/shared/api/ipc";

export function resolveMediaAssetSrc(pathOrUrl: string): string {
  const trimmed = pathOrUrl.trim();
  if (!trimmed) {
    return "";
  }
  if (/^(data:|blob:|https?:|asset:)/i.test(trimmed)) {
    return trimmed;
  }
  return isTauriRuntime() ? convertFileSrc(trimmed) : trimmed;
}
