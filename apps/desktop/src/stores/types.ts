export type NavSection = "chat" | "contacts";

export type ContactsSubTab = "friends" | "groups" | "friend_requests";

export type SettingsTab =
  | "general"
  | "account"
  | "privacy"
  | "call"
  | "sync"
  | "appearance"
  | "messages"
  | "utilities"
  | "business"
  | "update";

export interface ImageViewerState {
  texKey: string;
  hdTexKey?: string;
  fullUrl: string;
  title: string;
  sender: string;
  time: string;
}

export interface VideoViewerState {
  videoUrl: string;
  posterUrl?: string;
  fileName: string;
  title: string;
  sender: string;
  time: string;
}

export type InfoDrawerView = "main" | "members" | "media" | "manage" | "board";
export type InfoDrawerMediaTab = "photos" | "files" | "links";
export type GroupBoardTab = "notes" | "reminders" | "polls" | "pinned";

export interface UnsafeUrlPromptState {
  url: string;
  verdict: "unsafe" | "invalid_scheme";
}

export interface ProfileModalTarget {
  userId: string;
  name: string;
  avatar?: string;
}
