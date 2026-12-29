import { useEffect, useRef, useState } from "react";
import { Code2, FilePlus2, Trash2 } from "lucide-react";
import { useUIStore } from "@/stores";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import { Input } from "@/shared/ui/input";
import { Switch } from "@/shared/ui/switch";
import {
  ALLOWED_EXTENSION_ACCEPT,
  MAX_EXTENSION_FILE_BYTES,
} from "@/shared/utils/userscripts.constants";
import {
  classifyExtensionKind,
  disableAllCssItems,
  hasUnsafeExternalCssUrl,
  loadExtensions,
  parseUserscriptMetadata,
  removeExtensionItem,
  saveExtensions,
  syncEnabledCssStyles,
  toggleExtensionItem,
} from "@/shared/utils/userscripts";
import { SectionHeading, SettingCard } from "../../primitives";

export function UserscriptsManagerPanel() {
  const showToast = useUIStore((s) => s.showToast);
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const [items, setItems] = useState(() => loadExtensions());
  const itemsRef = useRef(items);
  itemsRef.current = items;

  useEffect(() => {
    syncEnabledCssStyles(items);
  }, [items]);

  const hasEnabledCss = items.some((item) => item.kind === "css" && item.enabled);

  const commit = (updater: (prev: typeof items) => typeof items): boolean => {
    const next = updater(itemsRef.current);
    if (!saveExtensions(next)) {
      showToast("Không thể lưu tiện ích (có thể vượt quá dung lượng bộ nhớ cục bộ).", "error");
      return false;
    }
    itemsRef.current = next;
    setItems(next);
    return true;
  };

  const handleImportFile = (file: File | undefined) => {
    if (!file) return;
    const kind = classifyExtensionKind(file.name);
    if (!kind) {
      showToast("Chỉ hỗ trợ tệp .js, .user.js hoặc .css.", "error");
      return;
    }
    if (file.size > MAX_EXTENSION_FILE_BYTES) {
      showToast("Tệp tiện ích quá lớn (tối đa 512 KB).", "error");
      return;
    }

    const reader = new FileReader();
    reader.addEventListener("load", () => {
      const source = typeof reader.result === "string" ? reader.result : "";
      const meta = parseUserscriptMetadata(source, file.name);
      const nextItem = {
        id: `${kind}-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`,
        kind,
        fileName: file.name,
        name: meta.name,
        version: meta.version,
        description: meta.description,
        author: meta.author,
        enabled: false,
        source,
        addedAt: Date.now(),
      };
      const ok = commit((prev) => [nextItem, ...prev]);
      if (!ok) return;
      if (kind === "css" && hasUnsafeExternalCssUrl(source)) {
        showToast(
          `Đã thêm "${meta.name}" (đang tắt). Cảnh báo: CSS chứa URL ngoài hoặc @import.`,
          "info",
        );
      } else {
        showToast(
          `Đã thêm ${kind === "css" ? "CSS" : "userscript"} "${meta.name}" (đang tắt).`,
          "success",
        );
      }
    });
    reader.addEventListener("error", () => {
      showToast("Không thể đọc tệp tiện ích đã chọn.", "error");
    });
    reader.readAsText(file);
  };

  return (
    <>
      <SectionHeading
        description="Quản lý tệp CSS tùy chỉnh và userscript (.js / .user.js / .css) lưu cục bộ. Tệp mới mặc định tắt; chỉ CSS được áp dụng khi bật."
        action={
          <div className="flex items-center gap-2">
            {hasEnabledCss ? (
              <Button
                type="button"
                variant="ghost"
                size="sm"
                onClick={() => {
                  if (commit((prev) => disableAllCssItems(prev))) {
                    showToast("Đã tắt toàn bộ CSS tùy chỉnh.", "success");
                  }
                }}
              >
                Tắt tất cả CSS
              </Button>
            ) : null}
            <Input
              ref={fileInputRef}
              id="ext-import-file"
              type="file"
              accept={ALLOWED_EXTENSION_ACCEPT}
              className="sr-only"
              onChange={(e) => {
                handleImportFile(e.target.files?.[0]);
                e.target.value = "";
              }}
            />
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => fileInputRef.current?.click()}
            >
              <FilePlus2 className="h-3.5 w-3.5" aria-hidden="true" />
              Nhập tệp
            </Button>
          </div>
        }
      >
        Userscripts &amp; CSS tùy chỉnh
      </SectionHeading>
      <SettingCard>
        {items.length === 0 ? (
          <div className="flex flex-col items-center justify-center gap-2 px-4 py-6 text-center text-xs text-muted-foreground">
            <Code2 className="h-5 w-5 opacity-60" aria-hidden="true" />
            <span>Chưa có tệp CSS hoặc userscript nào. Bấm "Nhập tệp" để thêm.</span>
          </div>
        ) : (
          <div className="divide-y divide-border">
            {items.map((item) => (
              <div key={item.id} className="flex items-center justify-between gap-3 px-4 py-2.5">
                <div className="flex min-w-0 flex-1 items-center gap-2.5">
                  <Switch
                    checked={item.enabled}
                    disabled={item.kind === "userscript"}
                    aria-label={
                      item.kind === "userscript"
                        ? `${item.name} (chưa hỗ trợ chạy JS)`
                        : `Bật hoặc tắt ${item.name}`
                    }
                    onCheckedChange={(checked) =>
                      commit((prev) => toggleExtensionItem(prev, item.id, checked))
                    }
                  />
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-1.5">
                      <span className="truncate text-sm font-medium text-foreground">
                        {item.name}
                      </span>
                      <Badge variant="secondary" className="text-[10px] uppercase">
                        {item.kind === "css" ? "CSS" : "JS"}
                      </Badge>
                      {item.kind === "userscript" ? (
                        <Badge variant="outline" className="text-[10px]">
                          Chưa chạy
                        </Badge>
                      ) : null}
                      {item.kind === "css" && hasUnsafeExternalCssUrl(item.source) ? (
                        <Badge variant="outline" className="text-[10px] text-warning">
                          URL ngoài
                        </Badge>
                      ) : null}
                      <span className="shrink-0 text-[11px] text-muted-foreground tabular-nums">
                        v{item.version}
                      </span>
                    </div>
                    <p className="truncate text-xs text-muted-foreground">
                      {item.description || item.fileName}
                    </p>
                  </div>
                </div>
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  aria-label={`Xóa ${item.name}`}
                  className="shrink-0 text-muted-foreground hover:text-destructive"
                  onClick={() => {
                    if (commit((prev) => removeExtensionItem(prev, item.id))) {
                      showToast(`Đã xóa "${item.name}".`, "success");
                    }
                  }}
                >
                  <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                </Button>
              </div>
            ))}
          </div>
        )}
      </SettingCard>
    </>
  );
}
