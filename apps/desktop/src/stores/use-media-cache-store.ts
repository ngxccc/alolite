import { create } from "zustand";
import { immer } from "zustand/middleware/immer";
import type { LinkMetadata, StickerItem } from "@/shared/types/ipc.generated";

export const DEFAULT_MEDIA_CACHE_LIMIT = 250;

export interface MediaCacheState {
  mediaCache: Record<string, string | undefined>;
  mediaOrder: string[];
  maxEntries: number;
  stickerSuggestKeywords: string[];
  stickerSuggestMaxWords: number;
  composerStickerSuggestions: StickerItem[];
  linkMetadataCache: Record<string, LinkMetadata | undefined>;

  putMedia: (key: string, mediaSrc: string) => void;
  setMaxEntries: (limit: number) => void;
  setStickerSuggestKeywords: (keywords: string[], maxWords?: number) => void;
  setComposerStickerSuggestions: (items: StickerItem[]) => void;
  setLinkMetadata: (url: string, meta: LinkMetadata) => void;
  resetMediaCache: () => void;
}

export const useMediaCacheStore = create<MediaCacheState>()(
  immer((set) => ({
    mediaCache: {},
    mediaOrder: [],
    maxEntries: DEFAULT_MEDIA_CACHE_LIMIT,
    stickerSuggestKeywords: [],
    stickerSuggestMaxWords: 4,
    composerStickerSuggestions: [],
    linkMetadataCache: {},

    putMedia: (key, mediaSrc) =>
      set((state) => {
        const existingIdx = state.mediaOrder.indexOf(key);
        if (existingIdx !== -1) {
          state.mediaOrder.splice(existingIdx, 1);
        }
        state.mediaCache[key] = mediaSrc;
        state.mediaOrder.push(key);

        const limit = Math.max(1, state.maxEntries);
        while (state.mediaOrder.length > limit) {
          const evicted = state.mediaOrder.shift();
          if (evicted !== undefined) {
            delete state.mediaCache[evicted];
          }
        }
      }),

    setMaxEntries: (limit) =>
      set((state) => {
        const clamped = Math.max(1, limit);
        state.maxEntries = clamped;
        while (state.mediaOrder.length > clamped) {
          const evicted = state.mediaOrder.shift();
          if (evicted !== undefined) {
            delete state.mediaCache[evicted];
          }
        }
      }),

    setStickerSuggestKeywords: (keywords, maxWords) =>
      set((state) => {
        state.stickerSuggestKeywords = keywords;
        if (typeof maxWords === "number" && maxWords > 0) {
          state.stickerSuggestMaxWords = maxWords;
        }
      }),

    setComposerStickerSuggestions: (items) =>
      set((state) => {
        state.composerStickerSuggestions = items;
      }),

    setLinkMetadata: (url, meta) =>
      set((state) => {
        state.linkMetadataCache[url] = meta;
      }),

    resetMediaCache: () =>
      set((state) => {
        state.mediaCache = {};
        state.mediaOrder = [];
        state.stickerSuggestKeywords = [];
        state.stickerSuggestMaxWords = 4;
        state.composerStickerSuggestions = [];
        state.linkMetadataCache = {};
      }),
  })),
);

export function useMediaUrl(key: string | null | undefined): string | undefined {
  return useMediaCacheStore((s) => (key ? s.mediaCache[key] : undefined));
}
