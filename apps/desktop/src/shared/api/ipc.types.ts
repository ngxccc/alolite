import type { ipc } from "./ipc";

export interface UserProfileDetail {
  user_id: string;
  display_name: string;
  zalo_name: string;
  avatar: string;
  full_avatar: string;
  feed_photos: string[];
  cover: string;
  gender: number;
  sdob: string;
  status: string;
  biz_pkg_id: number;
  biz_desc: string;
  biz_cate: string;
  biz_addr: string;
  biz_website: string;
  biz_email: string;
  is_online: boolean;
  last_online_label: string;
  phone_number: string;
  is_friend: boolean;
  is_blocked: boolean;
}

// Mirrors `CapturedScreenshot` in `crates/alolite-desktop/src/screenshot/mod.rs`.
export interface CapturedScreenshot {
  file_name: string;
  bytes_base64: string;
}

// Mirrors `ScreenshotShortcutInfo` in `crates/alolite-desktop/src/screenshot/mod.rs`.
export interface ScreenshotShortcutInfo {
  global_shortcut_active: boolean;
  is_wayland: boolean;
  compositor: string | null;
  cli_command: string;
}

// Mirrors `OcrLineDto` in `crates/alolite-desktop/src/screenshot/ocr.rs`.
export interface OcrLineDto {
  text: string;
  x: number;
  y: number;
  width: number;
  height: number;
}

// Mirrors `OcrResult` in `crates/alolite-desktop/src/screenshot/ocr.rs`.
export interface OcrResult {
  text: string;
  engine: string;
  image_width: number;
  image_height: number;
  lines: OcrLineDto[];
}

// Mirrors `OcrProgressDto` in `crates/alolite-desktop/src/screenshot/ocr.rs`.
export interface OcrProgressDto {
  stage: "downloading" | "recognizing";
  model: string | null;
  downloaded_bytes: number;
  total_bytes: number | null;
}

// Mirrors `DeepLinkAction` in `crates/alolite-desktop/src/deep_link.rs`.
export type DeepLinkAction =
  | { kind: "focus_only" }
  | { kind: "open_thread"; thread_id: string; is_group: boolean }
  | { kind: "lookup_phone"; phone: string }
  | { kind: "unsupported"; raw_url: string; reason: string };

export interface RecentSearchEntry {
  thread_id: string;
  is_group: boolean;
  last_update_time: number;
}

export interface RecentSearchState {
  version: number;
  items: RecentSearchEntry[];
}

export interface CallPipSnapshotDto {
  call: {
    phase: import("@/shared/types/ipc.generated").CallPhase;
    call_id: number | null;
    peer_id: string | null;
    peer_name: string | null;
    peer_avatar: string | null;
    is_incoming: boolean;
    is_muted: boolean;
    is_held: boolean;
    is_video: boolean;
    is_camera_enabled: boolean;
    is_screen_sharing: boolean;
    peer_muted: boolean;
    started_at_ms: number | null;
    end_reason: string | null;
  };
  theme_mode: string;
}

export type IpcClient = typeof ipc & {
  isTauriRuntime: () => boolean;
};
