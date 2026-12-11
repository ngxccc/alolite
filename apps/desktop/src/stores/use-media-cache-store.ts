import { create } from "zustand";
import { immer } from "zustand/middleware/immer";

import { DEFAULT_MEDIA_CACHE_LIMIT } from "./constants";
export { DEFAULT_MEDIA_CACHE_LIMIT } from "./constants";

import type { MediaCacheState } from "./types";
export type { MediaCacheState } from "./types";

const MAX_LINK_METADATA_ENTRIES = 200;
const DEFAULT_BACKGROUND_MEDIA_KEEP = 32;

function revokeIfBlobUrl(src: string | undefined): void {
  if (
    src?.startsWith("blob:") &&
    typeof URL !== "undefined" &&
    typeof URL.revokeObjectURL === "function"
  ) {
    URL.revokeObjectURL(src);
  }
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
        const previous = state.mediaCache[key];
        if (previous && previous !== mediaSrc) {
          revokeIfBlobUrl(previous);
        }
        state.mediaCache[key] = mediaSrc;
        state.mediaOrder.push(key);

        const limit = Math.max(1, state.maxEntries);
        while (state.mediaOrder.length > limit) {
          const evicted = state.mediaOrder.shift();
          if (evicted !== undefined) {
            revokeIfBlobUrl(state.mediaCache[evicted]);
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
            revokeIfBlobUrl(state.mediaCache[evicted]);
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
        delete state.linkMetadataCache[url];
        state.linkMetadataCache[url] = meta;
        const keys = Object.keys(state.linkMetadataCache);
        if (keys.length > MAX_LINK_METADATA_ENTRIES) {
          const excess = keys.length - MAX_LINK_METADATA_ENTRIES;
          for (let i = 0; i < excess; i++) {
            const k = keys[i];
            if (k !== undefined) {
              delete state.linkMetadataCache[k];
            }
          }
        }
      }),

    trimForBackground: (keepEntries = DEFAULT_BACKGROUND_MEDIA_KEEP) =>
      set((state) => {
        const clamped = Math.max(0, keepEntries);
        while (state.mediaOrder.length > clamped) {
          const evicted = state.mediaOrder.shift();
          if (evicted !== undefined) {
            revokeIfBlobUrl(state.mediaCache[evicted]);
            delete state.mediaCache[evicted];
          }
        }
        state.composerStickerSuggestions = [];
        const linkKeys = Object.keys(state.linkMetadataCache);
        if (linkKeys.length > clamped) {
          const excess = linkKeys.length - clamped;
          for (let i = 0; i < excess; i++) {
            const k = linkKeys[i];
            if (k !== undefined) {
              delete state.linkMetadataCache[k];
            }
          }
        }
      }),

    resetMediaCache: () =>
      set((state) => {
        for (const src of Object.values(state.mediaCache)) {
          revokeIfBlobUrl(src);
        }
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
