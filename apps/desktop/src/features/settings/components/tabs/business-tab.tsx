import { useEffect, useState } from "react";
import { RefreshCw } from "lucide-react";
import { formatIpcError, getIpcClient } from "@/shared/api/ipc";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import {
  useAuthStore,
  useBusinessStore,
  useUIStore,
  fetchBizAccount,
  listCatalogs,
  listProducts,
} from "@/stores";
import { cn } from "cn";
import { SectionHeading, SettingCard } from "../primitives";
import type { ProductCatalogItem, ServerAutoReplyRule } from "@/shared/types/ipc.generated";
import type { SettingsTabProps } from "../types";
import {
  CatalogSection,
  CreateCatalogSubView,
  CreateProductSubView,
} from "./business/catalog-section";
import {
  ServerAutoReplySection,
  ServerAutoReplySubView,
} from "./business/server-autoreply-section";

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
  const [activeSubView, setActiveSubView] = useState<"catalog" | "product" | "server-rule" | null>(
    null,
  );
  const [editingServerRule, setEditingServerRule] = useState<ServerAutoReplyRule | null>(null);

  useEffect(() => {
    void listCatalogs().catch((err) =>
      showToast(`Không thể tải danh mục sản phẩm: ${formatIpcError(err)}`, "error"),
    );
    void getIpcClient()
      .syncServerAutoReplyRules()
      .catch((err) => showToast(`Không thể tải trả lời tự động: ${formatIpcError(err)}`, "error"));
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
      const tasks: Promise<void>[] = [listCatalogs(), getIpcClient().syncServerAutoReplyRules()];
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

  if (activeSubView === "catalog") {
    return (
      <CreateCatalogSubView busy={busy} setBusy={setBusy} onBack={() => setActiveSubView(null)} />
    );
  }

  if (activeSubView === "product" && selectedCatalogId) {
    return (
      <CreateProductSubView
        catalogId={selectedCatalogId}
        busy={busy}
        setBusy={setBusy}
        onBack={() => setActiveSubView(null)}
      />
    );
  }

  if (activeSubView === "server-rule") {
    return (
      <ServerAutoReplySubView
        editingRule={editingServerRule}
        busy={busy}
        setBusy={setBusy}
        onBack={() => {
          setActiveSubView(null);
          setEditingServerRule(null);
        }}
      />
    );
  }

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

      <CatalogSection
        catalogs={catalogs}
        selectedCatalogId={selectedCatalogId}
        activeProducts={activeProducts}
        busy={busy}
        setBusy={setBusy}
        onSelectCatalog={setSelectedCatalogId}
        onOpenCreateCatalog={() => setActiveSubView("catalog")}
        onOpenCreateProduct={() => setActiveSubView("product")}
      />

      <ServerAutoReplySection
        rules={serverAutoReplyRules}
        busy={busy}
        setBusy={setBusy}
        onOpenCreate={() => {
          setEditingServerRule(null);
          setActiveSubView("server-rule");
        }}
        onOpenEdit={(rule) => {
          setEditingServerRule(rule);
          setActiveSubView("server-rule");
        }}
      />
    </>
  );
}
