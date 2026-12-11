import type { BusinessState } from "./types";
export type { BusinessState } from "./types";
import { create } from "zustand";
import { immer } from "zustand/middleware/immer";
import { getIpcClient } from "@/shared/api/ipc";
import type {
  CatalogListQuery,
  ProductDraft,
  ProductListQuery,
} from "@/shared/types/ipc.generated";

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

let businessReqSeq = 1;

function nextBusinessRequestId(prefix: string): string {
  businessReqSeq += 1;
  return `${prefix}_${Date.now()}_${businessReqSeq}`;
}

export function fetchBizAccount(friendId: string): Promise<void> {
  return getIpcClient().dispatchBusinessCommand({
    type: "GetBizAccount",
    payload: { request_id: nextBusinessRequestId("biz"), friend_id: friendId },
  });
}

export function listCatalogs(query?: Partial<CatalogListQuery>): Promise<void> {
  return getIpcClient().dispatchBusinessCommand({
    type: "ListCatalogs",
    payload: {
      request_id: nextBusinessRequestId("cat_list"),
      query: {
        limit: query?.limit ?? 20,
        page: query?.page ?? 0,
        last_product_id: query?.last_product_id ?? -1,
        version_list_catalog: query?.version_list_catalog ?? 0,
      },
    },
  });
}

export function createCatalog(
  catalogName: string,
  catalogPhoto: string | null = null,
): Promise<void> {
  return getIpcClient().dispatchBusinessCommand({
    type: "CreateCatalog",
    payload: {
      request_id: nextBusinessRequestId("cat_create"),
      catalog_name: catalogName,
      catalog_photo: catalogPhoto,
    },
  });
}

export function deleteCatalog(catalogId: string): Promise<void> {
  return getIpcClient().dispatchBusinessCommand({
    type: "DeleteCatalog",
    payload: {
      request_id: nextBusinessRequestId("cat_delete"),
      catalog_id: catalogId,
    },
  });
}

export function listProducts(
  catalogId: string,
  query?: Partial<Omit<ProductListQuery, "catalog_id">>,
): Promise<void> {
  return getIpcClient().dispatchBusinessCommand({
    type: "ListProducts",
    payload: {
      request_id: nextBusinessRequestId("prod_list"),
      query: {
        catalog_id: catalogId,
        limit: query?.limit ?? 20,
        page: query?.page ?? 0,
        version_catalog: query?.version_catalog ?? 0,
        last_product_id: query?.last_product_id ?? null,
      },
    },
  });
}

export function createProduct(draft: ProductDraft): Promise<void> {
  return getIpcClient().dispatchBusinessCommand({
    type: "CreateProduct",
    payload: {
      request_id: nextBusinessRequestId("prod_create"),
      draft,
    },
  });
}

export function deleteProducts(catalogId: string, productIds: string[]): Promise<void> {
  return getIpcClient().dispatchBusinessCommand({
    type: "DeleteProducts",
    payload: {
      request_id: nextBusinessRequestId("prod_delete"),
      catalog_id: catalogId,
      product_ids: productIds,
    },
  });
}
