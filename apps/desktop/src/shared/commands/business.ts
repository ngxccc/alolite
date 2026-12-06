import { getIpcClient } from "@/shared/api/ipc";
import type {
  CatalogListQuery,
  ProductDraft,
  ProductListQuery,
  QuickMessageCreateDraft,
  QuickMessageUpdateDraft,
  ServerAutoReplyDraft,
} from "@/shared/types/ipc.generated";

let businessReqSeq = 1;

function nextBusinessRequestId(prefix: string): string {
  businessReqSeq += 1;
  return `${prefix}_${Date.now()}_${businessReqSeq}`;
}

export function syncQuickMessages(forceFull = false): Promise<void> {
  return getIpcClient().syncQuickMessages(forceFull);
}

export function createQuickMessage(draft: QuickMessageCreateDraft): Promise<void> {
  return getIpcClient().createQuickMessage(draft);
}

export function updateQuickMessage(itemId: number, draft: QuickMessageUpdateDraft): Promise<void> {
  return getIpcClient().updateQuickMessage(itemId, draft);
}

export function deleteQuickMessages(itemIds: number[]): Promise<void> {
  return getIpcClient().deleteQuickMessages(itemIds);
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

export function syncServerAutoReplyRules(): Promise<void> {
  return getIpcClient().syncServerAutoReplyRules();
}

export function createServerAutoReplyRule(draft: ServerAutoReplyDraft): Promise<void> {
  return getIpcClient().createServerAutoReplyRule(draft);
}

export function updateServerAutoReplyRule(id: number, draft: ServerAutoReplyDraft): Promise<void> {
  return getIpcClient().updateServerAutoReplyRule(id, draft);
}

export function deleteServerAutoReplyRule(id: number): Promise<void> {
  return getIpcClient().deleteServerAutoReplyRule(id);
}
