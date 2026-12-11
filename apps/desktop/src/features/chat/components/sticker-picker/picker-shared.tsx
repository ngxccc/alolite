import { useEffect } from "react";
import { Clock, Flame, Package } from "lucide-react";
import { cn } from "cn";
import { getIpcClient } from "@/shared/api/ipc";
import { stickerThumbnailUrl } from "@/shared/domain/messages";
import { hasStickerSpriteMetadata } from "@/shared/domain/sticker-sprite";
import type { StickerItem } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { usePickerCatalogStore } from "@/stores";
import { AnimatedSticker } from "../animated-sticker";

export type PickerMode = "sticker" | "emoji" | "gif";
export type SubView = "store" | "manage" | null;

import type { ResolvedPack } from "../../utils/picker-catalog";
export type { ResolvedPack };

export function StickerThumb({
  item,
  onPick,
  size = "md",
}: {
  item: StickerItem;
  onPick: () => void;
  size?: "sm" | "md";
}) {
  const cachedDetail = usePickerCatalogStore((s) => s.stickerDetails[item.sticker_id]);
  const resolvedItem = hasStickerSpriteMetadata(item) ? item : (cachedDetail ?? item);
  const needsDetail =
    item.sticker_id > 0 &&
    !hasStickerSpriteMetadata(resolvedItem) &&
    !(item.cate_id === 0 && item.sticker_id >= 1 && item.sticker_id <= 30);

  useEffect(() => {
    if (!needsDetail) return;
    if (!usePickerCatalogStore.getState().beginStickerDetailFetch(item.sticker_id)) return;
    void getIpcClient().fetchStickerDetail(item.sticker_id);
  }, [needsDetail, item.sticker_id]);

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
      <AnimatedSticker
        stickerId={item.sticker_id}
        cateId={item.cate_id}
        item={resolvedItem}
        alt={item.label}
        size={size === "sm" ? 48 : 60}
        className="transition-transform duration-150 group-hover:scale-105"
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
