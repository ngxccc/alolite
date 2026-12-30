import { useState } from "react";
import { Plus, Trash2 } from "lucide-react";
import { formatIpcError } from "@/shared/api/ipc";
import { Button } from "@/shared/ui/button";
import { Input } from "@/shared/ui/input";
import { Label } from "@/shared/ui/label";
import { Textarea } from "@/shared/ui/textarea";
import { createCatalog, createProduct, deleteCatalog, deleteProducts, useUIStore } from "@/stores";
import type { CatalogItem, ProductCatalogItem } from "@/shared/types/ipc.generated";
import { SectionHeading, SettingCard, SettingsSubView } from "../../primitives";

interface CatalogFormSubViewProps {
  busy: boolean;
  setBusy: (busy: boolean) => void;
  onBack: () => void;
}

export function CreateCatalogSubView({ busy, setBusy, onBack }: CatalogFormSubViewProps) {
  const showToast = useUIStore((s) => s.showToast);
  const [name, setName] = useState("");

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = name.trim();
    if (!trimmed || busy) return;
    setBusy(true);
    try {
      await createCatalog(trimmed);
      setName("");
      onBack();
      showToast("Đã tạo danh mục mới", "success");
    } catch (err) {
      showToast(`Không thể tạo danh mục: ${formatIpcError(err)}`, "error");
    } finally {
      setBusy(false);
    }
  };

  return (
    <SettingsSubView
      title="Tạo danh mục sản phẩm"
      description="Nhập tên danh mục mới cho cửa hàng zBusiness."
      backLabel="zBusiness"
      onBack={onBack}
    >
      <form onSubmit={(e) => void handleSubmit(e)} className="flex flex-col gap-3">
        <div className="flex flex-col gap-1.5">
          <Label htmlFor="biz-catalog-name">Tên danh mục</Label>
          <Input
            id="biz-catalog-name"
            autoFocus
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder="vd. Sản phẩm nổi bật"
          />
        </div>
        <div className="flex justify-end gap-2 pt-2">
          <Button type="button" variant="outline" disabled={busy} onClick={onBack}>
            Hủy
          </Button>
          <Button type="submit" disabled={busy || !name.trim()}>
            Tạo danh mục
          </Button>
        </div>
      </form>
    </SettingsSubView>
  );
}

interface CreateProductSubViewProps {
  catalogId: string;
  busy: boolean;
  setBusy: (busy: boolean) => void;
  onBack: () => void;
}

export function CreateProductSubView({
  catalogId,
  busy,
  setBusy,
  onBack,
}: CreateProductSubViewProps) {
  const showToast = useUIStore((s) => s.showToast);
  const [name, setName] = useState("");
  const [price, setPrice] = useState("");
  const [desc, setDesc] = useState("");

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!catalogId || !name.trim() || busy) return;
    setBusy(true);
    try {
      await createProduct({
        catalog_id: catalogId,
        product_name: name.trim(),
        price: price.trim(),
        description: desc.trim(),
        currency_unit: null,
        product_photos: [],
      });
      setName("");
      setPrice("");
      setDesc("");
      onBack();
      showToast("Đã thêm sản phẩm", "success");
    } catch (err) {
      showToast(`Không thể thêm sản phẩm: ${formatIpcError(err)}`, "error");
    } finally {
      setBusy(false);
    }
  };

  return (
    <SettingsSubView
      title="Thêm sản phẩm"
      description="Thêm sản phẩm mới vào danh mục đang chọn trên zBusiness."
      backLabel="zBusiness"
      onBack={onBack}
    >
      <form onSubmit={(e) => void handleSubmit(e)} className="flex flex-col gap-3">
        <div className="flex flex-col gap-1.5">
          <Label htmlFor="biz-product-name">Tên sản phẩm</Label>
          <Input
            id="biz-product-name"
            autoFocus
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder="Nhập tên sản phẩm…"
          />
        </div>
        <div className="flex flex-col gap-1.5">
          <Label htmlFor="biz-product-price">Giá bán</Label>
          <Input
            id="biz-product-price"
            value={price}
            onChange={(e) => setPrice(e.target.value)}
            placeholder="vd. 150000 (để trống nếu Liên hệ)"
          />
        </div>
        <div className="flex flex-col gap-1.5">
          <Label htmlFor="biz-product-desc">Mô tả ngắn</Label>
          <Textarea
            id="biz-product-desc"
            rows={4}
            value={desc}
            onChange={(e) => setDesc(e.target.value)}
            placeholder="Thông tin ngắn gọn về sản phẩm…"
          />
        </div>
        <div className="flex justify-end gap-2 pt-2">
          <Button type="button" variant="outline" disabled={busy} onClick={onBack}>
            Hủy
          </Button>
          <Button type="submit" disabled={busy || !name.trim()}>
            Thêm sản phẩm
          </Button>
        </div>
      </form>
    </SettingsSubView>
  );
}

interface CatalogSectionProps {
  catalogs: readonly CatalogItem[];
  selectedCatalogId: string | null;
  activeProducts: readonly ProductCatalogItem[];
  busy: boolean;
  setBusy: (busy: boolean) => void;
  onSelectCatalog: (catalogId: string) => void;
  onOpenCreateCatalog: () => void;
  onOpenCreateProduct: () => void;
}

export function CatalogSection({
  catalogs,
  selectedCatalogId,
  activeProducts,
  busy,
  setBusy,
  onSelectCatalog,
  onOpenCreateCatalog,
  onOpenCreateProduct,
}: CatalogSectionProps) {
  const showToast = useUIStore((s) => s.showToast);

  return (
    <>
      <SectionHeading
        description="Quản lý danh mục và sản phẩm hiển thị trên hồ sơ doanh nghiệp."
        action={
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={onOpenCreateCatalog}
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
                  onClick={() => onSelectCatalog(cat.id)}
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
                onClick={onOpenCreateProduct}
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
    </>
  );
}
