import { useEffect, useMemo, useState } from "react";
import { getIpcClient } from "@/shared/api/ipc";
import type { StickerItem } from "@/shared/types/ipc.generated";
import { useChatStore, usePickerCatalogStore } from "@/stores";
import {
  collectOwnedStickerPackIds,
  resolveStickerPacks,
  selectPacksToPrefetch,
} from "../../utils/picker-catalog";
import type { ResolvedPack, SubView } from "./picker-shared";
import { StickerModeView } from "./sticker-mode-view";
import { ManageStickersView, StickerStoreView } from "./sticker-store-and-manage-views";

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
      void getIpcClient().fetchOwnedStickerPacks();
    }
  }, [ownedStickerPacks.length]);

  useEffect(() => {
    if (subView === "store" && stickerStorePacks.length === 0) {
      setStickerStoreLoading(true);
      void getIpcClient().fetchStickerStore();
    }
  }, [subView, stickerStorePacks.length, setStickerStoreLoading]);

  useEffect(() => {
    const trimmed = stickerQuery.trim();
    if (!trimmed) return;
    const timer = window.setTimeout(() => {
      setStickerSearchLoading(true);
      void getIpcClient().searchStickers(trimmed);
    }, 260);
    return () => window.clearTimeout(timer);
  }, [stickerQuery, setStickerSearchLoading]);

  const resolvedPacks = useMemo<ResolvedPack[]>(
    () =>
      resolveStickerPacks({
        recentStickers,
        popularStickers,
        onionStickers,
        ownedStickerPacks,
        pinnedPacks,
        localStickerPacks,
        stickerPackItems,
      }),
    [
      recentStickers,
      popularStickers,
      onionStickers,
      ownedStickerPacks,
      pinnedPacks,
      localStickerPacks,
      stickerPackItems,
    ],
  );

  // Pre-fetch the first couple of unloaded owned/local packs when opened so sections populate smoothly.
  useEffect(() => {
    if (subView !== null) return;
    for (const p of selectPacksToPrefetch(resolvedPacks, 3)) {
      void getIpcClient().fetchStickerPack(p.id, p.name);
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
        ownedIds={collectOwnedStickerPackIds(ownedStickerPacks, pinnedPacks, localStickerPacks)}
        stickerPackItems={stickerPackItems}
        onDownload={(pack) => {
          addLocalStickerPack(pack);
          if (!stickerPackItems[pack.id]) {
            void getIpcClient().fetchStickerPack(pack.id, pack.name);
          }
        }}
        onOpenPack={(pack) => {
          if (!stickerPackItems[pack.id]) {
            void getIpcClient().fetchStickerPack(pack.id, pack.name);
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
        void getIpcClient().searchStickers(q.trim());
      }}
      searchResults={stickerSearchResults}
      searchLoading={stickerSearchLoading}
      activeSectionKey={activeSectionKey}
      onSelectPack={(pack) => {
        onActiveSectionKeyChange(pack.key);
        if (typeof pack.id === "number" && pack.items.length === 0) {
          void getIpcClient().fetchStickerPack(pack.id, pack.name);
        }
      }}
      onPickSticker={handleSelectSticker}
      onOpenStore={() => onSubViewChange("store")}
      onOpenManage={() => onSubViewChange("manage")}
    />
  );
}
