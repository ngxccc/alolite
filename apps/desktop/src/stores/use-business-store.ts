import { create } from "zustand";
import { immer } from "zustand/middleware/immer";
import type {
  BizAccountProfile,
  CatalogItem,
  CatalogListPage,
  ProductCatalogItem,
  ProductListPage,
  QuickMessageItem,
  QuickMessagesSnapshot,
  ServerAutoReplyRule,
  ServerAutoReplySnapshot,
} from "@/shared/types/ipc.generated";

export interface BusinessState {
  quickMessages: QuickMessageItem[];
  quickMessagesVersion: number;
  ownBizProfile: BizAccountProfile | null;
  ownBizCheckedForUin: string | null;
  catalogs: CatalogItem[];
  catalogsVersion: number;
  selectedCatalogId: string | null;
  productsByCatalogId: Record<string, ProductCatalogItem[]>;
  serverAutoReplyRules: ServerAutoReplyRule[];
  serverAutoReplyVersion: number;

  setQuickMessages: (snapshot: QuickMessagesSnapshot) => void;
  setOwnBizProfile: (profile: BizAccountProfile, checkedUin?: string) => void;
  markOwnBizChecked: (uin: string) => void;
  clearOwnBizChecked: () => void;
  setCatalogs: (page: CatalogListPage) => void;
  upsertCatalog: (item: CatalogItem, version?: number) => void;
  removeCatalog: (catalogId: string) => void;
  setSelectedCatalogId: (catalogId: string | null) => void;
  setCatalogProducts: (catalogId: string, page: ProductListPage) => void;
  upsertProduct: (item: ProductCatalogItem) => void;
  removeProducts: (catalogId: string, deletedIds: string[]) => void;
  setServerAutoReplyRules: (snapshot: ServerAutoReplySnapshot) => void;
  resetBusiness: () => void;
}

export const useBusinessStore = create<BusinessState>()(
  immer((set) => ({
    quickMessages: [],
    quickMessagesVersion: 0,
    ownBizProfile: null,
    ownBizCheckedForUin: null,
    catalogs: [],
    catalogsVersion: 0,
    selectedCatalogId: null,
    productsByCatalogId: {},
    serverAutoReplyRules: [],
    serverAutoReplyVersion: 0,

    setQuickMessages: (snapshot) =>
      set((state) => {
        state.quickMessages = snapshot.items;
        state.quickMessagesVersion = snapshot.version;
      }),

    setOwnBizProfile: (profile, checkedUin) =>
      set((state) => {
        state.ownBizProfile = profile;
        state.ownBizCheckedForUin = checkedUin ?? profile.user_id;
      }),

    markOwnBizChecked: (uin) =>
      set((state) => {
        state.ownBizCheckedForUin = uin;
      }),

    clearOwnBizChecked: () =>
      set((state) => {
        state.ownBizCheckedForUin = null;
      }),

    setCatalogs: (page) =>
      set((state) => {
        state.catalogs = page.items;
        state.catalogsVersion = page.version;
        if (
          state.selectedCatalogId !== null &&
          !page.items.some((c) => c.id === state.selectedCatalogId)
        ) {
          state.selectedCatalogId = page.items[0]?.id ?? null;
        } else if (state.selectedCatalogId === null && page.items.length > 0) {
          state.selectedCatalogId = page.items[0]?.id ?? null;
        }
      }),

    upsertCatalog: (item, version) =>
      set((state) => {
        const idx = state.catalogs.findIndex((c) => c.id === item.id);
        if (idx >= 0) {
          state.catalogs[idx] = item;
        } else {
          state.catalogs.unshift(item);
        }
        if (typeof version === "number" && version > 0) {
          state.catalogsVersion = version;
        }
        state.selectedCatalogId ??= item.id;
      }),

    removeCatalog: (catalogId) =>
      set((state) => {
        state.catalogs = state.catalogs.filter((c) => c.id !== catalogId);
        delete state.productsByCatalogId[catalogId];
        if (state.selectedCatalogId === catalogId) {
          state.selectedCatalogId = state.catalogs[0]?.id ?? null;
        }
      }),

    setSelectedCatalogId: (catalogId) =>
      set((state) => {
        state.selectedCatalogId = catalogId;
      }),

    setCatalogProducts: (catalogId, page) =>
      set((state) => {
        state.productsByCatalogId[catalogId] = page.items;
      }),

    upsertProduct: (item) =>
      set((state) => {
        const list = state.productsByCatalogId[item.catalog_id] ?? [];
        const idx = list.findIndex((p) => p.product_id === item.product_id);
        if (idx >= 0) {
          list[idx] = item;
        } else {
          list.unshift(item);
          const cat = state.catalogs.find((c) => c.id === item.catalog_id);
          if (cat) {
            cat.total_product += 1;
          }
        }
        state.productsByCatalogId[item.catalog_id] = list;
      }),

    removeProducts: (catalogId, deletedIds) =>
      set((state) => {
        const current = state.productsByCatalogId[catalogId];
        if (!current) return;
        const removed = new Set(deletedIds);
        const beforeLen = current.length;
        state.productsByCatalogId[catalogId] = current.filter((p) => !removed.has(p.product_id));
        const removedCount = beforeLen - state.productsByCatalogId[catalogId].length;
        if (removedCount > 0) {
          const cat = state.catalogs.find((c) => c.id === catalogId);
          if (cat) {
            cat.total_product = Math.max(0, cat.total_product - removedCount);
          }
        }
      }),

    setServerAutoReplyRules: (snapshot) =>
      set((state) => {
        state.serverAutoReplyRules = snapshot.rules;
        state.serverAutoReplyVersion = snapshot.version;
      }),

    resetBusiness: () =>
      set((state) => {
        state.quickMessages = [];
        state.quickMessagesVersion = 0;
        state.ownBizProfile = null;
        state.ownBizCheckedForUin = null;
        state.catalogs = [];
        state.catalogsVersion = 0;
        state.selectedCatalogId = null;
        state.productsByCatalogId = {};
        state.serverAutoReplyRules = [];
        state.serverAutoReplyVersion = 0;
      }),
  })),
);
