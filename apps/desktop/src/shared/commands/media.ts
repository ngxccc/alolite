import { getIpcClient } from "@/shared/api/ipc";

export function suggestComposerStickers(text: string): Promise<void> {
  return getIpcClient().suggestComposerStickers(text);
}

export function searchStickers(query: string): Promise<void> {
  return getIpcClient().searchStickers(query);
}

export function fetchStickerStore(): Promise<void> {
  return getIpcClient().fetchStickerStore();
}

export function fetchOwnedStickerPacks(): Promise<void> {
  return getIpcClient().fetchOwnedStickerPacks();
}

export function fetchStickerPack(packId: number, packName: string): Promise<void> {
  return getIpcClient().fetchStickerPack(packId, packName);
}

export function fetchStickerDetail(stickerId: number): Promise<void> {
  return getIpcClient().fetchStickerDetail(stickerId);
}

export function fetchTrendingGifs(offset = 0, limit = 24): Promise<void> {
  return getIpcClient().fetchTrendingGifs(offset, limit);
}

export function searchGifs(keyword: string, offset = 0, limit = 24): Promise<void> {
  return getIpcClient().searchGifs(keyword, offset, limit);
}

export function fetchGifCategories(): Promise<void> {
  return getIpcClient().fetchGifCategories();
}

export function fetchGifsByCategory(cateId: number, offset = 0, limit = 24): Promise<void> {
  return getIpcClient().fetchGifsByCategory(cateId, offset, limit);
}

export function parseLinkPreview(url: string): Promise<void> {
  return getIpcClient().parseLinkPreview(url);
}

export function fetchMediaImage(key: string, url: string): Promise<boolean> {
  return getIpcClient().fetchMediaImage(key, url);
}
