import { useMemo, useState } from "react";
import { ArrowDown, ArrowUp, GripVertical, Search, Trash2, X } from "lucide-react";
import type { StickerItem, StickerPackInfo } from "@/shared/types/ipc.generated";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import { Input } from "@/shared/ui/input";
import { ScrollArea } from "@/shared/ui/scroll-area";
import { filterStoreStickerPacks } from "../../utils/picker-catalog";
import { PackIcon, StickerThumb, type ResolvedPack } from "./picker-shared";

interface StickerStoreViewProps {
  packs: StickerPackInfo[];
  loading: boolean;
  ownedIds: Set<number>;
  stickerPackItems: Record<number, StickerItem[] | undefined>;
  onDownload: (pack: StickerPackInfo) => void;
  onOpenPack: (pack: StickerPackInfo) => void;
  onPickSticker: (item: StickerItem) => void;
}

export function StickerStoreView({
  packs,
  loading,
  ownedIds,
  stickerPackItems,
  onDownload,
  onOpenPack,
  onPickSticker,
}: StickerStoreViewProps) {
  const [filter, setFilter] = useState("");
  const filtered = useMemo(() => filterStoreStickerPacks(packs, filter), [packs, filter]);

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="shrink-0 px-2.5 pt-2.5 pb-1.5">
        <div className="relative flex items-center">
          <Search
            className="pointer-events-none absolute left-2.5 size-3.5 text-muted-foreground"
            aria-hidden="true"
          />
          <Input
            aria-label="Tìm bộ nhãn dán"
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

interface ManageStickersViewProps {
  packs: ResolvedPack[];
  onRemove: (packId: number) => void;
  onMove: (packId: number, direction: "up" | "down") => void;
}

export function ManageStickersView({ packs, onRemove, onMove }: ManageStickersViewProps) {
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
