import { create } from "zustand";
import { immer } from "zustand/middleware/immer";
import type {
  GifCategory,
  GifItem,
  LinkMetadata,
  StickerItem,
  StickerPackInfo,
} from "@/shared/types/ipc.generated";

export const DEFAULT_MEDIA_CACHE_LIMIT = 250;
export const MAX_RECENT_STICKERS = 24;
export const MAX_RECENT_EMOJIS = 24;
export const MAX_RECENT_GIFS = 24;

const RECENT_STICKERS_STORAGE_KEY = "alolite.recentStickers";
const RECENT_EMOJIS_STORAGE_KEY = "alolite.recentEmojis";
const RECENT_GIFS_STORAGE_KEY = "alolite.recentGifs";
const LOCAL_PACKS_STORAGE_KEY = "alolite.localStickerPacks";

function mergeUniqueGifs(existing: GifItem[], incoming: GifItem[]): GifItem[] {
  const seen = new Set(existing.map((g) => g.id));
  const merged = [...existing];
  for (const item of incoming) {
    if (!seen.has(item.id)) {
      seen.add(item.id);
      merged.push(item);
    }
  }
  return merged;
}

function readStoredJson<T>(key: string, fallback: T): T {
  if (typeof window === "undefined") return fallback;
  try {
    const raw = window.localStorage.getItem(key);
    if (!raw) return fallback;
    return JSON.parse(raw) as T;
  } catch {
    return fallback;
  }
}

function writeStoredJson(key: string, value: unknown): void {
  if (typeof window === "undefined") return;
  try {
    window.localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // Ignore storage quota or private mode errors.
  }
}

export interface MediaCacheState {
  mediaCache: Record<string, string | undefined>;
  mediaOrder: string[];
  maxEntries: number;
  popularStickers: StickerItem[];
  onionStickers: StickerItem[];
  recentStickers: StickerItem[];
  recentEmojis: string[];
  stickerStorePacks: StickerPackInfo[];
  ownedStickerPacks: StickerPackInfo[];
  localStickerPacks: StickerPackInfo[];
  stickerStoreLoading: boolean;
  stickerPackItems: Record<number, StickerItem[] | undefined>;
  stickerSearchResults: StickerItem[];
  stickerSearchLoading: boolean;
  stickerSuggestKeywords: string[];
  stickerSuggestMaxWords: number;
  composerStickerSuggestions: StickerItem[];
  recentGifs: GifItem[];
  trendingGifs: GifItem[];
  trendingGifsLoading: boolean;
  trendingGifsLoaded: boolean;
  trendingGifsHasMore: boolean;
  trendingGifsError: string | null;
  activeGifSearchQuery: string;
  gifSearchQuery: string;
  gifSearchResults: GifItem[];
  gifSearchLoading: boolean;
  gifSearchHasMore: boolean;
  gifSearchError: string | null;
  gifCategories: GifCategory[];
  gifCategoriesLoaded: boolean;
  gifCategoryItems: Record<number, GifItem[] | undefined>;
  gifCategoryLoading: Record<number, boolean | undefined>;
  gifCategoryHasMore: Record<number, boolean | undefined>;
  gifCategoryError: Record<number, string | null | undefined>;
  linkMetadataCache: Record<string, LinkMetadata | undefined>;

  putMedia: (key: string, mediaSrc: string) => void;
  setMaxEntries: (limit: number) => void;
  setPopularStickers: (items: StickerItem[]) => void;
  setOnionStickers: (items: StickerItem[]) => void;
  recordRecentSticker: (item: StickerItem) => void;
  recordRecentEmoji: (emoji: string) => void;
  setStickerStorePacks: (packs: StickerPackInfo[]) => void;
  setOwnedStickerPacks: (packs: StickerPackInfo[]) => void;
  addLocalStickerPack: (pack: StickerPackInfo) => void;
  removeLocalStickerPack: (packId: number) => void;
  moveLocalStickerPack: (packId: number, direction: "up" | "down") => void;
  setStickerStoreLoading: (loading: boolean) => void;
  setStickerPackItems: (cateId: number, items: StickerItem[]) => void;
  setStickerSearchResults: (items: StickerItem[]) => void;
  setStickerSearchLoading: (loading: boolean) => void;
  setStickerSuggestKeywords: (keywords: string[], maxWords?: number) => void;
  setComposerStickerSuggestions: (items: StickerItem[]) => void;
  recordRecentGif: (gif: GifItem) => void;
  setTrendingGifs: (
    items: GifItem[],
    offset?: number,
    hasMore?: boolean,
    error?: string | null,
  ) => void;
  setTrendingGifsLoading: (loading: boolean) => void;
  beginGifSearch: (keyword: string, append?: boolean) => void;
  clearGifSearch: () => void;
  setGifSearchResults: (
    keyword: string,
    items: GifItem[],
    offset?: number,
    hasMore?: boolean,
    error?: string | null,
  ) => void;
  setGifSearchLoading: (loading: boolean) => void;
  setGifCategories: (categories: GifCategory[]) => void;
  setGifCategoryLoading: (cateId: number, loading: boolean) => void;
  setGifCategoryItems: (
    cateId: number,
    items: GifItem[],
    offset?: number,
    hasMore?: boolean,
    error?: string | null,
  ) => void;
  setLinkMetadata: (url: string, meta: LinkMetadata) => void;
  resetMediaCache: () => void;
}

export const useMediaCacheStore = create<MediaCacheState>()(
  immer((set) => ({
    mediaCache: {},
    mediaOrder: [],
    maxEntries: DEFAULT_MEDIA_CACHE_LIMIT,
    popularStickers: [],
    onionStickers: [],
    recentStickers: readStoredJson<StickerItem[]>(RECENT_STICKERS_STORAGE_KEY, []),
    recentEmojis: readStoredJson<string[]>(RECENT_EMOJIS_STORAGE_KEY, []),
    stickerStorePacks: [],
    ownedStickerPacks: [],
    localStickerPacks: readStoredJson<StickerPackInfo[]>(LOCAL_PACKS_STORAGE_KEY, []),
    stickerStoreLoading: false,
    stickerPackItems: {},
    stickerSearchResults: [],
    stickerSearchLoading: false,
    stickerSuggestKeywords: [],
    stickerSuggestMaxWords: 4,
    composerStickerSuggestions: [],
    recentGifs: readStoredJson<GifItem[]>(RECENT_GIFS_STORAGE_KEY, []),
    trendingGifs: [],
    trendingGifsLoading: false,
    trendingGifsLoaded: false,
    trendingGifsHasMore: false,
    trendingGifsError: null,
    activeGifSearchQuery: "",
    gifSearchQuery: "",
    gifSearchResults: [],
    gifSearchLoading: false,
    gifSearchHasMore: false,
    gifSearchError: null,
    gifCategories: [],
    gifCategoriesLoaded: false,
    gifCategoryItems: {},
    gifCategoryLoading: {},
    gifCategoryHasMore: {},
    gifCategoryError: {},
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

    setPopularStickers: (items) =>
      set((state) => {
        state.popularStickers = items;
      }),

    setOnionStickers: (items) =>
      set((state) => {
        state.onionStickers = items;
      }),

    recordRecentSticker: (item) =>
      set((state) => {
        const next = [
          item,
          ...state.recentStickers.filter(
            (x) => !(x.sticker_id === item.sticker_id && x.cate_id === item.cate_id),
          ),
        ].slice(0, MAX_RECENT_STICKERS);
        state.recentStickers = next;
        writeStoredJson(RECENT_STICKERS_STORAGE_KEY, next);
      }),

    recordRecentEmoji: (emoji) =>
      set((state) => {
        const next = [emoji, ...state.recentEmojis.filter((x) => x !== emoji)].slice(
          0,
          MAX_RECENT_EMOJIS,
        );
        state.recentEmojis = next;
        writeStoredJson(RECENT_EMOJIS_STORAGE_KEY, next);
      }),

    setStickerStorePacks: (packs) =>
      set((state) => {
        state.stickerStorePacks = packs;
        state.stickerStoreLoading = false;
      }),

    setOwnedStickerPacks: (packs) =>
      set((state) => {
        state.ownedStickerPacks = packs;
      }),

    addLocalStickerPack: (pack) =>
      set((state) => {
        if (state.localStickerPacks.some((p) => p.id === pack.id)) return;
        state.localStickerPacks.push(pack);
        writeStoredJson(LOCAL_PACKS_STORAGE_KEY, state.localStickerPacks);
      }),

    removeLocalStickerPack: (packId) =>
      set((state) => {
        state.localStickerPacks = state.localStickerPacks.filter((p) => p.id !== packId);
        writeStoredJson(LOCAL_PACKS_STORAGE_KEY, state.localStickerPacks);
      }),

    moveLocalStickerPack: (packId, direction) =>
      set((state) => {
        const idx = state.localStickerPacks.findIndex((p) => p.id === packId);
        if (idx === -1) return;
        const targetIdx = direction === "up" ? idx - 1 : idx + 1;
        if (targetIdx < 0 || targetIdx >= state.localStickerPacks.length) return;
        const [moved] = state.localStickerPacks.splice(idx, 1);
        if (!moved) return;
        state.localStickerPacks.splice(targetIdx, 0, moved);
        writeStoredJson(LOCAL_PACKS_STORAGE_KEY, state.localStickerPacks);
      }),

    setStickerStoreLoading: (loading) =>
      set((state) => {
        state.stickerStoreLoading = loading;
      }),

    setStickerPackItems: (cateId, items) =>
      set((state) => {
        state.stickerPackItems[cateId] = items;
      }),

    setStickerSearchResults: (items) =>
      set((state) => {
        state.stickerSearchResults = items;
        state.stickerSearchLoading = false;
      }),

    setStickerSearchLoading: (loading) =>
      set((state) => {
        state.stickerSearchLoading = loading;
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

    recordRecentGif: (gif) =>
      set((state) => {
        const next = [gif, ...state.recentGifs.filter((x) => x.id !== gif.id)].slice(
          0,
          MAX_RECENT_GIFS,
        );
        state.recentGifs = next;
        writeStoredJson(RECENT_GIFS_STORAGE_KEY, next);
      }),

    setTrendingGifs: (items, offset = 0, hasMore = false, error = null) =>
      set((state) => {
        state.trendingGifs = offset > 0 ? mergeUniqueGifs(state.trendingGifs, items) : items;
        state.trendingGifsLoading = false;
        state.trendingGifsLoaded = true;
        state.trendingGifsHasMore = hasMore;
        state.trendingGifsError = error;
      }),

    setTrendingGifsLoading: (loading) =>
      set((state) => {
        state.trendingGifsLoading = loading;
        if (loading) {
          state.trendingGifsError = null;
        }
      }),

    beginGifSearch: (keyword, append = false) =>
      set((state) => {
        const normalized = keyword.trim();
        state.activeGifSearchQuery = normalized;
        state.gifSearchLoading = Boolean(normalized);
        state.gifSearchError = null;
        if (!append && state.gifSearchQuery !== normalized) {
          state.gifSearchResults = [];
          state.gifSearchHasMore = false;
        }
      }),

    clearGifSearch: () =>
      set((state) => {
        state.activeGifSearchQuery = "";
        state.gifSearchQuery = "";
        state.gifSearchResults = [];
        state.gifSearchLoading = false;
        state.gifSearchHasMore = false;
        state.gifSearchError = null;
      }),

    setGifSearchResults: (keyword, items, offset = 0, hasMore = false, error = null) =>
      set((state) => {
        const normalized = keyword.trim();
        if (state.activeGifSearchQuery && normalized !== state.activeGifSearchQuery) {
          return;
        }
        state.gifSearchQuery = normalized;
        state.gifSearchResults =
          offset > 0 ? mergeUniqueGifs(state.gifSearchResults, items) : items;
        state.gifSearchLoading = false;
        state.gifSearchHasMore = hasMore;
        state.gifSearchError = error;
      }),

    setGifSearchLoading: (loading) =>
      set((state) => {
        state.gifSearchLoading = loading;
      }),

    setGifCategories: (categories) =>
      set((state) => {
        state.gifCategories = categories;
        state.gifCategoriesLoaded = true;
      }),

    setGifCategoryLoading: (cateId, loading) =>
      set((state) => {
        state.gifCategoryLoading[cateId] = loading;
        if (loading) {
          state.gifCategoryError[cateId] = null;
        }
      }),

    setGifCategoryItems: (cateId, items, offset = 0, hasMore = false, error = null) =>
      set((state) => {
        const prev = state.gifCategoryItems[cateId] ?? [];
        state.gifCategoryItems[cateId] = offset > 0 ? mergeUniqueGifs(prev, items) : items;
        state.gifCategoryLoading[cateId] = false;
        state.gifCategoryHasMore[cateId] = hasMore;
        state.gifCategoryError[cateId] = error;
      }),

    setLinkMetadata: (url, meta) =>
      set((state) => {
        state.linkMetadataCache[url] = meta;
      }),

    resetMediaCache: () =>
      set((state) => {
        state.mediaCache = {};
        state.mediaOrder = [];
        state.stickerStorePacks = [];
        state.ownedStickerPacks = [];
        state.recentStickers = [];
        state.recentEmojis = [];
        state.localStickerPacks = [];
        writeStoredJson(RECENT_STICKERS_STORAGE_KEY, []);
        writeStoredJson(RECENT_EMOJIS_STORAGE_KEY, []);
        writeStoredJson(LOCAL_PACKS_STORAGE_KEY, []);
        state.stickerSuggestKeywords = [];
        state.stickerSuggestMaxWords = 4;
        state.stickerStoreLoading = false;
        state.stickerPackItems = {};
        state.stickerSearchResults = [];
        state.stickerSearchLoading = false;
        state.composerStickerSuggestions = [];
        state.recentGifs = [];
        writeStoredJson(RECENT_GIFS_STORAGE_KEY, []);
        state.trendingGifs = [];
        state.trendingGifsLoading = false;
        state.trendingGifsLoaded = false;
        state.trendingGifsHasMore = false;
        state.trendingGifsError = null;
        state.activeGifSearchQuery = "";
        state.gifSearchQuery = "";
        state.gifSearchResults = [];
        state.gifSearchLoading = false;
        state.gifSearchHasMore = false;
        state.gifSearchError = null;
        state.gifCategories = [];
        state.gifCategoriesLoaded = false;
        state.gifCategoryItems = {};
        state.gifCategoryLoading = {};
        state.gifCategoryHasMore = {};
        state.gifCategoryError = {};
        state.linkMetadataCache = {};
      }),
  })),
);

export function useMediaUrl(key: string | null | undefined): string | undefined {
  return useMediaCacheStore((s) => (key ? s.mediaCache[key] : undefined));
}
