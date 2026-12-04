import { convertFileSrc } from "@tauri-apps/api/core";
import { isTauriRuntime } from "@/shared/api/ipc";

const PASSTHROUGH_URL_RE = /^(?:data:|blob:|(?:https?|asset):\/\/)/i;
const ASSET_PROTOCOL_URL_RE = /^(?:asset:\/\/|https?:\/\/asset\.localhost\/)/i;

let mediaAssetRevision = 0;

export function nextMediaAssetVersion(): number {
  mediaAssetRevision += 1;
  return mediaAssetRevision;
}

function hasTauriConvertFileSrc(): boolean {
  if (!isTauriRuntime() || typeof window === "undefined") {
    return false;
  }
  const internals = (window as { __TAURI_INTERNALS__?: { convertFileSrc?: unknown } })
    .__TAURI_INTERNALS__;
  return typeof internals?.convertFileSrc === "function";
}

function stripFileUrlPrefix(input: string): string {
  if (!/^file:\/\//i.test(input)) {
    return input;
  }
  const withoutScheme = input.replace(/^file:\/\//i, "");
  // Windows file:///C:/path -> C:/path
  if (/^\/[A-Za-z]:[\\/]/.test(withoutScheme)) {
    return withoutScheme.slice(1);
  }
  return withoutScheme;
}

function appendCacheBust(url: string, version?: string | number): string {
  if (version === undefined || version === "" || !ASSET_PROTOCOL_URL_RE.test(url)) {
    return url;
  }
  const sep = url.includes("?") ? "&" : "?";
  return `${url}${sep}v=${encodeURIComponent(String(version))}`;
}

export function resolveMediaAssetSrc(pathOrUrl: string, version?: string | number): string {
  const trimmed = pathOrUrl.trim();
  if (!trimmed) {
    return "";
  }
  if (PASSTHROUGH_URL_RE.test(trimmed)) {
    return appendCacheBust(trimmed, version);
  }
  const normalizedPath = stripFileUrlPrefix(trimmed);
  const resolved = hasTauriConvertFileSrc() ? convertFileSrc(normalizedPath) : normalizedPath;
  return appendCacheBust(resolved, version);
}
