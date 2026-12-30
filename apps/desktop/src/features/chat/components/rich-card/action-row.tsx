import { ExternalLink } from "lucide-react";
import { getIpcClient } from "@/shared/api/ipc";
import { isSafeCardUrl } from "@/shared/domain/messages";
import type { CardActionButton } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { useChatStore, usePickerCatalogStore, useUIStore } from "@/stores";
import { openSafeLink } from "./helpers";

const CARD_ACTION_LABELS: Record<string, string> = {
  "action.group.open.admintool": "Quản lý nhóm",
  "action.open.sendsticker": "Gửi lời chào",
  "action.open.reminder": "Xem nhắc hẹn",
  "action.open.calendar.event": "Xem sự kiện",
};

function resolveCardActionLabel(act: CardActionButton): string {
  const mapped = CARD_ACTION_LABELS[act.action_id];
  if (mapped && (!act.title || act.title === act.action_id)) {
    return mapped;
  }
  return act.title || act.action_id;
}

export function ActionRow({
  actions,
  onNotify,
}: {
  actions: readonly CardActionButton[];
  onNotify?: (message: string) => void;
}) {
  if (actions.length === 0) return null;
  return (
    <div className="mt-2 flex flex-wrap gap-1.5">
      {actions.map((act, idx) => {
        const safeHref = isSafeCardUrl(act.href);
        const label = resolveCardActionLabel(act);
        return (
          <Button
            key={`${act.action_id}-${idx}`}
            type="button"
            variant="outline"
            size="xs"
            onClick={() => {
              if (act.action_id === "action.group.open.admintool") {
                if (!useChatStore.getState().infoDrawerOpen) {
                  useChatStore.getState().toggleInfoDrawer();
                }
                useUIStore.getState().setInfoDrawerView("manage");
                return;
              }
              if (act.action_id === "action.open.reminder") {
                if (!useChatStore.getState().infoDrawerOpen) {
                  useChatStore.getState().toggleInfoDrawer();
                }
                useUIStore.getState().setInfoDrawerView("board");
                return;
              }
              if (act.action_id === "action.open.sendsticker") {
                const { selectedThreadId, threadsById } = useChatStore.getState();
                const activeThread = selectedThreadId ? threadsById[selectedThreadId] : undefined;
                let parsedSticker: { id: number; cateId: number; type: number } | null = null;
                if (act.data) {
                  try {
                    const raw = JSON.parse(act.data) as {
                      stickerList?: {
                        id?: number;
                        catId?: number;
                        cateId?: number;
                        type?: number;
                      }[];
                      id?: number;
                      catId?: number;
                      cateId?: number;
                      type?: number;
                    };
                    const item = raw.stickerList?.[0] ?? raw;
                    const sid = Number(item.id);
                    const cid = Number(item.cateId ?? item.catId ?? 0);
                    const stype = Number(item.type ?? 1);
                    if (Number.isFinite(sid) && sid > 0) {
                      parsedSticker = { id: sid, cateId: cid, type: stype };
                    }
                  } catch {
                    parsedSticker = null;
                  }
                }
                if (activeThread && !parsedSticker) {
                  const catalog = usePickerCatalogStore.getState();
                  const pool = [
                    ...catalog.popularStickers,
                    ...catalog.onionStickers,
                    ...catalog.recentStickers,
                  ];
                  const helloItem =
                    pool.find((s) => /hello|hi|chào/i.test(s.label)) ?? pool[0] ?? null;
                  if (helloItem) {
                    parsedSticker = {
                      id: helloItem.sticker_id,
                      cateId: helloItem.cate_id,
                      type: helloItem.sticker_type,
                    };
                  }
                }
                if (activeThread && parsedSticker) {
                  void getIpcClient().sendSticker(
                    activeThread.id,
                    parsedSticker.id,
                    parsedSticker.cateId,
                    parsedSticker.type,
                    activeThread.is_group,
                  );
                } else if (activeThread) {
                  void getIpcClient()
                    .searchStickers("hello")
                    .then(() => {
                      const found = usePickerCatalogStore.getState().stickerSearchResults[0];
                      if (found) {
                        return getIpcClient().sendSticker(
                          activeThread.id,
                          found.sticker_id,
                          found.cate_id,
                          found.sticker_type,
                          activeThread.is_group,
                        );
                      }
                      onNotify?.("Chưa tải được sticker lời chào, hãy thử mở bảng sticker");
                      return undefined;
                    });
                }
                return;
              }
              if (safeHref) {
                openSafeLink(safeHref);
              } else {
                onNotify?.(label || "Thao tác không khả dụng trên bản máy tính");
              }
            }}
          >
            <span>{label}</span>
            {safeHref ? <ExternalLink className="h-3 w-3" aria-hidden="true" /> : null}
          </Button>
        );
      })}
    </div>
  );
}
