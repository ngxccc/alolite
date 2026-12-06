import { beforeEach, describe, expect, it } from "bun:test";
import { dispatchCoreEvent } from "./core-event-router";
import { resetAccountSession } from "./session-reset";
import { useAuthStore } from "./use-auth-store";
import { useBusinessStore } from "./use-business-store";

describe("useBusinessStore & CoreEvent routing", () => {
  beforeEach(() => {
    resetAccountSession();
    useAuthStore.getState().setLoggedIn({ uin: "u_biz_1", displayName: "Shop", avatar: null });
  });

  it("routes QuickMessagesSynced, ServerAutoReplyRulesSynced, and Business events and resets on session reset", () => {
    dispatchCoreEvent({
      type: "QuickMessagesSynced",
      payload: {
        snapshot: {
          version: 3,
          cursor: 1,
          items: [
            {
              id: 10,
              keyword: "hi",
              title: "Xin chào",
              message_params: null,
              msg_type: 0,
              media_json: null,
              created_ts: 1000,
              updated_ts: 1000,
            },
          ],
        },
      },
    });
    expect(useBusinessStore.getState().quickMessages.length).toBe(1);
    expect(useBusinessStore.getState().quickMessagesVersion).toBe(3);

    dispatchCoreEvent({
      type: "Business",
      payload: {
        type: "BizAccountLoaded",
        payload: {
          request_id: "biz_1",
          profile: {
            user_id: "u_biz_1",
            pkg_id: 2,
            is_business: true,
            biz: {
              description: "AloLite Store",
              category: "TechnologyAndDevices",
              address: "HCM",
              website: "https://example.com",
              email: "shop@example.com",
            },
            setting_start_page: null,
          },
        },
      },
    });
    expect(useBusinessStore.getState().ownBizProfile?.is_business).toBe(true);

    dispatchCoreEvent({
      type: "Business",
      payload: {
        type: "CatalogsLoaded",
        payload: {
          request_id: "cat_1",
          page: {
            version: 1,
            has_more: false,
            items: [
              {
                id: "cat_100",
                name: "Sản phẩm nổi bật",
                version: 1,
                owner_id: "u_biz_1",
                is_default: true,
                path: null,
                catalog_photo: null,
                total_product: 1,
                created_time: 1000,
              },
            ],
          },
        },
      },
    });
    expect(useBusinessStore.getState().catalogs.length).toBe(1);
    expect(useBusinessStore.getState().selectedCatalogId).toBe("cat_100");

    dispatchCoreEvent({
      type: "ServerAutoReplyRulesSynced",
      payload: {
        snapshot: {
          version: 2,
          rules: [
            {
              id: 7,
              enable: true,
              content: "Shop sẽ phản hồi sớm",
              start_time: 0,
              end_time: 0,
              recurrence: [],
              scope: "everyone",
              uids: [],
              weight: 1,
              created_time: 1000,
              modified_time: 1000,
            },
          ],
        },
      },
    });
    expect(useBusinessStore.getState().serverAutoReplyRules.length).toBe(1);

    resetAccountSession();
    const afterReset = useBusinessStore.getState();
    expect(afterReset.quickMessages).toEqual([]);
    expect(afterReset.ownBizProfile).toBeNull();
    expect(afterReset.catalogs).toEqual([]);
    expect(afterReset.serverAutoReplyRules).toEqual([]);
  });
});
