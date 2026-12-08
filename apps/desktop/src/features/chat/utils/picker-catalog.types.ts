import type {
  GifItem,
  PinnedPackMeta,
  StickerItem,
  StickerPackInfo,
} from "@/shared/types/ipc.generated";

export interface ResolvedPack {
  key: string;
  id: number | "recent" | "popular" | "onion";
  name: string;
  iconUrl?: string;
  items: StickerItem[];
  totalCount: number;
  source: "builtin" | "owned" | "pinned" | "local";
}

export interface ResolveStickerPacksInput {
  recentStickers: readonly StickerItem[];
  popularStickers: readonly StickerItem[];
  onionStickers: readonly StickerItem[];
  ownedStickerPacks: readonly StickerPackInfo[];
  pinnedPacks: readonly PinnedPackMeta[];
  localStickerPacks: readonly StickerPackInfo[];
  stickerPackItems: Readonly<Record<number, StickerItem[] | undefined>>;
}

export type GifCategorySelection = "trending" | "recent" | number;

export interface DeriveGifTabViewInput {
  query: string;
  selectedCate: GifCategorySelection;
  gifSearchQuery: string;
  gifSearchResults: GifItem[];
  gifSearchLoading: boolean;
  gifSearchHasMore: boolean;
  gifSearchError: string | null;
  recentGifs: GifItem[];
  gifCategoryItems: Readonly<Record<number, GifItem[] | undefined>>;
  gifCategoryLoading: Readonly<Record<number, boolean | undefined>>;
  gifCategoryHasMore: Readonly<Record<number, boolean | undefined>>;
  gifCategoryError: Readonly<Record<number, string | null | undefined>>;
  trendingGifs: GifItem[];
  trendingGifsLoading: boolean;
  trendingGifsHasMore: boolean;
  trendingGifsError: string | null;
}

export interface GifTabViewState {
  trimmedQuery: string;
  directUrlGif: GifItem | null;
  isSearching: boolean;
  isRecentTab: boolean;
  isCategoryTab: boolean;
  items: GifItem[];
  isLoading: boolean;
  hasMore: boolean;
  activeError: string | null;
}

export type GifFeedAction =
  | { kind: "search"; keyword: string; offset: number; append: boolean }
  | { kind: "category"; cateId: number; offset: number }
  | { kind: "trending"; offset: number };
