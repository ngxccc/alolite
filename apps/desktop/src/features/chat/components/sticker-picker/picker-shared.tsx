import { Clock, Flame, Package } from "lucide-react";
import { cn } from "cn";
import { stickerThumbnailUrl } from "@/shared/domain/messages";
import type { StickerItem } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";

export type PickerMode = "sticker" | "emoji" | "gif";
export type SubView = "store" | "manage" | null;

export interface ResolvedPack {
  key: string;
  id: number | "recent" | "popular" | "onion";
  name: string;
  iconUrl?: string;
  items: StickerItem[];
  totalCount: number;
  source: "builtin" | "owned" | "pinned" | "local";
}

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

export function PackIcon({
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
