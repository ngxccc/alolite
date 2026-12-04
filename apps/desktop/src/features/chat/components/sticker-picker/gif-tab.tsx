import { useEffect, useRef, useState } from "react";
import { Clock, Film, Flame, Loader2, Search, Upload, X } from "lucide-react";
import {
  fetchGifCategories,
  fetchGifsByCategory,
  fetchTrendingGifs,
  searchGifs,
} from "@/shared/commands";
import type { GifItem } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { Input } from "@/shared/ui/input";
import { ScrollArea } from "@/shared/ui/scroll-area";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/shared/ui/tooltip";
import { usePickerCatalogStore, useSettingsStore } from "@/stores";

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

export interface GifTabProps {
  onPickGif: (gif: GifItem) => void;
  onPickGifFile?: () => void;
}

export function GifTab({ onPickGif, onPickGifFile }: GifTabProps) {
  const enableGifSearch = useSettingsStore((s) => s.settings?.enable_gif_search ?? true);
  const recentGifs = usePickerCatalogStore((s) => s.recentGifs);
  const trendingGifs = usePickerCatalogStore((s) => s.trendingGifs);
  const trendingGifsLoading = usePickerCatalogStore((s) => s.trendingGifsLoading);
  const trendingGifsLoaded = usePickerCatalogStore((s) => s.trendingGifsLoaded);
  const trendingGifsHasMore = usePickerCatalogStore((s) => s.trendingGifsHasMore);
  const trendingGifsError = usePickerCatalogStore((s) => s.trendingGifsError);
  const gifSearchQuery = usePickerCatalogStore((s) => s.gifSearchQuery);
  const gifSearchResults = usePickerCatalogStore((s) => s.gifSearchResults);
  const gifSearchLoading = usePickerCatalogStore((s) => s.gifSearchLoading);
  const gifSearchHasMore = usePickerCatalogStore((s) => s.gifSearchHasMore);
  const gifSearchError = usePickerCatalogStore((s) => s.gifSearchError);
  const gifCategories = usePickerCatalogStore((s) => s.gifCategories);
  const gifCategoriesLoaded = usePickerCatalogStore((s) => s.gifCategoriesLoaded);
  const gifCategoryItems = usePickerCatalogStore((s) => s.gifCategoryItems);
  const gifCategoryLoading = usePickerCatalogStore((s) => s.gifCategoryLoading);
  const gifCategoryHasMore = usePickerCatalogStore((s) => s.gifCategoryHasMore);
  const gifCategoryError = usePickerCatalogStore((s) => s.gifCategoryError);

  const recordRecentGif = usePickerCatalogStore((s) => s.recordRecentGif);
  const setTrendingGifsLoading = usePickerCatalogStore((s) => s.setTrendingGifsLoading);
  const beginGifSearch = usePickerCatalogStore((s) => s.beginGifSearch);
  const clearGifSearch = usePickerCatalogStore((s) => s.clearGifSearch);
  const setGifCategoryLoading = usePickerCatalogStore((s) => s.setGifCategoryLoading);

  const [query, setQuery] = useState("");
  const [selectedCate, setSelectedCate] = useState<"trending" | "recent" | number>("trending");
  const gifSearchTimerRef = useRef<number | null>(null);
  const [directPreviewError, setDirectPreviewError] = useState(false);

  const trimmedQuery = query.trim();
  const directUrlGif = parseDirectGifUrl(trimmedQuery);

  useEffect(() => {
    setDirectPreviewError(false);
  }, [directUrlGif?.url]);

  useEffect(() => {
    if (!enableGifSearch) return;
    if (!trendingGifsLoaded && !trendingGifsLoading) {
      setTrendingGifsLoading(true);
      void fetchTrendingGifs(0);
    }
    if (!gifCategoriesLoaded) {
      void fetchGifCategories();
    }
  }, [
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
    if (!enableGifSearch) return;
    const trimmed = query.trim();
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
  }, [enableGifSearch, query, beginGifSearch, clearGifSearch]);

  const handleSelectGif = (gif: GifItem) => {
    recordRecentGif(gif);
    onPickGif(gif);
  };

  const handleQueryChange = (val: string) => {
    setQuery(val);
    if (!val.trim()) {
      clearGifSearch();
    }
  };

  const handleSearchSubmit = (q: string) => {
    const trimmed = q.trim();
    if (!trimmed || !enableGifSearch || /^https:\/\//i.test(trimmed)) return;
    if (gifSearchTimerRef.current !== null) {
      window.clearTimeout(gifSearchTimerRef.current);
      gifSearchTimerRef.current = null;
    }
    beginGifSearch(trimmed);
    void searchGifs(trimmed, 0);
  };

  const handleRetry = () => {
    if (!enableGifSearch) return;
    const trimmed = query.trim();
    if (trimmed && !/^https:\/\//i.test(trimmed)) {
      beginGifSearch(trimmed);
      void searchGifs(trimmed, 0);
    } else if (typeof selectedCate === "number") {
      setGifCategoryLoading(selectedCate, true);
      void fetchGifsByCategory(selectedCate, 0);
    } else {
      setTrendingGifsLoading(true);
      void fetchTrendingGifs(0);
    }
  };

  const handleLoadMore = () => {
    if (!enableGifSearch) return;
    const trimmed = query.trim();
    if (trimmed && !/^https:\/\//i.test(trimmed)) {
      beginGifSearch(trimmed, true);
      void searchGifs(trimmed, gifSearchResults.length);
    } else if (typeof selectedCate === "number") {
      const cur = gifCategoryItems[selectedCate] ?? [];
      setGifCategoryLoading(selectedCate, true);
      void fetchGifsByCategory(selectedCate, cur.length);
    } else {
      setTrendingGifsLoading(true);
      void fetchTrendingGifs(trendingGifs.length);
    }
  };

  const handleSelectCate = (cate: "trending" | "recent" | number) => {
    setSelectedCate(cate);
    if (typeof cate === "number" && !gifCategoryItems[cate]?.length && !gifCategoryLoading[cate]) {
      setGifCategoryLoading(cate, true);
      void fetchGifsByCategory(cate, 0);
    }
  };

  const isSearching = trimmedQuery.length > 0 && !directUrlGif;
  const searchMatchesQuery = gifSearchQuery === trimmedQuery;

  const isRecentTab = !isSearching && selectedCate === "recent";
  const isCategoryTab = !isSearching && typeof selectedCate === "number";

  const items = isSearching
    ? searchMatchesQuery
      ? gifSearchResults
      : []
    : isRecentTab
      ? recentGifs
      : isCategoryTab
        ? (gifCategoryItems[selectedCate] ?? [])
        : trendingGifs;

  const isLoading = isSearching
    ? gifSearchLoading || !searchMatchesQuery
    : isRecentTab
      ? false
      : isCategoryTab
        ? Boolean(gifCategoryLoading[selectedCate])
        : trendingGifsLoading;

  const hasMore = isSearching
    ? searchMatchesQuery && gifSearchHasMore
    : isRecentTab
      ? false
      : isCategoryTab
        ? Boolean(gifCategoryHasMore[selectedCate])
        : trendingGifsHasMore;

  const activeError = isSearching
    ? gifSearchError
    : isRecentTab
      ? null
      : isCategoryTab
        ? (gifCategoryError[selectedCate] ?? null)
        : trendingGifsError;

  if (!enableGifSearch) {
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
            onChange={(e) => handleQueryChange(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                if (directUrlGif) {
                  handleSelectGif(directUrlGif);
                } else {
                  handleSearchSubmit(query);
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
              onClick={() => handleQueryChange("")}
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
              onClick={() => handleSelectCate("recent")}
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
            onClick={() => handleSelectCate("trending")}
            className="shrink-0 rounded-full text-xs"
          >
            <Flame className="mr-1 size-3" aria-hidden="true" />
            Thịnh hành
          </Button>
          {gifCategories.map((cate) => (
            <Button
              key={cate.id}
              type="button"
              variant={selectedCate === cate.id ? "secondary" : "ghost"}
              size="xs"
              onClick={() => handleSelectCate(cate.id)}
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
                onClick={() => handleSelectGif(directUrlGif)}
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
                onClick={() => handleSelectGif(directUrlGif)}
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
                    onPickGif={handleSelectGif}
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
                  <Button type="button" variant="outline" size="xs" onClick={handleRetry}>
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
                    <Button type="button" variant="outline" size="xs" onClick={handleRetry}>
                      Thử lại
                    </Button>
                  ) : null}
                </div>
              ) : (
                <>
                  <GifGrid items={items} onPickGif={handleSelectGif} />
                  {hasMore ? (
                    <div className="flex justify-center pt-1">
                      <Button
                        type="button"
                        variant="outline"
                        size="xs"
                        disabled={isLoading}
                        onClick={handleLoadMore}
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
