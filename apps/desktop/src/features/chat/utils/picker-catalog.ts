import type {
  GifItem,
  PinnedPackMeta,
  StickerItem,
  StickerPackInfo,
} from "@/shared/types/ipc.generated";
import { matchesVnQuery } from "@/shared/utils/text";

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

export function resolveStickerPacks(input: ResolveStickerPacksInput): ResolvedPack[] {
  const packs: ResolvedPack[] = [];
  const seenIds = new Set<number>();

  if (input.recentStickers.length > 0) {
    packs.push({
      key: "recent",
      id: "recent",
      name: "Gần đây",
      items: [...input.recentStickers],
      totalCount: input.recentStickers.length,
      source: "builtin",
    });
  }

  if (input.popularStickers.length > 0) {
    packs.push({
      key: "popular",
      id: "popular",
      name: "Phổ biến",
      items: [...input.popularStickers],
      totalCount: input.popularStickers.length,
      source: "builtin",
    });
  }

  if (input.onionStickers.length > 0) {
    packs.push({
      key: "onion",
      id: "onion",
      name: "Củ hành",
      items: [...input.onionStickers],
      totalCount: input.onionStickers.length,
      source: "builtin",
    });
  }

  for (const p of input.ownedStickerPacks) {
    if (p.id === 0 || seenIds.has(p.id)) continue;
    seenIds.add(p.id);
    const items = input.stickerPackItems[p.id] ?? [];
    packs.push({
      key: String(p.id),
      id: p.id,
      name: p.name,
      iconUrl: p.icon_url || undefined,
      items,
      totalCount: p.total_image || items.length,
      source: "owned",
    });
  }

  for (const p of input.pinnedPacks) {
    if (seenIds.has(p.cate_id)) continue;
    seenIds.add(p.cate_id);
    const items = input.stickerPackItems[p.cate_id] ?? p.items;
    packs.push({
      key: String(p.cate_id),
      id: p.cate_id,
      name: p.name,
      items,
      totalCount: items.length,
      source: "pinned",
    });
  }

  for (const p of input.localStickerPacks) {
    if (seenIds.has(p.id)) continue;
    seenIds.add(p.id);
    const items = input.stickerPackItems[p.id] ?? [];
    packs.push({
      key: String(p.id),
      id: p.id,
      name: p.name,
      iconUrl: p.icon_url || undefined,
      items,
      totalCount: p.total_image || items.length,
      source: "local",
    });
  }

  return packs;
}

export function selectPacksToPrefetch(
  packs: readonly ResolvedPack[],
  limit = 3,
): (ResolvedPack & { id: number })[] {
  return packs
    .filter(
      (p): p is ResolvedPack & { id: number } => typeof p.id === "number" && p.items.length === 0,
    )
    .slice(0, limit);
}

export function collectOwnedStickerPackIds(
  ownedStickerPacks: readonly Pick<StickerPackInfo, "id">[],
  pinnedPacks: readonly Pick<PinnedPackMeta, "cate_id">[],
  localStickerPacks: readonly Pick<StickerPackInfo, "id">[],
): Set<number> {
  return new Set([
    ...ownedStickerPacks.map((p) => p.id),
    ...pinnedPacks.map((p) => p.cate_id),
    ...localStickerPacks.map((p) => p.id),
  ]);
}

export function filterStoreStickerPacks(
  packs: readonly StickerPackInfo[],
  query: string,
): StickerPackInfo[] {
  const trimmed = query.trim();
  if (!trimmed) return [...packs];
  return packs.filter((p) => matchesVnQuery(p.name, trimmed));
}

export function parseDirectGifUrl(raw: string): GifItem | null {
  const trimmed = raw.trim();
  if (!/^https:\/\//i.test(trimmed)) return null;
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol !== "https:" || !parsed.hostname) return null;
    // Reconstruct canonical HTTPS URL without credentials/hash to prevent DOM XSS taint propagation.
    const safeUrl = `https://${parsed.host}${parsed.pathname}${parsed.search}`;
    if (!safeUrl.startsWith("https://") || /[<>"'\s]/.test(safeUrl)) return null;
    return {
      id: `url_${safeUrl}`,
      url: safeUrl,
      thumb_url: safeUrl,
      width: 0,
      height: 0,
    };
  } catch {
    return null;
  }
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

export function deriveGifTabViewState(input: DeriveGifTabViewInput): GifTabViewState {
  const trimmedQuery = input.query.trim();
  const directUrlGif = parseDirectGifUrl(trimmedQuery);
  const isSearching = trimmedQuery.length > 0 && !directUrlGif;
  const searchMatchesQuery = input.gifSearchQuery === trimmedQuery;
  const isRecentTab = !isSearching && input.selectedCate === "recent";
  const isCategoryTab = !isSearching && typeof input.selectedCate === "number";

  if (isSearching) {
    return {
      trimmedQuery,
      directUrlGif,
      isSearching,
      isRecentTab,
      isCategoryTab,
      items: searchMatchesQuery ? input.gifSearchResults : [],
      isLoading: input.gifSearchLoading || !searchMatchesQuery,
      hasMore: searchMatchesQuery && input.gifSearchHasMore,
      activeError: input.gifSearchError,
    };
  }

  if (isRecentTab) {
    return {
      trimmedQuery,
      directUrlGif,
      isSearching,
      isRecentTab,
      isCategoryTab,
      items: input.recentGifs,
      isLoading: false,
      hasMore: false,
      activeError: null,
    };
  }

  if (isCategoryTab && typeof input.selectedCate === "number") {
    return {
      trimmedQuery,
      directUrlGif,
      isSearching,
      isRecentTab,
      isCategoryTab,
      items: input.gifCategoryItems[input.selectedCate] ?? [],
      isLoading: Boolean(input.gifCategoryLoading[input.selectedCate]),
      hasMore: Boolean(input.gifCategoryHasMore[input.selectedCate]),
      activeError: input.gifCategoryError[input.selectedCate] ?? null,
    };
  }

  return {
    trimmedQuery,
    directUrlGif,
    isSearching,
    isRecentTab,
    isCategoryTab,
    items: input.trendingGifs,
    isLoading: input.trendingGifsLoading,
    hasMore: input.trendingGifsHasMore,
    activeError: input.trendingGifsError,
  };
}

export type GifFeedAction =
  | { kind: "search"; keyword: string; offset: number; append: boolean }
  | { kind: "category"; cateId: number; offset: number }
  | { kind: "trending"; offset: number };

export function resolveGifFeedAction(
  input: {
    query: string;
    selectedCate: GifCategorySelection;
    searchResultCount: number;
    categoryItemCount: number;
    trendingCount: number;
  },
  mode: "retry" | "load_more",
): GifFeedAction {
  const trimmed = input.query.trim();
  const append = mode === "load_more";
  if (trimmed && !/^https:\/\//i.test(trimmed)) {
    return {
      kind: "search",
      keyword: trimmed,
      offset: append ? input.searchResultCount : 0,
      append,
    };
  }
  if (typeof input.selectedCate === "number") {
    return {
      kind: "category",
      cateId: input.selectedCate,
      offset: append ? input.categoryItemCount : 0,
    };
  }
  return {
    kind: "trending",
    offset: append ? input.trendingCount : 0,
  };
}
