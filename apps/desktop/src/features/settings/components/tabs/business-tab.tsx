import { useEffect, useState } from "react";
import { Briefcase, Package, Plus, RefreshCw, Trash2 } from "lucide-react";
import {
  createCatalog,
  createProduct,
  createServerAutoReplyRule,
  deleteCatalog,
  deleteProducts,
  deleteServerAutoReplyRule,
  fetchBizAccount,
  formatIpcError,
  listCatalogs,
  listProducts,
  syncServerAutoReplyRules,
  updateServerAutoReplyRule,
} from "@/shared/commands";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import { Input } from "@/shared/ui/input";
import { Switch } from "@/shared/ui/switch";
import { useAuthStore, useBusinessStore, useUIStore } from "@/stores";
import { SectionHeading, SettingCard } from "../primitives";
import type { ProductCatalogItem } from "@/shared/types/ipc.generated";
import type { SettingsTabProps } from "../types";

const EMPTY_PRODUCTS: ProductCatalogItem[] = [];

export function BusinessTab(_props: SettingsTabProps) {
  const showToast = useUIStore((s) => s.showToast);
  const ownUin = useAuthStore((s) => s.uin);
  const ownBizProfile = useBusinessStore((s) => s.ownBizProfile);
  const catalogs = useBusinessStore((s) => s.catalogs);
  const selectedCatalogId = useBusinessStore((s) => s.selectedCatalogId);
  const setSelectedCatalogId = useBusinessStore((s) => s.setSelectedCatalogId);
  const activeProducts = useBusinessStore((s) =>
    selectedCatalogId
      ? (s.productsByCatalogId[selectedCatalogId] ?? EMPTY_PRODUCTS)
      : EMPTY_PRODUCTS,
  );
  const serverAutoReplyRules = useBusinessStore((s) => s.serverAutoReplyRules);

  const [refreshing, setRefreshing] = useState(false);
  const [newCatalogName, setNewCatalogName] = useState("");
  const [newProductName, setNewProductName] = useState("");
  const [newProductPrice, setNewProductPrice] = useState("");
  const [newProductDesc, setNewProductDesc] = useState("");
  const [newAutoReplyContent, setNewAutoReplyContent] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    void listCatalogs().catch((err) =>
      showToast(`Không thể tải danh mục sản phẩm: ${formatIpcError(err)}`, "error"),
    );
    void syncServerAutoReplyRules().catch((err) =>
      showToast(`Không thể tải trả lời tự động: ${formatIpcError(err)}`, "error"),
    );
  }, [showToast]);

  useEffect(() => {
    if (!selectedCatalogId) return;
    void listProducts(selectedCatalogId).catch((err) =>
      showToast(`Không thể tải danh sách sản phẩm: ${formatIpcError(err)}`, "error"),
    );
  }, [selectedCatalogId, showToast]);

  const handleRefreshAll = async () => {
    setRefreshing(true);
    try {
      const tasks: Promise<void>[] = [listCatalogs(), syncServerAutoReplyRules()];
      if (ownUin) tasks.push(fetchBizAccount(ownUin));
      if (selectedCatalogId) tasks.push(listProducts(selectedCatalogId));
      await Promise.all(tasks);
      showToast("Đã đồng bộ dữ liệu zBusiness", "success");
    } catch (err) {
      showToast(`Không thể đồng bộ zBusiness: ${formatIpcError(err)}`, "error");
    } finally {
      setRefreshing(false);
    }
  };

  return (
    <>
      <div className="flex items-center justify-between">
        <SectionHeading>Hồ sơ zBusiness</SectionHeading>
        <Button
          type="button"
          variant="outline"
          size="sm"
          disabled={refreshing}
          onClick={() => void handleRefreshAll()}
        >
          <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
          {refreshing ? "Đang đồng bộ…" : "Đồng bộ"}
        </Button>
      </div>
      <SettingCard>
        <div className="flex flex-col gap-2 px-4 py-3 text-sm">
          <div className="flex items-center gap-2">
            <Briefcase className="h-4 w-4 text-primary" aria-hidden="true" />
            <span className="font-medium text-foreground">Tài khoản doanh nghiệp</span>
            <Badge variant="secondary">Gói #{ownBizProfile?.pkg_id ?? 0}</Badge>
            {ownBizProfile?.biz?.category ? (
              <Badge variant="outline">{ownBizProfile.biz.category}</Badge>
            ) : null}
          </div>
          {ownBizProfile?.biz?.description ? (
            <p className="text-xs text-muted-foreground">{ownBizProfile.biz.description}</p>
          ) : null}
          <div className="flex flex-wrap gap-x-4 gap-y-1 text-xs text-muted-foreground">
            {ownBizProfile?.biz?.address ? <span>Địa chỉ: {ownBizProfile.biz.address}</span> : null}
            {ownBizProfile?.biz?.website ? <span>Web: {ownBizProfile.biz.website}</span> : null}
            {ownBizProfile?.biz?.email ? <span>Email: {ownBizProfile.biz.email}</span> : null}
          </div>
        </div>
      </SettingCard>

      <SectionHeading>Danh mục &amp; Sản phẩm</SectionHeading>
      <SettingCard>
        <div className="flex flex-col gap-3 px-4 py-3">
          <div className="flex flex-wrap gap-1.5">
            {catalogs.length === 0 ? (
              <span className="text-xs text-muted-foreground">Chưa có danh mục sản phẩm nào.</span>
            ) : (
              catalogs.map((cat) => (
                <div key={cat.id} className="flex items-center gap-1">
                  <Button
                    type="button"
                    size="sm"
                    variant={selectedCatalogId === cat.id ? "default" : "outline"}
                    onClick={() => setSelectedCatalogId(cat.id)}
                  >
                    <Package className="h-3.5 w-3.5" aria-hidden="true" />
                    {cat.name} ({cat.total_product})
                  </Button>
                  {!cat.is_default ? (
                    <Button
                      type="button"
                      variant="ghost"
                      size="icon-xs"
                      disabled={busy}
                      aria-label={`Xóa danh mục ${cat.name}`}
                      onClick={async () => {
                        setBusy(true);
                        try {
                          await deleteCatalog(cat.id);
                          showToast("Đã xóa danh mục", "success");
                        } catch (err) {
                          showToast(`Không thể xóa danh mục: ${formatIpcError(err)}`, "error");
                        } finally {
                          setBusy(false);
                        }
                      }}
                    >
                      <Trash2 className="h-3.5 w-3.5 text-destructive" aria-hidden="true" />
                    </Button>
                  ) : null}
                </div>
              ))
            )}
          </div>

          <div className="flex gap-1.5">
            <Input
              value={newCatalogName}
              onChange={(e) => setNewCatalogName(e.target.value)}
              placeholder="Tên danh mục mới…"
            />
            <Button
              type="button"
              size="sm"
              disabled={busy || !newCatalogName.trim()}
              onClick={async () => {
                setBusy(true);
                try {
                  await createCatalog(newCatalogName.trim());
                  setNewCatalogName("");
                  showToast("Đã tạo danh mục mới", "success");
                } catch (err) {
                  showToast(`Không thể tạo danh mục: ${formatIpcError(err)}`, "error");
                } finally {
                  setBusy(false);
                }
              }}
            >
              <Plus className="h-3.5 w-3.5" aria-hidden="true" />
              Tạo danh mục
            </Button>
          </div>

          {selectedCatalogId ? (
            <div className="border-t border-border pt-2.5">
              <div className="mb-2 text-xs font-medium text-muted-foreground">
                Sản phẩm trong danh mục ({activeProducts.length})
              </div>
              {activeProducts.map((prod) => (
                <div
                  key={prod.product_id}
                  className="flex items-center justify-between gap-2 border-b border-border py-2 last:border-0"
                >
                  <div className="min-w-0 flex-1">
                    <div className="truncate text-sm font-medium text-foreground">
                      {prod.product_name}
                    </div>
                    <div className="truncate text-xs text-muted-foreground">
                      {prod.price ? `${prod.price} ${prod.currency_unit || "₫"}` : "Liên hệ"}
                      {prod.description ? ` · ${prod.description}` : ""}
                    </div>
                  </div>
                  <Button
                    type="button"
                    variant="destructive"
                    size="sm"
                    disabled={busy}
                    onClick={async () => {
                      setBusy(true);
                      try {
                        await deleteProducts(selectedCatalogId, [prod.product_id]);
                        showToast("Đã xóa sản phẩm", "success");
                      } catch (err) {
                        showToast(`Không thể xóa sản phẩm: ${formatIpcError(err)}`, "error");
                      } finally {
                        setBusy(false);
                      }
                    }}
                  >
                    Xóa
                  </Button>
                </div>
              ))}
              <div className="mt-2 grid grid-cols-1 gap-1.5 sm:grid-cols-3">
                <Input
                  value={newProductName}
                  onChange={(e) => setNewProductName(e.target.value)}
                  placeholder="Tên sản phẩm…"
                />
                <Input
                  value={newProductPrice}
                  onChange={(e) => setNewProductPrice(e.target.value)}
                  placeholder="Giá (vd. 150000)"
                />
                <Input
                  value={newProductDesc}
                  onChange={(e) => setNewProductDesc(e.target.value)}
                  placeholder="Mô tả ngắn…"
                />
              </div>
              <div className="mt-1.5 flex justify-end">
                <Button
                  type="button"
                  size="sm"
                  disabled={busy || !newProductName.trim()}
                  onClick={async () => {
                    setBusy(true);
                    try {
                      await createProduct({
                        catalog_id: selectedCatalogId,
                        product_name: newProductName.trim(),
                        price: newProductPrice.trim(),
                        description: newProductDesc.trim(),
                        currency_unit: null,
                        product_photos: [],
                      });
                      setNewProductName("");
                      setNewProductPrice("");
                      setNewProductDesc("");
                      showToast("Đã thêm sản phẩm", "success");
                    } catch (err) {
                      showToast(`Không thể thêm sản phẩm: ${formatIpcError(err)}`, "error");
                    } finally {
                      setBusy(false);
                    }
                  }}
                >
                  <Plus className="h-3.5 w-3.5" aria-hidden="true" />
                  Thêm sản phẩm
                </Button>
              </div>
            </div>
          ) : null}
        </div>
      </SettingCard>

      <SectionHeading>Trả lời tự động máy chủ (zBusiness)</SectionHeading>
      <SettingCard>
        <div className="flex flex-col gap-2 px-4 py-3">
          {serverAutoReplyRules.length === 0 ? (
            <span className="text-xs text-muted-foreground">
              Chưa có tin nhắn trả lời tự động nào trên máy chủ.
            </span>
          ) : (
            serverAutoReplyRules.map((rule) => (
              <div
                key={rule.id}
                className="flex items-center justify-between gap-2 border-b border-border py-2 last:border-0"
              >
                <div className="flex min-w-0 flex-1 items-center gap-2.5">
                  <Switch
                    checked={rule.enable}
                    disabled={busy}
                    aria-label={`Bật hoặc tắt quy tắc trả lời tự động ${rule.id}`}
                    onCheckedChange={async (checked) => {
                      setBusy(true);
                      try {
                        await updateServerAutoReplyRule(rule.id, {
                          enable: checked,
                          content: rule.content,
                          start_time: rule.start_time,
                          end_time: rule.end_time,
                          recurrence: rule.recurrence,
                          scope: rule.scope,
                          uids: rule.uids,
                        });
                      } catch (err) {
                        showToast(`Không thể cập nhật quy tắc: ${formatIpcError(err)}`, "error");
                      } finally {
                        setBusy(false);
                      }
                    }}
                  />
                  <span className="truncate text-sm text-foreground">{rule.content}</span>
                </div>
                <Button
                  type="button"
                  variant="destructive"
                  size="sm"
                  disabled={busy}
                  onClick={async () => {
                    setBusy(true);
                    try {
                      await deleteServerAutoReplyRule(rule.id);
                      showToast("Đã xóa quy tắc trả lời tự động", "success");
                    } catch (err) {
                      showToast(`Không thể xóa quy tắc: ${formatIpcError(err)}`, "error");
                    } finally {
                      setBusy(false);
                    }
                  }}
                >
                  Xóa
                </Button>
              </div>
            ))
          )}

          <div className="mt-1 flex gap-1.5">
            <Input
              value={newAutoReplyContent}
              onChange={(e) => setNewAutoReplyContent(e.target.value)}
              placeholder="Nội dung trả lời tự động trên máy chủ…"
            />
            <Button
              type="button"
              size="sm"
              disabled={busy || !newAutoReplyContent.trim()}
              onClick={async () => {
                setBusy(true);
                try {
                  await createServerAutoReplyRule({
                    enable: true,
                    content: newAutoReplyContent.trim(),
                    start_time: 0,
                    end_time: 0,
                    recurrence: [],
                    scope: "everyone",
                    uids: [],
                  });
                  setNewAutoReplyContent("");
                  showToast("Đã tạo quy tắc trả lời tự động", "success");
                } catch (err) {
                  showToast(`Không thể tạo quy tắc: ${formatIpcError(err)}`, "error");
                } finally {
                  setBusy(false);
                }
              }}
            >
              Thêm
            </Button>
          </div>
        </div>
      </SettingCard>
    </>
  );
}
