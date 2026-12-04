import { useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowDown,
  ArrowUp,
  ChevronLeft,
  ChevronRight,
  Clock,
  Film,
  Flame,
  GripVertical,
  Hand,
  Heart,
  Lightbulb,
  Loader2,
  Maximize2,
  Minimize2,
  Package,
  PawPrint,
  Plus,
  Search,
  Settings,
  Smile,
  Trash2,
  Trophy,
  Upload,
  Users,
  Utensils,
  X,
} from "lucide-react";
import { cn } from "cn";
import { EMOJI_CATEGORIES } from "@/features/chat/constants/emojis";
import { stickerThumbnailUrl } from "@/features/chat/utils/messages";
import {
  fetchGifCategories,
  fetchGifsByCategory,
  fetchOwnedStickerPacks,
  fetchStickerPack,
  fetchStickerStore,
  fetchTrendingGifs,
  searchGifs,
  searchStickers,
} from "@/shared/commands";
import type {
  GifCategory,
  GifItem,
  PinnedPackMeta,
  StickerItem,
  StickerPackInfo,
} from "@/shared/types/ipc.generated";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import { Input } from "@/shared/ui/input";
import { Popover, PopoverContent, PopoverTrigger } from "@/shared/ui/popover";
import { ScrollArea } from "@/shared/ui/scroll-area";
import { Tabs, TabsList, TabsTrigger } from "@/shared/ui/tabs";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/shared/ui/tooltip";
import { useChatStore, useMediaCacheStore, useSettingsStore } from "@/stores";

type PickerMode = "sticker" | "emoji" | "gif";
type SubView = "store" | "manage" | null;

interface ResolvedPack {
  key: string;
  id: number | "recent" | "popular" | "onion";
  name: string;
  iconUrl?: string;
  items: StickerItem[];
  totalCount: number;
  source: "builtin" | "owned" | "pinned" | "local";
}

const EMOJI_CATEGORY_META: Record<
  string,
  { label: string; icon: React.ComponentType<{ className?: string }> }
> = {
  Smileys: { label: "Mặt cười", icon: Smile },
  Gestures: { label: "Cử chỉ", icon: Hand },
  People: { label: "Con người", icon: Users },
  Animals: { label: "Động vật", icon: PawPrint },
  Food: { label: "Đồ ăn & Thức uống", icon: Utensils },
  Activities: { label: "Hoạt động", icon: Trophy },
  Objects: { label: "Đồ vật", icon: Lightbulb },
  Symbols: { label: "Biểu tượng", icon: Heart },
};

export function StickerThumb({
  item,
  onPick,
  size = "md",
}: {
  item: StickerItem;
  onPick: () => void;
  size?: "sm" | "md";
}) {
  return (
    <Button
      type="button"
      variant="ghost"
      title={item.label}
      onClick={onPick}
      className={cn(
        "group flex aspect-square h-auto w-full cursor-pointer items-center justify-center rounded-lg p-1 transition-colors duration-150 hover:bg-accent/80",
      )}
    >
      <img
        src={stickerThumbnailUrl({
          sticker_id: item.sticker_id,
          cate_id: item.cate_id,
        })}
        alt={item.label}
        loading="lazy"
        decoding="async"
        className={cn(
          "object-contain transition-transform duration-150 group-hover:scale-105",
          size === "sm" ? "h-12 w-12" : "h-15 w-15",
        )}
      />
    </Button>
  );
}

function PackIcon({
  pack,
  className = "h-6 w-6",
}: {
  pack: Pick<ResolvedPack, "id" | "name" | "iconUrl" | "items">;
  className?: string;
}) {
  if (pack.id === "recent") {
    return <Clock className="size-4.5" aria-hidden="true" />;
  }
  if (pack.id === "popular") {
    return <Flame className="size-4.5" aria-hidden="true" />;
  }
  if (pack.iconUrl) {
    return (
      <img
        src={pack.iconUrl}
        alt={pack.name}
        loading="lazy"
        decoding="async"
        className={cn("rounded object-contain", className)}
      />
    );
  }
  const firstItem = pack.items[0];
  if (firstItem) {
    return (
      <img
        src={stickerThumbnailUrl({
          sticker_id: firstItem.sticker_id,
          cate_id: firstItem.cate_id,
        })}
        alt={pack.name}
        loading="lazy"
        decoding="async"
        className={cn("rounded object-contain", className)}
      />
    );
  }
  return <Package className="size-4.5 text-muted-foreground" aria-hidden="true" />;
}

interface StickerPickerPopoverProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onPickSticker: (item: StickerItem) => void;
  onPickEmoji: (emoji: string) => void;
  onPickGif: (gif: GifItem) => void;
  onPickGifFile?: () => void;
}

export function StickerPickerPopover({
  open,
  onOpenChange,
  onPickSticker,
  onPickEmoji,
  onPickGif,
  onPickGifFile,
}: StickerPickerPopoverProps) {
  const [mode, setMode] = useState<PickerMode>("sticker");
  const [subView, setSubView] = useState<SubView>(null);
  const [isExpanded, setIsExpanded] = useState(false);

  const popularStickers = useMediaCacheStore((s) => s.popularStickers);
  const onionStickers = useMediaCacheStore((s) => s.onionStickers);
  const recentStickers = useMediaCacheStore((s) => s.recentStickers);
  const recentEmojis = useMediaCacheStore((s) => s.recentEmojis);
  const ownedStickerPacks = useMediaCacheStore((s) => s.ownedStickerPacks);
  const localStickerPacks = useMediaCacheStore((s) => s.localStickerPacks);
  const stickerPackItems = useMediaCacheStore((s) => s.stickerPackItems);
  const stickerStorePacks = useMediaCacheStore((s) => s.stickerStorePacks);
  const stickerStoreLoading = useMediaCacheStore((s) => s.stickerStoreLoading);
  const stickerSearchResults = useMediaCacheStore((s) => s.stickerSearchResults);
  const stickerSearchLoading = useMediaCacheStore((s) => s.stickerSearchLoading);
  const recentGifs = useMediaCacheStore((s) => s.recentGifs);
  const trendingGifs = useMediaCacheStore((s) => s.trendingGifs);
  const trendingGifsLoading = useMediaCacheStore((s) => s.trendingGifsLoading);
  const trendingGifsLoaded = useMediaCacheStore((s) => s.trendingGifsLoaded);
  const trendingGifsHasMore = useMediaCacheStore((s) => s.trendingGifsHasMore);
  const trendingGifsError = useMediaCacheStore((s) => s.trendingGifsError);
  const gifSearchQuery = useMediaCacheStore((s) => s.gifSearchQuery);
  const gifSearchResults = useMediaCacheStore((s) => s.gifSearchResults);
  const gifSearchLoading = useMediaCacheStore((s) => s.gifSearchLoading);
  const gifSearchHasMore = useMediaCacheStore((s) => s.gifSearchHasMore);
  const gifSearchError = useMediaCacheStore((s) => s.gifSearchError);
  const gifCategories = useMediaCacheStore((s) => s.gifCategories);
  const gifCategoriesLoaded = useMediaCacheStore((s) => s.gifCategoriesLoaded);
  const gifCategoryItems = useMediaCacheStore((s) => s.gifCategoryItems);
  const gifCategoryLoading = useMediaCacheStore((s) => s.gifCategoryLoading);
  const gifCategoryHasMore = useMediaCacheStore((s) => s.gifCategoryHasMore);
  const gifCategoryError = useMediaCacheStore((s) => s.gifCategoryError);

  const recordRecentSticker = useMediaCacheStore((s) => s.recordRecentSticker);
  const recordRecentEmoji = useMediaCacheStore((s) => s.recordRecentEmoji);
  const recordRecentGif = useMediaCacheStore((s) => s.recordRecentGif);
  const setStickerStoreLoading = useMediaCacheStore((s) => s.setStickerStoreLoading);
  const setStickerSearchLoading = useMediaCacheStore((s) => s.setStickerSearchLoading);
  const setTrendingGifsLoading = useMediaCacheStore((s) => s.setTrendingGifsLoading);
  const beginGifSearch = useMediaCacheStore((s) => s.beginGifSearch);
  const clearGifSearch = useMediaCacheStore((s) => s.clearGifSearch);
  const setGifCategoryLoading = useMediaCacheStore((s) => s.setGifCategoryLoading);
  const enableGifSearch = useSettingsStore((s) => s.settings?.enable_gif_search ?? true);
  const addLocalStickerPack = useMediaCacheStore((s) => s.addLocalStickerPack);
  const removeLocalStickerPack = useMediaCacheStore((s) => s.removeLocalStickerPack);
  const moveLocalStickerPack = useMediaCacheStore((s) => s.moveLocalStickerPack);

  const pinnedPacks = useChatStore((s) => s.pinnedPacks);

  const [stickerQuery, setStickerQuery] = useState("");
  const [gifQuery, setGifQuery] = useState("");
  const [selectedGifCate, setSelectedGifCate] = useState<"trending" | "recent" | number>(
    "trending",
  );
  const gifSearchTimerRef = useRef<number | null>(null);
  const [activeSectionKey, setActiveSectionKey] = useState<string>("recent");

  useEffect(() => {
    if (open && ownedStickerPacks.length === 0) {
      void fetchOwnedStickerPacks();
    }
  }, [open, ownedStickerPacks.length]);

  useEffect(() => {
    if (subView === "store" && stickerStorePacks.length === 0) {
      setStickerStoreLoading(true);
      void fetchStickerStore();
    }
  }, [subView, stickerStorePacks.length, setStickerStoreLoading]);

  useEffect(() => {
    const trimmed = stickerQuery.trim();
    if (!trimmed) return;
    const timer = window.setTimeout(() => {
      setStickerSearchLoading(true);
      void searchStickers(trimmed);
    }, 260);
    return () => window.clearTimeout(timer);
  }, [stickerQuery, setStickerSearchLoading]);

  useEffect(() => {
    if (!open || mode !== "gif" || !enableGifSearch) return;
    if (!trendingGifsLoaded && !trendingGifsLoading) {
      setTrendingGifsLoading(true);
      void fetchTrendingGifs(0);
    }
    if (!gifCategoriesLoaded) {
      void fetchGifCategories();
    }
  }, [
    open,
    mode,
    enableGifSearch,
    trendingGifsLoaded,
    trendingGifsLoading,
    gifCategoriesLoaded,
    setTrendingGifsLoading,
  ]);

  useEffect(() => {
    if (gifSearchTimerRef.current !== null) {
      window.clearTimeout(gifSearchTimerRef.current);
      gifSearchTimerRef.current = null;
    }
    if (!open || mode !== "gif" || !enableGifSearch) return;
    const trimmed = gifQuery.trim();
    if (!trimmed || /^https:\/\//i.test(trimmed)) {
      clearGifSearch();
      return;
    }
    gifSearchTimerRef.current = window.setTimeout(() => {
      gifSearchTimerRef.current = null;
      beginGifSearch(trimmed);
      void searchGifs(trimmed, 0);
    }, 260);
    return () => {
      if (gifSearchTimerRef.current !== null) {
        window.clearTimeout(gifSearchTimerRef.current);
        gifSearchTimerRef.current = null;
      }
    };
  }, [open, mode, enableGifSearch, gifQuery, beginGifSearch, clearGifSearch]);

  const resolvedPacks = useMemo<ResolvedPack[]>(() => {
    const packs: ResolvedPack[] = [];
    const seenIds = new Set<number>();

    if (recentStickers.length > 0) {
      packs.push({
        key: "recent",
        id: "recent",
        name: "Gần đây",
        items: recentStickers,
        totalCount: recentStickers.length,
        source: "builtin",
      });
    }

    if (popularStickers.length > 0) {
      packs.push({
        key: "popular",
        id: "popular",
        name: "Phổ biến",
        items: popularStickers,
        totalCount: popularStickers.length,
        source: "builtin",
      });
    }

    if (onionStickers.length > 0) {
      packs.push({
        key: "onion",
        id: "onion",
        name: "Củ hành",
        items: onionStickers,
        totalCount: onionStickers.length,
        source: "builtin",
      });
    }

    for (const p of ownedStickerPacks) {
      if (p.id === 0 || seenIds.has(p.id)) continue;
      seenIds.add(p.id);
      const items = stickerPackItems[p.id] ?? [];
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

    for (const p of pinnedPacks) {
      if (seenIds.has(p.cate_id)) continue;
      seenIds.add(p.cate_id);
      const items = stickerPackItems[p.cate_id] ?? p.items;
      packs.push({
        key: String(p.cate_id),
        id: p.cate_id,
        name: p.name,
        items,
        totalCount: items.length,
        source: "pinned",
      });
    }

    for (const p of localStickerPacks) {
      if (seenIds.has(p.id)) continue;
      seenIds.add(p.id);
      const items = stickerPackItems[p.id] ?? [];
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
  }, [
    recentStickers,
    popularStickers,
    onionStickers,
    ownedStickerPacks,
    pinnedPacks,
    localStickerPacks,
    stickerPackItems,
  ]);

  // Pre-fetch the first couple of unloaded owned/local packs when opened so sections populate smoothly
  useEffect(() => {
    if (!open || mode !== "sticker" || subView !== null) return;
    const unloaded = resolvedPacks
      .filter(
        (p): p is ResolvedPack & { id: number } => typeof p.id === "number" && p.items.length === 0,
      )
      .slice(0, 3);
    for (const p of unloaded) {
      void fetchStickerPack(p.id, p.name);
    }
  }, [open, mode, subView, resolvedPacks]);

  const handleSelectSticker = (item: StickerItem) => {
    recordRecentSticker(item);
    onPickSticker(item);
    onOpenChange(false);
  };

  const handleSelectEmoji = (emoji: string) => {
    recordRecentEmoji(emoji);
    onPickEmoji(emoji);
  };

  const handleSelectGif = (gif: GifItem) => {
    recordRecentGif(gif);
    onPickGif(gif);
    onOpenChange(false);
  };

  return (
    <Popover
      open={open}
      onOpenChange={(nextOpen) => {
        onOpenChange(nextOpen);
        if (!nextOpen) {
          setSubView(null);
        }
      }}
    >
      <PopoverTrigger
        render={
          <Button
            type="button"
            variant="ghost"
            size="icon-lg"
            aria-label="Gửi nhãn dán và biểu tượng cảm xúc"
            title="Nhãn dán, Emoji & GIF"
            className={cn(
              "flex h-10 w-10 cursor-pointer items-center justify-center rounded-md transition-colors duration-150 hover:bg-black/5 hover:text-foreground dark:hover:bg-white/5",
              open ? "text-primary" : "text-muted-foreground",
            )}
          />
        }
      >
        <Smile className="size-5.5" strokeWidth={1.65} aria-hidden="true" />
      </PopoverTrigger>

      <PopoverContent
        side="top"
        align="start"
        className={cn(
          "flex flex-col overflow-hidden p-0 transition-[width,height] duration-150",
          isExpanded ? "h-130 w-105" : "h-105 w-89",
        )}
      >
        {subView ? (
          <div className="flex h-10 shrink-0 items-center border-b border-border px-1.5">
            <Button
              type="button"
              variant="ghost"
              size="icon-sm"
              aria-label="Quay lại"
              onClick={() => setSubView(null)}
              className="mr-1 shrink-0 text-muted-foreground hover:text-foreground"
            >
              <ChevronLeft className="size-4.5" aria-hidden="true" />
            </Button>
            <Tabs
              value={subView}
              onValueChange={(val: unknown) => {
                if (val === "store" || val === "manage") {
                  setSubView(val);
                }
              }}
              className="flex-1 gap-0"
            >
              <TabsList variant="line" className="h-10 w-full justify-start gap-2 rounded-none p-0">
                <TabsTrigger
                  value="store"
                  className="h-10 flex-1 rounded-none text-xs font-semibold tracking-wide uppercase after:bottom-0 after:bg-primary data-active:text-primary"
                >
                  Kho nhãn dán
                </TabsTrigger>
                <TabsTrigger
                  value="manage"
                  className="h-10 flex-1 rounded-none text-xs font-semibold tracking-wide uppercase after:bottom-0 after:bg-primary data-active:text-primary"
                >
                  Quản lý
                </TabsTrigger>
              </TabsList>
            </Tabs>
          </div>
        ) : (
          <div className="flex h-10 shrink-0 items-center border-b border-border">
            <Tabs
              value={mode}
              onValueChange={(val: unknown) => {
                if (val === "sticker" || val === "emoji" || val === "gif") {
                  setMode(val);
                }
              }}
              className="flex-1 gap-0"
            >
              <TabsList variant="line" className="h-10 w-full justify-start rounded-none p-0">
                <TabsTrigger
                  value="sticker"
                  className="h-10 flex-1 rounded-none text-xs font-semibold tracking-wide uppercase after:bottom-0 after:bg-primary data-active:text-primary"
                >
                  Nhãn dán
                </TabsTrigger>
                <TabsTrigger
                  value="emoji"
                  className="h-10 flex-1 rounded-none text-xs font-semibold tracking-wide uppercase after:bottom-0 after:bg-primary data-active:text-primary"
                >
                  Emoji
                </TabsTrigger>
                <TabsTrigger
                  value="gif"
                  className="h-10 flex-1 rounded-none text-xs font-semibold tracking-wide uppercase after:bottom-0 after:bg-primary data-active:text-primary"
                >
                  GIF
                </TabsTrigger>
              </TabsList>
            </Tabs>
            <div className="flex h-6 items-center border-l border-border px-1.5">
              <Tooltip>
                <TooltipTrigger
                  render={
                    <Button
                      type="button"
                      variant="ghost"
                      size="icon-sm"
                      aria-label={isExpanded ? "Thu gọn khung chọn" : "Mở rộng khung chọn"}
                      onClick={() => setIsExpanded((v) => !v)}
                      className="h-7 w-7 text-muted-foreground hover:text-foreground"
                    />
                  }
                >
                  {isExpanded ? (
                    <Minimize2 className="size-3.5" aria-hidden="true" />
                  ) : (
                    <Maximize2 className="size-3.5" aria-hidden="true" />
                  )}
                </TooltipTrigger>
                <TooltipContent side="top">{isExpanded ? "Thu gọn" : "Mở rộng"}</TooltipContent>
              </Tooltip>
            </div>
          </div>
        )}

        {subView === "store" ? (
          <StickerStoreView
            packs={stickerStorePacks}
            loading={stickerStoreLoading}
            ownedIds={
              new Set([
                ...ownedStickerPacks.map((p) => p.id),
                ...pinnedPacks.map((p: PinnedPackMeta) => p.cate_id),
                ...localStickerPacks.map((p) => p.id),
              ])
            }
            stickerPackItems={stickerPackItems}
            onDownload={(pack) => {
              addLocalStickerPack(pack);
              if (!stickerPackItems[pack.id]) {
                void fetchStickerPack(pack.id, pack.name);
              }
            }}
            onOpenPack={(pack) => {
              if (!stickerPackItems[pack.id]) {
                void fetchStickerPack(pack.id, pack.name);
              }
              setSubView(null);
              setMode("sticker");
              setActiveSectionKey(String(pack.id));
            }}
            onPickSticker={handleSelectSticker}
          />
        ) : subView === "manage" ? (
          <ManageStickersView
            packs={resolvedPacks.filter((p) => p.id !== "recent")}
            onRemove={(id) => removeLocalStickerPack(id)}
            onMove={(id, dir) => moveLocalStickerPack(id, dir)}
          />
        ) : mode === "sticker" ? (
          <StickerModeView
            packs={resolvedPacks}
            query={stickerQuery}
            onQueryChange={setStickerQuery}
            onSearchSubmit={(q) => {
              if (!q.trim()) return;
              setStickerSearchLoading(true);
              void searchStickers(q.trim());
            }}
            searchResults={stickerSearchResults}
            searchLoading={stickerSearchLoading}
            activeSectionKey={activeSectionKey}
            onSelectPack={(pack) => {
              setActiveSectionKey(pack.key);
              if (typeof pack.id === "number" && pack.items.length === 0) {
                void fetchStickerPack(pack.id, pack.name);
              }
            }}
            onPickSticker={handleSelectSticker}
            onOpenStore={() => setSubView("store")}
            onOpenManage={() => setSubView("manage")}
          />
        ) : mode === "emoji" ? (
          <EmojiModeView recentEmojis={recentEmojis} onPickEmoji={handleSelectEmoji} />
        ) : (
          <GifModeView
            enabled={enableGifSearch}
            query={gifQuery}
            onQueryChange={(val) => {
              setGifQuery(val);
              if (!val.trim()) {
                clearGifSearch();
              }
            }}
            onSearchSubmit={(q) => {
              const trimmed = q.trim();
              if (!trimmed || !enableGifSearch || /^https:\/\//i.test(trimmed)) return;
              if (gifSearchTimerRef.current !== null) {
                window.clearTimeout(gifSearchTimerRef.current);
                gifSearchTimerRef.current = null;
              }
              beginGifSearch(trimmed);
              void searchGifs(trimmed, 0);
            }}
            onRetry={() => {
              if (!enableGifSearch) return;
              const trimmed = gifQuery.trim();
              if (trimmed && !/^https:\/\//i.test(trimmed)) {
                beginGifSearch(trimmed);
                void searchGifs(trimmed, 0);
              } else if (typeof selectedGifCate === "number") {
                setGifCategoryLoading(selectedGifCate, true);
                void fetchGifsByCategory(selectedGifCate, 0);
              } else {
                setTrendingGifsLoading(true);
                void fetchTrendingGifs(0);
              }
            }}
            onLoadMore={() => {
              if (!enableGifSearch) return;
              const trimmed = gifQuery.trim();
              if (trimmed && !/^https:\/\//i.test(trimmed)) {
                beginGifSearch(trimmed, true);
                void searchGifs(trimmed, gifSearchResults.length);
              } else if (typeof selectedGifCate === "number") {
                const cur = gifCategoryItems[selectedGifCate] ?? [];
                setGifCategoryLoading(selectedGifCate, true);
                void fetchGifsByCategory(selectedGifCate, cur.length);
              } else {
                setTrendingGifsLoading(true);
                void fetchTrendingGifs(trendingGifs.length);
              }
            }}
            selectedCate={selectedGifCate}
            onSelectCate={(cate) => {
              setSelectedGifCate(cate);
              if (
                typeof cate === "number" &&
                !gifCategoryItems[cate]?.length &&
                !gifCategoryLoading[cate]
              ) {
                setGifCategoryLoading(cate, true);
                void fetchGifsByCategory(cate, 0);
              }
            }}
            recentGifs={recentGifs}
            categories={gifCategories}
            categoryItems={gifCategoryItems}
            categoryLoading={gifCategoryLoading}
            categoryHasMore={gifCategoryHasMore}
            categoryError={gifCategoryError}
            trendingGifs={trendingGifs}
            trendingLoading={trendingGifsLoading}
            trendingHasMore={trendingGifsHasMore}
            trendingError={trendingGifsError}
            searchQuery={gifSearchQuery}
            searchResults={gifSearchResults}
            searchLoading={gifSearchLoading}
            searchHasMore={gifSearchHasMore}
            searchError={gifSearchError}
            onPickGif={handleSelectGif}
            onPickGifFile={onPickGifFile}
          />
        )}
      </PopoverContent>
    </Popover>
  );
}

function StickerModeView({
  packs,
  query,
  onQueryChange,
  onSearchSubmit,
  searchResults,
  searchLoading,
  activeSectionKey,
  onSelectPack,
  onPickSticker,
  onOpenStore,
  onOpenManage,
}: {
  packs: ResolvedPack[];
  query: string;
  onQueryChange: (val: string) => void;
  onSearchSubmit: (val: string) => void;
  searchResults: StickerItem[];
  searchLoading: boolean;
  activeSectionKey: string;
  onSelectPack: (pack: ResolvedPack) => void;
  onPickSticker: (item: StickerItem) => void;
  onOpenStore: () => void;
  onOpenManage: () => void;
}) {
  const sectionRefs = useRef<Record<string, HTMLDivElement | null>>({});
  const stripRef = useRef<HTMLDivElement | null>(null);

  const scrollToSection = (pack: ResolvedPack) => {
    onSelectPack(pack);
    const el = sectionRefs.current[pack.key];
    if (el) {
      el.scrollIntoView({ behavior: "smooth", block: "start" });
    }
  };

  const scrollStrip = (delta: number) => {
    stripRef.current?.scrollBy({ left: delta, behavior: "smooth" });
  };

  const isSearching = query.trim().length > 0;

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="shrink-0 px-2.5 pt-2.5 pb-1.5">
        <div className="relative flex items-center">
          <Search
            className="pointer-events-none absolute left-2.5 size-3.5 text-muted-foreground"
            aria-hidden="true"
          />
          <Input
            value={query}
            onChange={(e) => onQueryChange(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                onSearchSubmit(query);
              }
            }}
            placeholder="Tìm nhãn dán…"
            className="h-8 rounded-full bg-muted/60 pr-7 pl-8 text-xs"
          />
          {query ? (
            <Button
              type="button"
              variant="ghost"
              size="icon-xs"
              aria-label="Xóa từ khóa tìm kiếm"
              onClick={() => onQueryChange("")}
              className="absolute right-1.5 h-5 w-5 rounded-full text-muted-foreground hover:text-foreground"
            >
              <X className="size-3" aria-hidden="true" />
            </Button>
          ) : null}
        </div>
      </div>

      <ScrollArea className="min-h-0 flex-1">
        <div className="flex flex-col gap-3 px-2.5 pb-2.5">
          {isSearching ? (
            <div>
              <div className="mb-1.5 flex items-center justify-between px-0.5 text-xs font-semibold text-muted-foreground">
                <span>Kết quả tìm kiếm</span>
                {!searchLoading ? (
                  <span className="tabular-nums">{searchResults.length}</span>
                ) : null}
              </div>
              {searchLoading ? (
                <div className="py-8 text-center text-xs text-muted-foreground">
                  Đang tìm nhãn dán…
                </div>
              ) : searchResults.length === 0 ? (
                <div className="py-8 text-center text-xs text-muted-foreground">
                  Không tìm thấy nhãn dán phù hợp.
                </div>
              ) : (
                <div className="grid grid-cols-4 gap-1">
                  {searchResults.map((item) => (
                    <StickerThumb
                      key={`search_${item.cate_id}_${item.sticker_id}`}
                      item={item}
                      onPick={() => onPickSticker(item)}
                    />
                  ))}
                </div>
              )}
            </div>
          ) : packs.length === 0 ? (
            <div className="py-10 text-center text-xs text-muted-foreground">
              Chưa có bộ nhãn dán nào. Nhấn + bên dưới để mở kho nhãn dán.
            </div>
          ) : (
            packs.map((pack) => (
              <div
                key={pack.key}
                ref={(el) => {
                  sectionRefs.current[pack.key] = el;
                }}
              >
                <div className="mb-1 flex items-center justify-between px-0.5 text-xs font-semibold text-muted-foreground">
                  <span className="truncate">{pack.name}</span>
                  {pack.totalCount > 0 ? (
                    <span className="ml-2 shrink-0 text-[11px] font-normal tabular-nums opacity-75">
                      {pack.totalCount}
                    </span>
                  ) : null}
                </div>
                {pack.items.length > 0 ? (
                  <div className="grid grid-cols-4 gap-1">
                    {pack.items.map((item) => (
                      <StickerThumb
                        key={`${pack.key}_${item.cate_id}_${item.sticker_id}`}
                        item={item}
                        onPick={() => onPickSticker(item)}
                      />
                    ))}
                  </div>
                ) : (
                  <div className="py-3 text-center">
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      className="text-xs text-muted-foreground"
                      onClick={() => onSelectPack(pack)}
                    >
                      Tải bộ nhãn dán
                    </Button>
                  </div>
                )}
              </div>
            ))
          )}
        </div>
      </ScrollArea>

      <div className="flex h-10 shrink-0 items-center border-t border-border bg-sidebar/70 px-1">
        <Button
          type="button"
          variant="ghost"
          size="icon-xs"
          aria-label="Cuộn danh sách bộ nhãn dán sang trái"
          onClick={() => scrollStrip(-120)}
          className="h-7 w-6 shrink-0 text-muted-foreground hover:text-foreground"
        >
          <ChevronLeft className="size-3.5" aria-hidden="true" />
        </Button>

        <div
          ref={stripRef}
          className="flex min-w-0 flex-1 scrollbar-none items-center gap-0.5 overflow-x-auto [&::-webkit-scrollbar]:hidden"
        >
          {packs.map((pack) => {
            const isActive = activeSectionKey === pack.key;
            return (
              <Button
                key={`bar_${pack.key}`}
                type="button"
                variant="ghost"
                size="icon-sm"
                title={pack.name}
                aria-label={pack.name}
                onClick={() => scrollToSection(pack)}
                className={cn(
                  "h-8 w-8 shrink-0 rounded-md p-1 transition-colors duration-150",
                  isActive
                    ? "bg-accent text-primary ring-1 ring-border"
                    : "text-muted-foreground hover:bg-accent/60 hover:text-foreground",
                )}
              >
                <PackIcon pack={pack} />
              </Button>
            );
          })}
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            title="Quản lý nhãn dán"
            aria-label="Quản lý nhãn dán"
            onClick={onOpenManage}
            className="h-8 w-8 shrink-0 rounded-md text-muted-foreground hover:bg-accent/60 hover:text-foreground"
          >
            <Settings className="size-4" aria-hidden="true" />
          </Button>
        </div>

        <Button
          type="button"
          variant="ghost"
          size="icon-xs"
          aria-label="Cuộn danh sách bộ nhãn dán sang phải"
          onClick={() => scrollStrip(120)}
          className="h-7 w-6 shrink-0 text-muted-foreground hover:text-foreground"
        >
          <ChevronRight className="size-3.5" aria-hidden="true" />
        </Button>

        <div className="ml-0.5 border-l border-border pl-1">
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            title="Kho nhãn dán"
            aria-label="Mở kho nhãn dán"
            onClick={onOpenStore}
            className="h-8 w-8 shrink-0 rounded-md text-muted-foreground hover:bg-accent/60 hover:text-foreground"
          >
            <Plus className="size-4.5" aria-hidden="true" />
          </Button>
        </div>
      </div>
    </div>
  );
}

function EmojiModeView({
  recentEmojis,
  onPickEmoji,
}: {
  recentEmojis: string[];
  onPickEmoji: (emoji: string) => void;
}) {
  const categories = Object.entries(EMOJI_CATEGORIES);
  const hasRecent = recentEmojis.length > 0;
  const [activeCategory, setActiveCategory] = useState<string>(
    hasRecent ? "recent" : (categories[0]?.[0] ?? "Smileys"),
  );
  const sectionRefs = useRef<Record<string, HTMLDivElement | null>>({});

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <ScrollArea className="min-h-0 flex-1">
        <div className="flex flex-col gap-3 p-2.5">
          {hasRecent ? (
            <div
              ref={(el) => {
                sectionRefs.current.recent = el;
              }}
            >
              <div className="mb-1 px-0.5 text-xs font-semibold text-muted-foreground">Gần đây</div>
              <div className="grid grid-cols-8 gap-0.5">
                {recentEmojis.map((emoji, idx) => (
                  <Button
                    key={`recent_emoji_${idx}`}
                    type="button"
                    variant="ghost"
                    onClick={() => onPickEmoji(emoji)}
                    className="flex h-9 w-full cursor-pointer items-center justify-center rounded-md p-0 text-xl leading-none hover:bg-accent"
                  >
                    {emoji}
                  </Button>
                ))}
              </div>
            </div>
          ) : null}
          {categories.map(([catKey, emojis]) => {
            const meta = EMOJI_CATEGORY_META[catKey];
            return (
              <div
                key={catKey}
                ref={(el) => {
                  sectionRefs.current[catKey] = el;
                }}
              >
                <div className="mb-1 px-0.5 text-xs font-semibold text-muted-foreground">
                  {meta?.label ?? catKey}
                </div>
                <div className="grid grid-cols-8 gap-0.5">
                  {emojis.map((emoji, idx) => (
                    <Button
                      key={`${catKey}_${idx}`}
                      type="button"
                      variant="ghost"
                      onClick={() => onPickEmoji(emoji)}
                      className="flex h-9 w-full cursor-pointer items-center justify-center rounded-md p-0 text-xl leading-none hover:bg-accent"
                    >
                      {emoji}
                    </Button>
                  ))}
                </div>
              </div>
            );
          })}
        </div>
      </ScrollArea>

      <div className="flex h-10 shrink-0 items-center justify-around border-t border-border bg-sidebar/70 px-1.5">
        {hasRecent ? (
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            title="Gần đây"
            aria-label="Gần đây"
            onClick={() => {
              setActiveCategory("recent");
              sectionRefs.current.recent?.scrollIntoView({
                behavior: "smooth",
                block: "start",
              });
            }}
            className={cn(
              "relative h-8 w-8 rounded-md transition-colors duration-150",
              activeCategory === "recent"
                ? "bg-accent text-primary"
                : "text-muted-foreground hover:bg-accent/60 hover:text-foreground",
            )}
          >
            <Clock className="size-4" aria-hidden="true" />
          </Button>
        ) : null}
        {categories.map(([catKey]) => {
          const meta = EMOJI_CATEGORY_META[catKey];
          const Icon = meta?.icon ?? Smile;
          const isActive = activeCategory === catKey;
          return (
            <Button
              key={`emoji_cat_${catKey}`}
              type="button"
              variant="ghost"
              size="icon-sm"
              title={meta?.label ?? catKey}
              aria-label={meta?.label ?? catKey}
              onClick={() => {
                setActiveCategory(catKey);
                sectionRefs.current[catKey]?.scrollIntoView({
                  behavior: "smooth",
                  block: "start",
                });
              }}
              className={cn(
                "relative h-8 w-8 rounded-md transition-colors duration-150",
                isActive
                  ? "bg-accent text-primary"
                  : "text-muted-foreground hover:bg-accent/60 hover:text-foreground",
              )}
            >
              <Icon className="size-4" aria-hidden="true" />
            </Button>
          );
        })}
      </div>
    </div>
  );
}

function parseDirectGifUrl(raw: string): GifItem | null {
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

function GifThumb({
  gif,
  index,
  labelPrefix,
  onPickGif,
}: {
  gif: GifItem;
  index: number;
  labelPrefix: string;
  onPickGif: (gif: GifItem) => void;
}) {
  const initialSrc = gif.thumb_url || gif.url;
  const [src, setSrc] = useState(initialSrc);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    setSrc(gif.thumb_url || gif.url);
    setFailed(false);
  }, [gif.thumb_url, gif.url]);

  return (
    <Button
      type="button"
      variant="ghost"
      onClick={() => onPickGif(gif)}
      aria-label={`${labelPrefix} ${index + 1}`}
      className="relative h-28 w-full overflow-hidden rounded-lg bg-muted/50 p-0 hover:bg-muted/70"
    >
      {failed || !src ? (
        <div className="flex h-full w-full items-center justify-center text-muted-foreground">
          <Film className="size-5" aria-hidden="true" />
        </div>
      ) : (
        <img
          src={src}
          alt="GIF"
          loading="lazy"
          decoding="async"
          onError={() => {
            if (src !== gif.url && gif.url) {
              setSrc(gif.url);
            } else {
              setFailed(true);
            }
          }}
          className="h-28 w-full object-cover"
        />
      )}
    </Button>
  );
}

function GifGrid({
  items,
  onPickGif,
  labelPrefix = "Gửi GIF",
}: {
  items: GifItem[];
  onPickGif: (gif: GifItem) => void;
  labelPrefix?: string;
}) {
  return (
    <div className="grid grid-cols-2 gap-1.5">
      {items.map((gif, index) => (
        <GifThumb
          key={`${gif.id}-${index}`}
          gif={gif}
          index={index}
          labelPrefix={labelPrefix}
          onPickGif={onPickGif}
        />
      ))}
    </div>
  );
}

function GifModeView({
  enabled,
  query,
  onQueryChange,
  onSearchSubmit,
  onRetry,
  onLoadMore,
  selectedCate,
  onSelectCate,
  recentGifs,
  categories,
  categoryItems,
  categoryLoading,
  categoryHasMore,
  categoryError,
  trendingGifs,
  trendingLoading,
  trendingHasMore,
  trendingError,
  searchQuery,
  searchResults,
  searchLoading,
  searchHasMore,
  searchError,
  onPickGif,
  onPickGifFile,
}: {
  enabled: boolean;
  query: string;
  onQueryChange: (val: string) => void;
  onSearchSubmit: (val: string) => void;
  onRetry: () => void;
  onLoadMore: () => void;
  selectedCate: "trending" | "recent" | number;
  onSelectCate: (cate: "trending" | "recent" | number) => void;
  recentGifs: GifItem[];
  categories: GifCategory[];
  categoryItems: Record<number, GifItem[] | undefined>;
  categoryLoading: Record<number, boolean | undefined>;
  categoryHasMore: Record<number, boolean | undefined>;
  categoryError: Record<number, string | null | undefined>;
  trendingGifs: GifItem[];
  trendingLoading: boolean;
  trendingHasMore: boolean;
  trendingError: string | null;
  searchQuery: string;
  searchResults: GifItem[];
  searchLoading: boolean;
  searchHasMore: boolean;
  searchError: string | null;
  onPickGif: (gif: GifItem) => void;
  onPickGifFile?: () => void;
}) {
  const trimmedQuery = query.trim();
  const directUrlGif = parseDirectGifUrl(trimmedQuery);
  const [directPreviewError, setDirectPreviewError] = useState(false);
  useEffect(() => {
    setDirectPreviewError(false);
  }, [directUrlGif?.url]);
  const isSearching = trimmedQuery.length > 0 && !directUrlGif;
  const searchMatchesQuery = searchQuery === trimmedQuery;

  const isRecentTab = !isSearching && selectedCate === "recent";
  const isCategoryTab = !isSearching && typeof selectedCate === "number";

  const items = isSearching
    ? searchMatchesQuery
      ? searchResults
      : []
    : isRecentTab
      ? recentGifs
      : isCategoryTab
        ? (categoryItems[selectedCate] ?? [])
        : trendingGifs;

  const isLoading = isSearching
    ? searchLoading || !searchMatchesQuery
    : isRecentTab
      ? false
      : isCategoryTab
        ? Boolean(categoryLoading[selectedCate])
        : trendingLoading;

  const hasMore = isSearching
    ? searchMatchesQuery && searchHasMore
    : isRecentTab
      ? false
      : isCategoryTab
        ? Boolean(categoryHasMore[selectedCate])
        : trendingHasMore;

  const activeError = isSearching
    ? searchError
    : isRecentTab
      ? null
      : isCategoryTab
        ? (categoryError[selectedCate] ?? null)
        : trendingError;

  if (!enabled) {
    return (
      <div className="flex min-h-0 flex-1 flex-col items-center justify-center gap-2 px-6 text-center">
        <div className="flex h-11 w-11 items-center justify-center rounded-full bg-muted text-muted-foreground">
          <Film className="size-5" aria-hidden="true" />
        </div>
        <div className="text-sm font-medium text-foreground">Tìm kiếm GIF đang tắt</div>
        <p className="text-xs leading-relaxed text-muted-foreground">
          Bật tùy chọn tìm kiếm GIF trong Cài đặt để duyệt và gửi GIF trực tuyến.
        </p>
      </div>
    );
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex shrink-0 items-center gap-1.5 px-2.5 pt-2.5 pb-1.5">
        <div className="relative flex min-w-0 flex-1 items-center">
          <Search
            className="pointer-events-none absolute left-2.5 size-3.5 text-muted-foreground"
            aria-hidden="true"
          />
          <Input
            value={query}
            onChange={(e) => onQueryChange(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                if (directUrlGif) {
                  onPickGif(directUrlGif);
                } else {
                  onSearchSubmit(query);
                }
              }
            }}
            placeholder="Tìm GIF hoặc dán link HTTPS…"
            aria-label="Tìm GIF"
            className="h-8 rounded-full bg-muted/60 pr-7 pl-8 text-xs"
          />
          {query ? (
            <Button
              type="button"
              variant="ghost"
              size="icon-xs"
              aria-label="Xóa từ khóa GIF"
              onClick={() => onQueryChange("")}
              className="absolute right-1.5 h-5 w-5 rounded-full text-muted-foreground hover:text-foreground"
            >
              <X className="size-3" aria-hidden="true" />
            </Button>
          ) : null}
        </div>
        {onPickGifFile ? (
          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="outline"
                  size="icon-sm"
                  aria-label="Chọn file GIF từ máy"
                  onClick={onPickGifFile}
                  className="h-8 w-8 shrink-0 rounded-full"
                >
                  <Upload className="size-3.5" aria-hidden="true" />
                </Button>
              }
            />
            <TooltipContent>Chọn file .gif từ máy</TooltipContent>
          </Tooltip>
        ) : null}
      </div>

      {!isSearching && !directUrlGif ? (
        <div
          className="flex shrink-0 items-center gap-1 overflow-x-auto px-2.5 pb-1.5"
          onWheel={(e) => {
            if (e.deltaY !== 0 && Math.abs(e.deltaX) < Math.abs(e.deltaY)) {
              e.currentTarget.scrollLeft += e.deltaY;
            }
          }}
        >
          {recentGifs.length > 0 ? (
            <Button
              type="button"
              variant={selectedCate === "recent" ? "secondary" : "ghost"}
              size="xs"
              onClick={() => onSelectCate("recent")}
              className="shrink-0 rounded-full text-xs"
            >
              <Clock className="mr-1 size-3" aria-hidden="true" />
              Gần đây
            </Button>
          ) : null}
          <Button
            type="button"
            variant={selectedCate === "trending" ? "secondary" : "ghost"}
            size="xs"
            onClick={() => onSelectCate("trending")}
            className="shrink-0 rounded-full text-xs"
          >
            <Flame className="mr-1 size-3" aria-hidden="true" />
            Thịnh hành
          </Button>
          {categories.map((cate) => (
            <Button
              key={cate.id}
              type="button"
              variant={selectedCate === cate.id ? "secondary" : "ghost"}
              size="xs"
              onClick={() => onSelectCate(cate.id)}
              className="shrink-0 rounded-full text-xs"
            >
              {cate.name}
            </Button>
          ))}
        </div>
      ) : null}

      <ScrollArea className="min-h-0 flex-1">
        <div className="flex flex-col gap-2.5 px-2.5 pb-2.5">
          {directUrlGif ? (
            <div className="flex flex-col gap-2 rounded-lg border border-border bg-muted/30 p-2.5">
              <div className="text-xs font-medium text-foreground">Gửi GIF từ liên kết ngoài</div>
              <Button
                type="button"
                variant="ghost"
                onClick={() => onPickGif(directUrlGif)}
                aria-label="Gửi GIF từ liên kết"
                className="relative h-36 w-full overflow-hidden rounded-lg bg-muted/50 p-0 hover:bg-muted/70"
              >
                {directPreviewError ? (
                  <div className="flex h-36 w-full flex-col items-center justify-center gap-1.5 px-3 text-center text-xs text-muted-foreground">
                    <Film className="size-5" aria-hidden="true" />
                    <span>Không thể tải ảnh xem trước từ liên kết này</span>
                  </div>
                ) : (
                  <img
                    src={directUrlGif.url}
                    alt="Xem trước GIF từ liên kết"
                    onError={() => setDirectPreviewError(true)}
                    className="h-36 w-full object-contain"
                  />
                )}
              </Button>
              <Button
                type="button"
                variant="default"
                size="xs"
                onClick={() => onPickGif(directUrlGif)}
              >
                Gửi GIF này
              </Button>
            </div>
          ) : (
            <>
              {!isSearching && selectedCate === "trending" && recentGifs.length > 0 ? (
                <div className="flex flex-col gap-1.5">
                  <div className="flex items-center gap-1 text-xs font-medium text-muted-foreground">
                    <Clock className="size-3" aria-hidden="true" />
                    <span>Gần đây</span>
                  </div>
                  <GifGrid
                    items={recentGifs.slice(0, 6)}
                    onPickGif={onPickGif}
                    labelPrefix="Gửi GIF gần đây"
                  />
                  <div className="pt-1 text-xs font-medium text-muted-foreground">Thịnh hành</div>
                </div>
              ) : null}

              {isLoading && items.length === 0 ? (
                <div className="flex h-44 flex-col items-center justify-center gap-2 text-xs text-muted-foreground">
                  <Loader2 className="size-5 animate-spin" aria-hidden="true" />
                  <span>{isSearching ? "Đang tìm GIF…" : "Đang tải GIF…"}</span>
                </div>
              ) : activeError && items.length === 0 ? (
                <div className="flex h-44 flex-col items-center justify-center gap-2 px-4 text-center">
                  <div className="flex h-10 w-10 items-center justify-center rounded-full bg-muted text-muted-foreground">
                    <Film className="size-4.5" aria-hidden="true" />
                  </div>
                  <p className="text-xs text-muted-foreground">{activeError}</p>
                  <Button type="button" variant="outline" size="xs" onClick={onRetry}>
                    Thử lại
                  </Button>
                </div>
              ) : items.length === 0 ? (
                <div className="flex h-44 flex-col items-center justify-center gap-2 px-4 text-center">
                  <div className="flex h-10 w-10 items-center justify-center rounded-full bg-muted text-muted-foreground">
                    <Film className="size-4.5" aria-hidden="true" />
                  </div>
                  <div className="text-xs font-medium text-foreground">
                    {isSearching
                      ? "Không tìm thấy GIF phù hợp"
                      : isRecentTab
                        ? "Chưa có GIF gửi gần đây"
                        : "Chưa có GIF nào"}
                  </div>
                  <p className="text-xs text-muted-foreground">
                    {isSearching
                      ? "Thử từ khóa khác hoặc dán trực tiếp liên kết HTTPS của ảnh GIF."
                      : "Vui lòng thử lại sau."}
                  </p>
                  {!isSearching && !isRecentTab ? (
                    <Button type="button" variant="outline" size="xs" onClick={onRetry}>
                      Thử lại
                    </Button>
                  ) : null}
                </div>
              ) : (
                <>
                  <GifGrid items={items} onPickGif={onPickGif} />
                  {hasMore ? (
                    <div className="flex justify-center pt-1">
                      <Button
                        type="button"
                        variant="outline"
                        size="xs"
                        disabled={isLoading}
                        onClick={onLoadMore}
                      >
                        {isLoading ? (
                          <>
                            <Loader2 className="mr-1 size-3 animate-spin" aria-hidden="true" />
                            Đang tải thêm…
                          </>
                        ) : (
                          "Tải thêm GIF"
                        )}
                      </Button>
                    </div>
                  ) : null}
                </>
              )}
            </>
          )}
        </div>
      </ScrollArea>
    </div>
  );
}

function StickerStoreView({
  packs,
  loading,
  ownedIds,
  stickerPackItems,
  onDownload,
  onOpenPack,
  onPickSticker,
}: {
  packs: StickerPackInfo[];
  loading: boolean;
  ownedIds: Set<number>;
  stickerPackItems: Record<number, StickerItem[] | undefined>;
  onDownload: (pack: StickerPackInfo) => void;
  onOpenPack: (pack: StickerPackInfo) => void;
  onPickSticker: (item: StickerItem) => void;
}) {
  const [filter, setFilter] = useState("");
  const filtered = useMemo(() => {
    const q = filter.trim().toLowerCase();
    if (!q) return packs;
    return packs.filter((p) => p.name.toLowerCase().includes(q));
  }, [packs, filter]);

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="shrink-0 px-2.5 pt-2.5 pb-1.5">
        <div className="relative flex items-center">
          <Search
            className="pointer-events-none absolute left-2.5 size-3.5 text-muted-foreground"
            aria-hidden="true"
          />
          <Input
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
            placeholder="Tìm bộ nhãn dán…"
            className="h-8 rounded-full bg-muted/60 pr-7 pl-8 text-xs"
          />
          {filter ? (
            <Button
              type="button"
              variant="ghost"
              size="icon-xs"
              aria-label="Xóa bộ lọc"
              onClick={() => setFilter("")}
              className="absolute right-1.5 h-5 w-5 rounded-full text-muted-foreground hover:text-foreground"
            >
              <X className="size-3" aria-hidden="true" />
            </Button>
          ) : null}
        </div>
      </div>

      <ScrollArea className="min-h-0 flex-1">
        <div className="flex flex-col divide-y divide-border/60 px-2.5 pb-2.5">
          {loading ? (
            <div className="py-10 text-center text-xs text-muted-foreground">
              Đang tải kho nhãn dán…
            </div>
          ) : filtered.length === 0 ? (
            <div className="py-10 text-center text-xs text-muted-foreground">
              Không có bộ nhãn dán nào phù hợp.
            </div>
          ) : (
            filtered.map((pack) => {
              const isAdded = ownedIds.has(pack.id);
              const previewItems = stickerPackItems[pack.id]?.slice(0, 4) ?? [];

              return (
                <div key={pack.id} className="flex flex-col gap-2 py-2.5">
                  <div className="flex items-center justify-between gap-2">
                    <div className="min-w-0">
                      <div className="flex items-center gap-1.5">
                        <span className="truncate text-sm font-semibold text-foreground">
                          {pack.name}
                        </span>
                      </div>
                      <div className="text-xs text-muted-foreground tabular-nums">
                        {pack.total_image} nhãn dán
                      </div>
                    </div>

                    {isAdded ? (
                      <Button
                        type="button"
                        variant="secondary"
                        size="sm"
                        onClick={() => onOpenPack(pack)}
                        className="h-7 shrink-0 px-3 text-xs"
                      >
                        Đã thêm
                      </Button>
                    ) : (
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        onClick={() => onDownload(pack)}
                        className="h-7 shrink-0 border-primary/50 px-3 text-xs text-primary hover:bg-primary/10 hover:text-primary"
                      >
                        Tải về
                      </Button>
                    )}
                  </div>

                  {previewItems.length > 0 ? (
                    <div className="grid grid-cols-4 gap-1">
                      {previewItems.map((item) => (
                        <StickerThumb
                          key={`store_prev_${pack.id}_${item.sticker_id}`}
                          item={item}
                          size="sm"
                          onPick={() => onPickSticker(item)}
                        />
                      ))}
                    </div>
                  ) : pack.icon_url ? (
                    <div className="flex items-center gap-2">
                      <img
                        src={pack.icon_url}
                        alt={pack.name}
                        loading="lazy"
                        decoding="async"
                        className="h-14 w-14 rounded-lg bg-muted/40 object-contain p-1"
                      />
                    </div>
                  ) : null}
                </div>
              );
            })
          )}
        </div>
      </ScrollArea>
    </div>
  );
}

function ManageStickersView({
  packs,
  onRemove,
  onMove,
}: {
  packs: ResolvedPack[];
  onRemove: (packId: number) => void;
  onMove: (packId: number, direction: "up" | "down") => void;
}) {
  const localPacks = packs.filter((p) => p.source === "local");

  return (
    <ScrollArea className="min-h-0 flex-1">
      <div className="flex flex-col gap-1 p-2.5">
        {packs.length === 0 ? (
          <div className="py-10 text-center text-xs text-muted-foreground">
            Chưa có bộ nhãn dán nào.
          </div>
        ) : (
          packs.map((pack) => {
            const isLocal = pack.source === "local" && typeof pack.id === "number";
            const localIndex = isLocal ? localPacks.findIndex((p) => p.id === pack.id) : -1;

            return (
              <div
                key={`manage_${pack.key}`}
                className="flex items-center gap-2.5 rounded-lg px-2 py-2 transition-colors duration-150 hover:bg-accent/50"
              >
                <GripVertical
                  className="size-4 shrink-0 text-muted-foreground/50"
                  aria-hidden="true"
                />
                <div className="flex h-11 w-11 shrink-0 items-center justify-center rounded-md bg-muted/40 p-1">
                  <PackIcon pack={pack} className="h-9 w-9" />
                </div>
                <div className="min-w-0 flex-1">
                  <div className="truncate text-sm font-medium text-foreground">{pack.name}</div>
                  <div className="text-xs text-muted-foreground tabular-nums">
                    {pack.totalCount} nhãn dán
                  </div>
                </div>

                {isLocal && typeof pack.id === "number" ? (
                  <div className="flex shrink-0 items-center gap-0.5">
                    {localPacks.length > 1 ? (
                      <>
                        <Button
                          type="button"
                          variant="ghost"
                          size="icon-xs"
                          disabled={localIndex <= 0}
                          aria-label={`Di chuyển ${pack.name} lên`}
                          onClick={() => onMove(pack.id as number, "up")}
                        >
                          <ArrowUp className="size-3.5" aria-hidden="true" />
                        </Button>
                        <Button
                          type="button"
                          variant="ghost"
                          size="icon-xs"
                          disabled={localIndex === -1 || localIndex >= localPacks.length - 1}
                          aria-label={`Di chuyển ${pack.name} xuống`}
                          onClick={() => onMove(pack.id as number, "down")}
                        >
                          <ArrowDown className="size-3.5" aria-hidden="true" />
                        </Button>
                      </>
                    ) : null}
                    <Button
                      type="button"
                      variant="ghost"
                      size="icon-sm"
                      aria-label={`Xóa bộ nhãn dán ${pack.name}`}
                      onClick={() => onRemove(pack.id as number)}
                      className="text-muted-foreground hover:bg-destructive hover:text-destructive-foreground"
                    >
                      <Trash2 className="size-4" aria-hidden="true" />
                    </Button>
                  </div>
                ) : (
                  <Badge variant="secondary" className="shrink-0 text-[11px]">
                    {pack.source === "builtin" ? "Mặc định" : "Sở hữu"}
                  </Badge>
                )}
              </div>
            );
          })
        )}
      </div>
    </ScrollArea>
  );
}
