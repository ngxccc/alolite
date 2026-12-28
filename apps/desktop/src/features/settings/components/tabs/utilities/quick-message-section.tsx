import { useState } from "react";
import { Image as ImageIcon, Pencil, Plus, RefreshCw, Trash2 } from "lucide-react";
import { formatIpcError, getIpcClient } from "@/shared/api/ipc";
import type { QuickMessageItem } from "@/shared/types/ipc.generated";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import { Input } from "@/shared/ui/input";
import { Label } from "@/shared/ui/label";
import { Textarea } from "@/shared/ui/textarea";
import { cn } from "cn";
import { useBusinessStore, useUIStore } from "@/stores";
import { SectionHeading, SettingCard, SettingsSubView } from "../../primitives";

export function QuickMessageFormView({
  editingQm,
  onDone,
}: {
  editingQm: QuickMessageItem | null;
  onDone: () => void;
}) {
  const showToast = useUIStore((s) => s.showToast);
  const [qmKw, setQmKw] = useState(editingQm?.keyword ?? "");
  const [qmTitle, setQmTitle] = useState(editingQm?.title ?? "");
  const [qmBusy, setQmBusy] = useState(false);

  const normalizedQmKwValid = Boolean(qmKw.trim().replace(/^\/+/, ""));

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const normalizedKw = qmKw.trim().replace(/^\/+/, "");
    const title = qmTitle.trim();
    if (!normalizedKw || !title || qmBusy) return;
    setQmBusy(true);
    try {
      if (editingQm) {
        await getIpcClient().updateQuickMessage(editingQm.id, {
          keyword: normalizedKw,
          title,
          media: { mode: "preserve_existing" },
        });
        showToast("Đã cập nhật tin nhắn nhanh", "success");
      } else {
        await getIpcClient().createQuickMessage({
          keyword: normalizedKw,
          title,
          media_json: null,
        });
        showToast("Đã tạo tin nhắn nhanh", "success");
      }
      onDone();
    } catch (err) {
      showToast(
        `${editingQm ? "Không thể cập nhật" : "Không thể tạo"} tin nhắn nhanh: ${formatIpcError(err)}`,
        "error",
      );
    } finally {
      setQmBusy(false);
    }
  };

  return (
    <SettingsSubView
      title={editingQm ? "Sửa tin nhắn nhanh" : "Thêm tin nhắn nhanh"}
      description={
        <>
          Gõ <code className="rounded bg-muted px-1">/từ_khóa</code> trong khung chat để chèn nhanh
          nội dung này.
        </>
      }
      backLabel="Tiện ích"
      onBack={onDone}
    >
      <form onSubmit={(e) => void handleSubmit(e)} className="flex flex-col gap-3">
        <div className="flex flex-col gap-1.5">
          <Label htmlFor="qm-keyword">Từ khóa</Label>
          <Input
            id="qm-keyword"
            autoFocus
            value={qmKw}
            onChange={(e) => setQmKw(e.target.value)}
            placeholder="vd. chao"
          />
        </div>
        <div className="flex flex-col gap-1.5">
          <Label htmlFor="qm-title">Nội dung tin nhắn</Label>
          <Textarea
            id="qm-title"
            rows={4}
            value={qmTitle}
            onChange={(e) => setQmTitle(e.target.value)}
            placeholder="Nhập nội dung tin nhắn nhanh…"
          />
        </div>
        <div className="flex justify-end gap-2 pt-2">
          <Button type="button" variant="outline" disabled={qmBusy} onClick={onDone}>
            Hủy
          </Button>
          <Button type="submit" disabled={qmBusy || !normalizedQmKwValid || !qmTitle.trim()}>
            {editingQm ? "Lưu thay đổi" : "Tạo tin nhắn nhanh"}
          </Button>
        </div>
      </form>
    </SettingsSubView>
  );
}

export function QuickMessagesSection({
  onOpenCreate,
  onOpenEdit,
}: {
  onOpenCreate: () => void;
  onOpenEdit: (item: QuickMessageItem) => void;
}) {
  const showToast = useUIStore((s) => s.showToast);
  const quickMessages = useBusinessStore((s) => s.quickMessages);
  const [qmBusy, setQmBusy] = useState(false);
  const [qmSyncing, setQmSyncing] = useState(false);

  const handleSync = async () => {
    setQmSyncing(true);
    setQmBusy(true);
    try {
      await getIpcClient().syncQuickMessages(true);
      showToast("Đã đồng bộ tin nhắn nhanh với máy chủ", "success");
    } catch (err) {
      showToast(`Không thể đồng bộ tin nhắn nhanh: ${formatIpcError(err)}`, "error");
    } finally {
      setQmSyncing(false);
      setQmBusy(false);
    }
  };

  return (
    <>
      <SectionHeading
        description="Gõ /từ_khóa trong khung soạn tin nhắn để chèn nhanh."
        action={
          <div className="flex items-center gap-1.5">
            <Button
              type="button"
              variant="ghost"
              size="sm"
              disabled={qmBusy}
              onClick={() => void handleSync()}
            >
              <RefreshCw
                className={cn("h-3.5 w-3.5", qmSyncing && "animate-spin")}
                aria-hidden="true"
              />
              {qmSyncing ? "Đang đồng bộ…" : "Đồng bộ"}
            </Button>
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={qmBusy}
              onClick={onOpenCreate}
            >
              <Plus className="h-3.5 w-3.5" aria-hidden="true" />
              Thêm
            </Button>
          </div>
        }
      >
        Tin nhắn nhanh
      </SectionHeading>
      <SettingCard>
        {quickMessages.length === 0 ? (
          <div className="px-4 py-4 text-xs text-muted-foreground">
            Chưa có tin nhắn nhanh nào. Bấm Thêm để tạo mới hoặc Đồng bộ để tải từ máy chủ.
          </div>
        ) : (
          <div className="divide-y divide-border">
            {quickMessages.map((item) => (
              <div key={item.id} className="flex items-center justify-between gap-3 px-4 py-2.5">
                <div className="flex min-w-0 flex-1 items-baseline gap-2 text-sm">
                  <code className="shrink-0 rounded bg-muted px-1.5 py-0.5 text-xs text-foreground">
                    /{item.keyword}
                  </code>
                  {item.media_json ? (
                    <Badge variant="secondary" className="shrink-0 gap-1 px-1.5 py-0 text-[10px]">
                      <ImageIcon className="h-2.5 w-2.5" aria-hidden="true" />
                      Ảnh
                    </Badge>
                  ) : null}
                  <span className="truncate text-foreground">{item.title}</span>
                </div>
                <div className="flex shrink-0 items-center gap-0.5">
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    disabled={qmBusy}
                    aria-label={`Sửa tin nhắn nhanh ${item.keyword}`}
                    onClick={() => onOpenEdit(item)}
                  >
                    <Pencil className="h-3.5 w-3.5 text-muted-foreground" aria-hidden="true" />
                  </Button>
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    disabled={qmBusy}
                    aria-label={`Xóa tin nhắn nhanh ${item.keyword}`}
                    className="text-muted-foreground hover:text-destructive"
                    onClick={async () => {
                      setQmBusy(true);
                      try {
                        await getIpcClient().deleteQuickMessages([item.id]);
                        showToast("Đã xóa tin nhắn nhanh", "success");
                      } catch (err) {
                        showToast(`Không thể xóa tin nhắn nhanh: ${formatIpcError(err)}`, "error");
                      } finally {
                        setQmBusy(false);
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
    </>
  );
}
