import { isCloudThread } from "@/shared/domain/threads";
import { useState } from "react";
import { Monitor, RefreshCw, RotateCcw, Smartphone, Trash2 } from "lucide-react";
import { formatIpcError, getIpcClient } from "@/shared/api/ipc";
import { Button } from "@/shared/ui/button";
import { Card } from "@/shared/ui/card";
import { Input } from "@/shared/ui/input";
import { useChatStore, useUIStore } from "@/stores";
import { SectionHeading, SettingCard } from "../primitives";

export function SyncTab() {
  const activeDbPath = useUIStore((s) => s.activeDbPath);
  const setPhoneSyncOpen = useUIStore((s) => s.setPhoneSyncOpen);
  const setWipeConfirmOpen = useUIStore((s) => s.setWipeConfirmOpen);
  const showToast = useUIStore((s) => s.showToast);
  const isSyncing = useChatStore((s) => s.isSyncing);
  const setIsSyncing = useChatStore((s) => s.setIsSyncing);
  const threads = useChatStore((s) => s.threads);
  const [migratePath, setMigratePath] = useState("");

  return (
    <>
      <Card className="mb-4 flex flex-col items-center justify-center gap-0 rounded-lg py-8 ring-0">
        <div className="mb-3 flex items-center gap-3">
          <div className="flex h-10 w-10 items-center justify-center rounded-full border-2 border-border">
            <Smartphone className="h-5 w-5 text-primary" aria-hidden="true" />
          </div>
          <div className="flex gap-1" aria-hidden="true">
            <div className="h-1.5 w-1.5 rounded-full bg-primary/40" />
            <div className="h-1.5 w-1.5 rounded-full bg-primary/60" />
            <div className="h-1.5 w-1.5 rounded-full bg-primary" />
          </div>
          <div className="flex h-10 w-10 items-center justify-center rounded-full border-2 border-primary bg-primary/10">
            <Monitor className="h-5 w-5 text-primary" aria-hidden="true" />
          </div>
        </div>
        <div className="text-sm font-medium text-foreground">Đồng bộ tin nhắn</div>
        <div className="mt-1 text-xs text-muted-foreground">
          Đồng bộ tin nhắn từ điện thoại sang AloLite
        </div>
      </Card>

      <SettingCard>
        <div className="px-4 py-3">
          <div className="mb-2 text-xs text-muted-foreground">
            CSDL đang dùng:{" "}
            <code className="rounded bg-muted px-1.5 py-0.5 break-all text-foreground">
              {activeDbPath}
            </code>
          </div>
          <div className="flex flex-wrap gap-2">
            <Button variant="default" size="sm" onClick={() => setPhoneSyncOpen(true)}>
              Đồng bộ từ điện thoại
            </Button>
            {isSyncing ? (
              <Button
                variant="destructive"
                size="sm"
                onClick={() => void getIpcClient().cancelCloudSync()}
              >
                Dừng đồng bộ Nhóm/Cloud
              </Button>
            ) : (
              <Button
                variant="outline"
                size="sm"
                onClick={() => {
                  const targets = threads
                    .filter((t) => t.is_group || isCloudThread(t))
                    .map<[string, string, boolean]>((t) => [t.id, t.name, t.is_group]);
                  setIsSyncing(true);
                  void getIpcClient().syncHistory(targets);
                }}
              >
                <RefreshCw className="h-3.5 w-3.5" /> Đồng bộ Nhóm &amp; Cloud
              </Button>
            )}
          </div>
        </div>
      </SettingCard>

      <SectionHeading>Nhập lịch sử từ tệp sao lưu</SectionHeading>
      <SettingCard>
        <div className="px-4 py-3">
          <div className="mb-2 flex gap-1.5">
            <Input
              aria-label="Đường dẫn file hoặc thư mục sao lưu Zalo"
              value={migratePath}
              onChange={(e) => setMigratePath(e.target.value)}
              placeholder="Đường dẫn file hoặc thư mục Zalo…"
            />
            <Button
              variant="outline"
              onClick={async () => {
                const p = await getIpcClient().pickFile({
                  title: "Chọn file hoặc thư mục dữ liệu Zalo",
                });
                if (p) setMigratePath(p);
              }}
            >
              Duyệt…
            </Button>
            <Button
              variant="default"
              onClick={async () => {
                if (!migratePath.trim()) return;
                try {
                  await getIpcClient().importLocalHistory(migratePath.trim());
                } catch (e) {
                  showToast(formatIpcError(e), "error");
                }
              }}
            >
              Nhập ngay
            </Button>
          </div>
          <Button
            variant="outline"
            size="sm"
            className="w-fit"
            onClick={async () => {
              try {
                await getIpcClient().autoDetectImportHistory();
              } catch (e) {
                showToast(formatIpcError(e), "error");
              }
            }}
          >
            Tự động quét dữ liệu Zalo trên máy
          </Button>
        </div>
      </SettingCard>

      <SectionHeading>Dữ liệu cục bộ</SectionHeading>
      <SettingCard>
        <div className="flex items-center justify-between gap-4 border-b border-border px-4 py-3">
          <div>
            <div className="text-sm font-medium">Xóa bộ nhớ đệm tin nhắn</div>
            <div className="text-xs text-muted-foreground">
              Xóa lịch sử tin nhắn cục bộ và đồng bộ lại; giữ nguyên tài khoản và cài đặt.
            </div>
          </div>
          <Button
            variant="outline"
            size="sm"
            className="shrink-0"
            onClick={() => setWipeConfirmOpen(true, "messages")}
          >
            <Trash2 className="h-3.5 w-3.5" /> Xóa bộ nhớ đệm
          </Button>
        </div>
        <div className="flex items-center justify-between gap-4 px-4 py-3">
          <div>
            <div className="text-sm font-medium text-destructive">Đặt lại ứng dụng về mặc định</div>
            <div className="text-xs text-muted-foreground">
              Đăng xuất và xóa sạch tài khoản, tin nhắn, cài đặt, bộ nhớ đệm trên máy này.
            </div>
          </div>
          <Button
            variant="destructive"
            size="sm"
            className="shrink-0"
            onClick={() => setWipeConfirmOpen(true, "all")}
          >
            <RotateCcw className="h-3.5 w-3.5" /> Đặt lại
          </Button>
        </div>
      </SettingCard>
    </>
  );
}
