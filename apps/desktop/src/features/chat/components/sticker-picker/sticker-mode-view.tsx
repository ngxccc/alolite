import { useRef } from "react";
import { ChevronLeft, ChevronRight, Plus, Search, Settings, X } from "lucide-react";
import { cn } from "cn";
import type { StickerItem } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { Input } from "@/shared/ui/input";
import { ScrollArea } from "@/shared/ui/scroll-area";
import { PackIcon, StickerThumb, type ResolvedPack } from "./picker-shared";

interface StickerModeViewProps {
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
}

export function StickerModeView({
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
}: StickerModeViewProps) {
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
            aria-label="Tìm nhãn dán"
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
