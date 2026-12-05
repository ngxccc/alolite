import { describe, expect, it } from "bun:test";
import type {
  GifItem,
  PinnedPackMeta,
  StickerItem,
  StickerPackInfo,
} from "@/shared/types/ipc.generated";
import {
  collectOwnedStickerPackIds,
  deriveGifTabViewState,
  filterStoreStickerPacks,
  parseDirectGifUrl,
  resolveGifFeedAction,
  resolveStickerPacks,
  selectPacksToPrefetch,
} from "./picker-catalog";

function sticker(id: number, cateId = 0): StickerItem {
  return { sticker_id: id, cate_id: cateId, sticker_type: 1, label: "" };
}

function packInfo(id: number, name: string, total = 0): StickerPackInfo {
  return { id, name, icon_url: "", total_image: total };
}

function gif(id: string): GifItem {
  return { id, url: `https://cdn.example/${id}.gif`, thumb_url: "", width: 100, height: 100 };
}

describe("picker-catalog utils", () => {
  it("merges sticker packs in precedence order, skips id 0, and deduplicates numeric packs", () => {
    const pinned: PinnedPackMeta[] = [
      { cate_id: 10, name: "Duplicate Owned", items: [sticker(1, 10)] },
      { cate_id: 20, name: "Pinned Only", items: [sticker(2, 20)] },
    ];
    const packs = resolveStickerPacks({
      recentStickers: [sticker(1)],
      popularStickers: [sticker(2)],
      onionStickers: [],
      ownedStickerPacks: [packInfo(0, "Skip Zero"), packInfo(10, "Owned Pack", 12)],
      pinnedPacks: pinned,
      localStickerPacks: [packInfo(20, "Dup Local"), packInfo(30, "Local Pack", 0)],
      stickerPackItems: { 10: [sticker(101, 10)] },
    });

    expect(packs.map((p) => `${p.source}:${p.key}`)).toEqual([
      "builtin:recent",
      "builtin:popular",
      "owned:10",
      "pinned:20",
      "local:30",
    ]);
    expect(packs.find((p) => p.key === "10")?.totalCount).toBe(12);
    expect(selectPacksToPrefetch(packs, 2).map((p) => p.id)).toEqual([30]);
    expect(
      Array.from(
        collectOwnedStickerPackIds([packInfo(10, "A")], pinned, [packInfo(30, "B")]).values(),
      ).toSorted((a, b) => a - b),
    ).toEqual([10, 20, 30]);
  });

  it("filters store sticker packs using Vietnamese diacritic folding", () => {
    const store = [packInfo(1, "Mèo Đáng Yêu"), packInfo(2, "Cún Con")];
    expect(filterStoreStickerPacks(store, "meo dang yeu").map((p) => p.id)).toEqual([1]);
    expect(filterStoreStickerPacks(store, "  ").map((p) => p.id)).toEqual([1, 2]);
  });

  it("canonicalizes HTTPS direct GIF URLs and rejects non-HTTPS or XSS-tainted strings", () => {
    const parsed = parseDirectGifUrl("  https://user:pass@media.example.com/a.gif?v=1#frag  ");
    expect(parsed).toEqual({
      id: "url_https://media.example.com/a.gif?v=1",
      url: "https://media.example.com/a.gif?v=1",
      thumb_url: "https://media.example.com/a.gif?v=1",
      width: 0,
      height: 0,
    });
    expect(parseDirectGifUrl("http://media.example.com/a.gif")).toBeNull();
    expect(parseDirectGifUrl("javascript:alert(1)")).toBeNull();
    expect(parseDirectGifUrl("https://media.example.com/'x.gif")).toBeNull();
    expect(parseDirectGifUrl('https://media.example.com/<script>"x.gif')?.url).toBe(
      "https://media.example.com/%3Cscript%3E%22x.gif",
    );
    expect(parseDirectGifUrl("cat funny")).toBeNull();
  });

  it("derives GIF tab view state cleanly across search, stale-search, recent, category, and trending modes", () => {
    const base = {
      query: "",
      selectedCate: "trending" as const,
      gifSearchQuery: "cat",
      gifSearchResults: [gif("s1")],
      gifSearchLoading: false,
      gifSearchHasMore: true,
      gifSearchError: null,
      recentGifs: [gif("r1")],
      gifCategoryItems: { 5: [gif("c1")] },
      gifCategoryLoading: { 5: false },
      gifCategoryHasMore: { 5: true },
      gifCategoryError: { 5: null },
      trendingGifs: [gif("t1")],
      trendingGifsLoading: false,
      trendingGifsHasMore: true,
      trendingGifsError: null,
    };

    const staleSearch = deriveGifTabViewState({ ...base, query: "dog" });
    expect(staleSearch.isSearching).toBe(true);
    expect(staleSearch.items).toEqual([]);
    expect(staleSearch.isLoading).toBe(true);
    expect(staleSearch.hasMore).toBe(false);

    const matchedSearch = deriveGifTabViewState({ ...base, query: "cat" });
    expect(matchedSearch.items.map((g) => g.id)).toEqual(["s1"]);
    expect(matchedSearch.isLoading).toBe(false);
    expect(matchedSearch.hasMore).toBe(true);

    const recent = deriveGifTabViewState({ ...base, selectedCate: "recent" });
    expect(recent.items.map((g) => g.id)).toEqual(["r1"]);
    expect(recent.hasMore).toBe(false);

    const category = deriveGifTabViewState({ ...base, selectedCate: 5 });
    expect(category.items.map((g) => g.id)).toEqual(["c1"]);
    expect(category.hasMore).toBe(true);
  });

  it("resolves retry and load_more GIF feed actions consistently", () => {
    const ctx = {
      query: "cat",
      selectedCate: 5 as const,
      searchResultCount: 20,
      categoryItemCount: 15,
      trendingCount: 30,
    };
    expect(resolveGifFeedAction(ctx, "retry")).toEqual({
      kind: "search",
      keyword: "cat",
      offset: 0,
      append: false,
    });
    expect(resolveGifFeedAction(ctx, "load_more")).toEqual({
      kind: "search",
      keyword: "cat",
      offset: 20,
      append: true,
    });
    expect(resolveGifFeedAction({ ...ctx, query: "" }, "load_more")).toEqual({
      kind: "category",
      cateId: 5,
      offset: 15,
    });
    expect(
      resolveGifFeedAction({ ...ctx, query: "", selectedCate: "trending" }, "load_more"),
    ).toEqual({
      kind: "trending",
      offset: 30,
    });
  });
});
