import { create } from "zustand";
import { immer } from "zustand/middleware/immer";
import type {
  GifCategory,
  GifItem,
  StickerItem,
  StickerPackInfo,
} from "@/shared/types/ipc.generated";

export const MAX_RECENT_STICKERS = 24;
export const MAX_RECENT_EMOJIS = 24;
export const MAX_RECENT_GIFS = 24;

const RECENT_STICKERS_STORAGE_KEY = "alolite.recentStickers";
const RECENT_EMOJIS_STORAGE_KEY = "alolite.recentEmojis";
const RECENT_GIFS_STORAGE_KEY = "alolite.recentGifs";
const LOCAL_PACKS_STORAGE_KEY = "alolite.localStickerPacks";

function indexStickerDetails(
  details: Record<number, StickerItem | undefined>,
  items: StickerItem[],
): void {
  for (const item of items) {
    if (
      item.sticker_id > 0 &&
      (item.sprite_url || item.thumb_url || (item.total_frames ?? 0) >= 2 || item.ext === 2)
    ) {
      details[item.sticker_id] = item;
    }
  }
}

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

export interface PickerCatalogState {
  popularStickers: StickerItem[];
  onionStickers: StickerItem[];
  recentStickers: StickerItem[];
  recentEmojis: string[];
  stickerStorePacks: StickerPackInfo[];
  ownedStickerPacks: StickerPackInfo[];
  localStickerPacks: StickerPackInfo[];
  stickerStoreLoading: boolean;
  stickerPackItems: Record<number, StickerItem[] | undefined>;
  stickerDetails: Record<number, StickerItem | undefined>;
  stickerSearchResults: StickerItem[];
  stickerSearchLoading: boolean;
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
  setStickerDetail: (item: StickerItem) => void;
  setStickerSearchResults: (items: StickerItem[]) => void;
  setStickerSearchLoading: (loading: boolean) => void;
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
  resetPickerCatalog: () => void;
}

export const usePickerCatalogStore = create<PickerCatalogState>()(
  immer((set) => ({
    popularStickers: [],
    onionStickers: [],
    recentStickers: readStoredJson<StickerItem[]>(RECENT_STICKERS_STORAGE_KEY, []),
    recentEmojis: readStoredJson<string[]>(RECENT_EMOJIS_STORAGE_KEY, []),
    stickerStorePacks: [],
    ownedStickerPacks: [],
    localStickerPacks: readStoredJson<StickerPackInfo[]>(LOCAL_PACKS_STORAGE_KEY, []),
    stickerStoreLoading: false,
    stickerPackItems: {},
    stickerDetails: {},
    stickerSearchResults: [],
    stickerSearchLoading: false,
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

    setPopularStickers: (items) =>
      set((state) => {
        state.popularStickers = items;
        indexStickerDetails(state.stickerDetails, items);
      }),

    setOnionStickers: (items) =>
      set((state) => {
        state.onionStickers = items;
        indexStickerDetails(state.stickerDetails, items);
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
        indexStickerDetails(state.stickerDetails, items);
      }),

    setStickerDetail: (item) =>
      set((state) => {
        if (item.sticker_id > 0) {
          state.stickerDetails[item.sticker_id] = item;
        }
      }),

    setStickerSearchResults: (items) =>
      set((state) => {
        state.stickerSearchResults = items;
        state.stickerSearchLoading = false;
        indexStickerDetails(state.stickerDetails, items);
      }),

    setStickerSearchLoading: (loading) =>
      set((state) => {
        state.stickerSearchLoading = loading;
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

    resetPickerCatalog: () =>
      set((state) => {
        state.stickerStorePacks = [];
        state.ownedStickerPacks = [];
        state.recentStickers = [];
        state.recentEmojis = [];
        state.localStickerPacks = [];
        writeStoredJson(RECENT_STICKERS_STORAGE_KEY, []);
        writeStoredJson(RECENT_EMOJIS_STORAGE_KEY, []);
        writeStoredJson(LOCAL_PACKS_STORAGE_KEY, []);
        state.stickerStoreLoading = false;
        state.stickerPackItems = {};
        state.stickerDetails = {};
        state.stickerSearchResults = [];
        state.stickerSearchLoading = false;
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
      }),
  })),
);
