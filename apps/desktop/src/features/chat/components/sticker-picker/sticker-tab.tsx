import { useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowDown,
  ArrowUp,
  ChevronLeft,
  ChevronRight,
  GripVertical,
  Plus,
  Search,
  Settings,
  Trash2,
  X,
} from "lucide-react";
import { cn } from "cn";
import {
  fetchOwnedStickerPacks,
  fetchStickerPack,
  fetchStickerStore,
  searchStickers,
} from "@/shared/commands";
import type { PinnedPackMeta, StickerItem, StickerPackInfo } from "@/shared/types/ipc.generated";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import { Input } from "@/shared/ui/input";
import { ScrollArea } from "@/shared/ui/scroll-area";
import { useChatStore, usePickerCatalogStore } from "@/stores";
import { PackIcon, StickerThumb, type ResolvedPack, type SubView } from "./picker-shared";

export interface StickerTabProps {
  subView: SubView;
  onSubViewChange: (view: SubView) => void;
  activeSectionKey: string;
  onActiveSectionKeyChange: (key: string) => void;
  onPickSticker: (item: StickerItem) => void;
}

export function StickerTab({
  subView,
  onSubViewChange,
  activeSectionKey,
  onActiveSectionKeyChange,
  onPickSticker,
}: StickerTabProps) {
  const popularStickers = usePickerCatalogStore((s) => s.popularStickers);
  const onionStickers = usePickerCatalogStore((s) => s.onionStickers);
  const recentStickers = usePickerCatalogStore((s) => s.recentStickers);
  const ownedStickerPacks = usePickerCatalogStore((s) => s.ownedStickerPacks);
  const localStickerPacks = usePickerCatalogStore((s) => s.localStickerPacks);
  const stickerPackItems = usePickerCatalogStore((s) => s.stickerPackItems);
  const stickerStorePacks = usePickerCatalogStore((s) => s.stickerStorePacks);
  const stickerStoreLoading = usePickerCatalogStore((s) => s.stickerStoreLoading);
  const stickerSearchResults = usePickerCatalogStore((s) => s.stickerSearchResults);
  const stickerSearchLoading = usePickerCatalogStore((s) => s.stickerSearchLoading);

  const recordRecentSticker = usePickerCatalogStore((s) => s.recordRecentSticker);
  const setStickerStoreLoading = usePickerCatalogStore((s) => s.setStickerStoreLoading);
  const setStickerSearchLoading = usePickerCatalogStore((s) => s.setStickerSearchLoading);
  const addLocalStickerPack = usePickerCatalogStore((s) => s.addLocalStickerPack);
  const removeLocalStickerPack = usePickerCatalogStore((s) => s.removeLocalStickerPack);
  const moveLocalStickerPack = usePickerCatalogStore((s) => s.moveLocalStickerPack);

  const pinnedPacks = useChatStore((s) => s.pinnedPacks);

  const [stickerQuery, setStickerQuery] = useState("");

  useEffect(() => {
    if (ownedStickerPacks.length === 0) {
      void fetchOwnedStickerPacks();
    }
  }, [ownedStickerPacks.length]);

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
    if (subView !== null) return;
    const unloaded = resolvedPacks
      .filter(
        (p): p is ResolvedPack & { id: number } => typeof p.id === "number" && p.items.length === 0,
      )
      .slice(0, 3);
    for (const p of unloaded) {
      void fetchStickerPack(p.id, p.name);
    }
  }, [subView, resolvedPacks]);

  const handleSelectSticker = (item: StickerItem) => {
    recordRecentSticker(item);
    onPickSticker(item);
  };

  if (subView === "store") {
    return (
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
          onSubViewChange(null);
          onActiveSectionKeyChange(String(pack.id));
        }}
        onPickSticker={handleSelectSticker}
      />
    );
  }

  if (subView === "manage") {
    return (
      <ManageStickersView
        packs={resolvedPacks.filter((p) => p.id !== "recent")}
        onRemove={(id) => removeLocalStickerPack(id)}
        onMove={(id, dir) => moveLocalStickerPack(id, dir)}
      />
    );
  }

  return (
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
        onActiveSectionKeyChange(pack.key);
        if (typeof pack.id === "number" && pack.items.length === 0) {
          void fetchStickerPack(pack.id, pack.name);
        }
      }}
      onPickSticker={handleSelectSticker}
      onOpenStore={() => onSubViewChange("store")}
      onOpenManage={() => onSubViewChange("manage")}
    />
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
