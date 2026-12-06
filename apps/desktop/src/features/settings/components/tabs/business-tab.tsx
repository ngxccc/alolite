import { useEffect, useState } from "react";
import { Pencil, Plus, RefreshCw, Trash2 } from "lucide-react";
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
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/shared/ui/dialog";
import { Input } from "@/shared/ui/input";
import { Label } from "@/shared/ui/label";
import { Switch } from "@/shared/ui/switch";
import { Textarea } from "@/shared/ui/textarea";
import { useAuthStore, useBusinessStore, useUIStore } from "@/stores";
import { cn } from "cn";
import { SectionHeading, SettingCard } from "../primitives";
import type { ProductCatalogItem, ServerAutoReplyRule } from "@/shared/types/ipc.generated";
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
  const [busy, setBusy] = useState(false);

  // Catalog dialog state
  const [catalogDialogOpen, setCatalogDialogOpen] = useState(false);
  const [newCatalogName, setNewCatalogName] = useState("");

  // Product dialog state
  const [productDialogOpen, setProductDialogOpen] = useState(false);
  const [newProductName, setNewProductName] = useState("");
  const [newProductPrice, setNewProductPrice] = useState("");
  const [newProductDesc, setNewProductDesc] = useState("");

  // Server auto-reply dialog state
  const [serverRuleDialogOpen, setServerRuleDialogOpen] = useState(false);
  const [editingServerRule, setEditingServerRule] = useState<ServerAutoReplyRule | null>(null);
  const [serverRuleContent, setServerRuleContent] = useState("");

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

  const handleCreateCatalog = async (e: React.FormEvent) => {
    e.preventDefault();
    const name = newCatalogName.trim();
    if (!name || busy) return;
    setBusy(true);
    try {
      await createCatalog(name);
      setNewCatalogName("");
      setCatalogDialogOpen(false);
      showToast("Đã tạo danh mục mới", "success");
    } catch (err) {
      showToast(`Không thể tạo danh mục: ${formatIpcError(err)}`, "error");
    } finally {
      setBusy(false);
    }
  };

  const handleCreateProduct = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!selectedCatalogId || !newProductName.trim() || busy) return;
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
      setProductDialogOpen(false);
      showToast("Đã thêm sản phẩm", "success");
    } catch (err) {
      showToast(`Không thể thêm sản phẩm: ${formatIpcError(err)}`, "error");
    } finally {
      setBusy(false);
    }
  };

  const openCreateServerRule = () => {
    setEditingServerRule(null);
    setServerRuleContent("");
    setServerRuleDialogOpen(true);
  };

  const openEditServerRule = (rule: ServerAutoReplyRule) => {
    setEditingServerRule(rule);
    setServerRuleContent(rule.content);
    setServerRuleDialogOpen(true);
  };

  const handleSubmitServerAutoReply = async (e: React.FormEvent) => {
    e.preventDefault();
    const content = serverRuleContent.trim();
    if (!content || busy) return;
    setBusy(true);
    try {
      if (editingServerRule) {
        await updateServerAutoReplyRule(editingServerRule.id, {
          enable: editingServerRule.enable,
          content,
          start_time: editingServerRule.start_time,
          end_time: editingServerRule.end_time,
          recurrence: editingServerRule.recurrence,
          scope: editingServerRule.scope,
          uids: editingServerRule.uids,
        });
        showToast("Đã cập nhật quy tắc trả lời tự động", "success");
      } else {
        await createServerAutoReplyRule({
          enable: true,
          content,
          start_time: 0,
          end_time: 0,
          recurrence: [],
          scope: "everyone",
          uids: [],
        });
        showToast("Đã tạo quy tắc trả lời tự động", "success");
      }
      setServerRuleDialogOpen(false);
      setEditingServerRule(null);
      setServerRuleContent("");
    } catch (err) {
      showToast(
        `${editingServerRule ? "Không thể cập nhật" : "Không thể tạo"} quy tắc: ${formatIpcError(err)}`,
        "error",
      );
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <SectionHeading
        action={
          <Button
            type="button"
            variant="ghost"
            size="sm"
            disabled={refreshing}
            onClick={() => void handleRefreshAll()}
          >
            <RefreshCw
              className={cn("h-3.5 w-3.5", refreshing && "animate-spin")}
              aria-hidden="true"
            />
            {refreshing ? "Đang đồng bộ…" : "Đồng bộ"}
          </Button>
        }
      >
        Hồ sơ zBusiness
      </SectionHeading>
      <SettingCard>
        <div className="flex flex-col gap-1.5 px-4 py-3 text-sm">
          <div className="flex flex-wrap items-center gap-2">
            <span className="font-medium text-foreground">Tài khoản doanh nghiệp</span>
            <Badge variant="secondary" className="tabular-nums">
              Gói #{ownBizProfile?.pkg_id ?? 0}
            </Badge>
            {ownBizProfile?.biz?.category ? (
              <span className="text-xs text-muted-foreground">{ownBizProfile.biz.category}</span>
            ) : null}
          </div>
          {ownBizProfile?.biz?.description ? (
            <p className="text-xs leading-relaxed text-muted-foreground">
              {ownBizProfile.biz.description}
            </p>
          ) : null}
          {ownBizProfile?.biz?.address ||
          ownBizProfile?.biz?.website ||
          ownBizProfile?.biz?.email ? (
            <div className="flex flex-wrap gap-x-4 gap-y-1 pt-0.5 text-xs text-muted-foreground">
              {ownBizProfile.biz.address ? <span>Địa chỉ: {ownBizProfile.biz.address}</span> : null}
              {ownBizProfile.biz.website ? <span>Web: {ownBizProfile.biz.website}</span> : null}
              {ownBizProfile.biz.email ? <span>Email: {ownBizProfile.biz.email}</span> : null}
            </div>
          ) : null}
        </div>
      </SettingCard>

      <SectionHeading
        description="Quản lý danh mục và sản phẩm hiển thị trên hồ sơ doanh nghiệp."
        action={
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={() => {
              setNewCatalogName("");
              setCatalogDialogOpen(true);
            }}
          >
            <Plus className="h-3.5 w-3.5" aria-hidden="true" />
            Tạo danh mục
          </Button>
        }
      >
        Danh mục &amp; Sản phẩm
      </SectionHeading>
      <SettingCard>
        <div className="flex flex-wrap items-center gap-1.5 px-4 py-3">
          {catalogs.length === 0 ? (
            <span className="text-xs text-muted-foreground">Chưa có danh mục sản phẩm nào.</span>
          ) : (
            catalogs.map((cat) => (
              <div key={cat.id} className="inline-flex items-center gap-0.5">
                <Button
                  type="button"
                  size="sm"
                  variant={selectedCatalogId === cat.id ? "default" : "outline"}
                  onClick={() => setSelectedCatalogId(cat.id)}
                  className="tabular-nums"
                >
                  {cat.name} ({cat.total_product})
                </Button>
                {!cat.is_default ? (
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-xs"
                    disabled={busy}
                    aria-label={`Xóa danh mục ${cat.name}`}
                    className="text-muted-foreground hover:text-destructive"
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
                    <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                  </Button>
                ) : null}
              </div>
            ))
          )}
        </div>

        {selectedCatalogId ? (
          <div className="border-t border-border">
            <div className="flex items-center justify-between gap-2 px-4 py-2.5">
              <span className="text-xs font-medium text-muted-foreground tabular-nums">
                Sản phẩm trong danh mục ({activeProducts.length})
              </span>
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={busy}
                onClick={() => {
                  setNewProductName("");
                  setNewProductPrice("");
                  setNewProductDesc("");
                  setProductDialogOpen(true);
                }}
              >
                <Plus className="h-3.5 w-3.5" aria-hidden="true" />
                Thêm sản phẩm
              </Button>
            </div>
            {activeProducts.length === 0 ? (
              <div className="px-4 pb-3 text-xs text-muted-foreground">
                Chưa có sản phẩm nào trong danh mục này.
              </div>
            ) : (
              <div className="divide-y divide-border border-t border-border">
                {activeProducts.map((prod) => (
                  <div
                    key={prod.product_id}
                    className="flex items-center justify-between gap-3 px-4 py-2.5"
                  >
                    <div className="min-w-0 flex-1">
                      <div className="truncate text-sm font-medium text-foreground">
                        {prod.product_name}
                      </div>
                      <div className="truncate text-xs text-muted-foreground tabular-nums">
                        {prod.price ? `${prod.price} ${prod.currency_unit || "₫"}` : "Liên hệ"}
                        {prod.description ? ` · ${prod.description}` : ""}
                      </div>
                    </div>
                    <Button
                      type="button"
                      variant="ghost"
                      size="icon-sm"
                      disabled={busy}
                      aria-label={`Xóa sản phẩm ${prod.product_name}`}
                      className="shrink-0 text-muted-foreground hover:text-destructive"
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
                      <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                    </Button>
                  </div>
                ))}
              </div>
            )}
          </div>
        ) : null}
      </SettingCard>

      <SectionHeading
        description="Quy tắc tự động trả lời lưu trên máy chủ Zalo Business."
        action={
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={openCreateServerRule}
          >
            <Plus className="h-3.5 w-3.5" aria-hidden="true" />
            Thêm
          </Button>
        }
      >
        Trả lời tự động máy chủ
      </SectionHeading>
      <SettingCard>
        {serverAutoReplyRules.length === 0 ? (
          <div className="px-4 py-4 text-xs text-muted-foreground">
            Chưa có tin nhắn trả lời tự động nào trên máy chủ.
          </div>
        ) : (
          <div className="divide-y divide-border">
            {serverAutoReplyRules.map((rule) => (
              <div key={rule.id} className="flex items-center justify-between gap-3 px-4 py-2.5">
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
                  <span
                    className={cn("truncate text-sm text-foreground", !rule.enable && "opacity-55")}
                  >
                    {rule.content}
                  </span>
                </div>
                <div className="flex shrink-0 items-center gap-0.5">
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    disabled={busy}
                    aria-label={`Sửa quy tắc trả lời tự động ${rule.id}`}
                    onClick={() => openEditServerRule(rule)}
                  >
                    <Pencil className="h-3.5 w-3.5 text-muted-foreground" aria-hidden="true" />
                  </Button>
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    disabled={busy}
                    aria-label={`Xóa quy tắc trả lời tự động ${rule.id}`}
                    className="text-muted-foreground hover:text-destructive"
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
                    <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                  </Button>
                </div>
              </div>
            ))}
          </div>
        )}
      </SettingCard>

      <Dialog open={catalogDialogOpen} onOpenChange={setCatalogDialogOpen}>
        <DialogContent className="max-w-sm">
          <DialogHeader>
            <DialogTitle>Tạo danh mục sản phẩm</DialogTitle>
            <DialogDescription>Nhập tên danh mục mới cho cửa hàng zBusiness.</DialogDescription>
          </DialogHeader>
          <form onSubmit={(e) => void handleCreateCatalog(e)} className="flex flex-col gap-3">
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="biz-catalog-name">Tên danh mục</Label>
              <Input
                id="biz-catalog-name"
                autoFocus
                value={newCatalogName}
                onChange={(e) => setNewCatalogName(e.target.value)}
                placeholder="vd. Sản phẩm nổi bật"
              />
            </div>
            <DialogFooter>
              <Button
                type="button"
                variant="outline"
                disabled={busy}
                onClick={() => setCatalogDialogOpen(false)}
              >
                Hủy
              </Button>
              <Button type="submit" disabled={busy || !newCatalogName.trim()}>
                Tạo danh mục
              </Button>
            </DialogFooter>
          </form>
        </DialogContent>
      </Dialog>

      <Dialog open={productDialogOpen} onOpenChange={setProductDialogOpen}>
        <DialogContent className="max-w-md">
          <DialogHeader>
            <DialogTitle>Thêm sản phẩm</DialogTitle>
            <DialogDescription>
              Thêm sản phẩm mới vào danh mục đang chọn trên zBusiness.
            </DialogDescription>
          </DialogHeader>
          <form onSubmit={(e) => void handleCreateProduct(e)} className="flex flex-col gap-3">
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="biz-product-name">Tên sản phẩm</Label>
              <Input
                id="biz-product-name"
                autoFocus
                value={newProductName}
                onChange={(e) => setNewProductName(e.target.value)}
                placeholder="Nhập tên sản phẩm…"
              />
            </div>
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="biz-product-price">Giá bán</Label>
              <Input
                id="biz-product-price"
                value={newProductPrice}
                onChange={(e) => setNewProductPrice(e.target.value)}
                placeholder="vd. 150000 (để trống nếu Liên hệ)"
              />
            </div>
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="biz-product-desc">Mô tả ngắn</Label>
              <Textarea
                id="biz-product-desc"
                rows={3}
                value={newProductDesc}
                onChange={(e) => setNewProductDesc(e.target.value)}
                placeholder="Thông tin ngắn gọn về sản phẩm…"
              />
            </div>
            <DialogFooter>
              <Button
                type="button"
                variant="outline"
                disabled={busy}
                onClick={() => setProductDialogOpen(false)}
              >
                Hủy
              </Button>
              <Button type="submit" disabled={busy || !newProductName.trim()}>
                Thêm sản phẩm
              </Button>
            </DialogFooter>
          </form>
        </DialogContent>
      </Dialog>

      <Dialog open={serverRuleDialogOpen} onOpenChange={setServerRuleDialogOpen}>
        <DialogContent className="max-w-md">
          <DialogHeader>
            <DialogTitle>
              {editingServerRule ? "Sửa quy tắc trả lời tự động" : "Thêm quy tắc trả lời tự động"}
            </DialogTitle>
            <DialogDescription>
              Tin nhắn sẽ được máy chủ Zalo Business tự động gửi lại cho khách hàng.
            </DialogDescription>
          </DialogHeader>
          <form
            onSubmit={(e) => void handleSubmitServerAutoReply(e)}
            className="flex flex-col gap-3"
          >
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="biz-autoreply-content">Nội dung trả lời</Label>
              <Textarea
                id="biz-autoreply-content"
                autoFocus
                rows={3}
                value={serverRuleContent}
                onChange={(e) => setServerRuleContent(e.target.value)}
                placeholder="Nhập nội dung trả lời tự động…"
              />
            </div>
            <DialogFooter>
              <Button
                type="button"
                variant="outline"
                disabled={busy}
                onClick={() => setServerRuleDialogOpen(false)}
              >
                Hủy
              </Button>
              <Button type="submit" disabled={busy || !serverRuleContent.trim()}>
                {editingServerRule ? "Lưu thay đổi" : "Thêm quy tắc"}
              </Button>
            </DialogFooter>
          </form>
        </DialogContent>
      </Dialog>
    </>
  );
}
