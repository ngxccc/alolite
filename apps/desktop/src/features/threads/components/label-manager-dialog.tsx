import { useEffect, useState } from "react";
import { Check, Pencil, Plus, Tag, Trash2, X } from "lucide-react";
import { deleteLabelDefinition, formatIpcError, saveLabelDefinition } from "@/shared/commands";
import type { ConversationLabel } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/shared/ui/dialog";
import { Input } from "@/shared/ui/input";
import { useUIStore } from "@/stores";
import { cn } from "cn";

const LABEL_COLOR_PRESETS = [
  "#2563eb",
  "#16a34a",
  "#eab308",
  "#f97316",
  "#dc2626",
  "#9333ea",
  "#ec4899",
  "#64748b",
] as const;

export interface LabelManagerDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  labels: ConversationLabel[];
}

export function LabelManagerDialog({ open, onOpenChange, labels }: LabelManagerDialogProps) {
  const showToast = useUIStore((s) => s.showToast);
  const [editingId, setEditingId] = useState<number | null>(null);
  const [nameInput, setNameInput] = useState("");
  const [colorInput, setColorInput] = useState<string>(LABEL_COLOR_PRESETS[0]);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!open) {
      setEditingId(null);
      setNameInput("");
      setColorInput(LABEL_COLOR_PRESETS[0]);
      setBusy(false);
    }
  }, [open]);

  const startEdit = (label: ConversationLabel) => {
    setEditingId(label.id);
    setNameInput(label.text);
    setColorInput(label.color || LABEL_COLOR_PRESETS[0]);
  };

  const resetForm = () => {
    setEditingId(null);
    setNameInput("");
    setColorInput(LABEL_COLOR_PRESETS[0]);
  };

  const handleSubmit = async () => {
    const trimmed = nameInput.trim();
    if (!trimmed || busy) return;
    setBusy(true);
    try {
      const existing = editingId !== null ? labels.find((l) => l.id === editingId) : undefined;
      await saveLabelDefinition(editingId, trimmed, existing?.emoji ?? "", colorInput);
      resetForm();
    } catch (err) {
      showToast(`Không thể lưu thẻ: ${formatIpcError(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const handleDelete = async (id: number) => {
    if (busy) return;
    setBusy(true);
    try {
      await deleteLabelDefinition(id);
      if (editingId === id) {
        resetForm();
      }
    } catch (err) {
      showToast(`Không thể xóa thẻ: ${formatIpcError(err)}`);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2 text-base">
            <Tag className="h-4 w-4 text-primary" aria-hidden="true" />
            Quản lý thẻ phân loại
          </DialogTitle>
          <DialogDescription>
            Tạo, chỉnh sửa hoặc xóa thẻ phân loại hội thoại (đồng bộ với Zalo).
          </DialogDescription>
        </DialogHeader>

        <div className="flex flex-col gap-3">
          <div className="flex items-center gap-2">
            <Input
              value={nameInput}
              onChange={(e) => setNameInput(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  void handleSubmit();
                }
              }}
              placeholder={editingId !== null ? "Sửa tên thẻ..." : "Tên thẻ mới..."}
              disabled={busy}
              className="h-9 flex-1 text-sm"
            />
            {editingId !== null ? (
              <Button
                type="button"
                variant="ghost"
                size="icon"
                aria-label="Hủy sửa"
                onClick={resetForm}
                disabled={busy}
                className="h-9 w-9 shrink-0"
              >
                <X className="h-4 w-4" aria-hidden="true" />
              </Button>
            ) : null}
            <Button
              type="button"
              size="sm"
              onClick={() => void handleSubmit()}
              disabled={busy || !nameInput.trim()}
              className="h-9 shrink-0 gap-1"
            >
              {editingId !== null ? (
                <>
                  <Check className="h-3.5 w-3.5" aria-hidden="true" />
                  Lưu
                </>
              ) : (
                <>
                  <Plus className="h-3.5 w-3.5" aria-hidden="true" />
                  Thêm
                </>
              )}
            </Button>
          </div>

          <div className="flex items-center gap-1.5">
            <span className="mr-1 text-xs text-muted-foreground">Màu thẻ:</span>
            {LABEL_COLOR_PRESETS.map((hex) => (
              <Button
                key={hex}
                type="button"
                variant="ghost"
                size="icon-xs"
                aria-label={`Chọn màu ${hex}`}
                onClick={() => setColorInput(hex)}
                style={{ backgroundColor: hex }}
                className={cn(
                  "h-5 w-5 rounded-full p-0 transition-transform hover:opacity-100",
                  colorInput === hex
                    ? "scale-110 ring-2 ring-foreground ring-offset-2 ring-offset-background"
                    : "opacity-80",
                )}
              >
                {colorInput === hex ? <Check className="h-3 w-3 text-white" /> : null}
              </Button>
            ))}
          </div>

          <div className="max-h-60 space-y-1 overflow-y-auto rounded-md border border-border p-1.5">
            {labels.length === 0 ? (
              <div className="py-6 text-center text-xs text-muted-foreground">
                Chưa có thẻ phân loại nào
              </div>
            ) : (
              labels.map((label) => (
                <div
                  key={label.id}
                  className="flex items-center justify-between gap-2 rounded-md px-2 py-1.5 hover:bg-muted/60"
                >
                  <div className="flex min-w-0 items-center gap-2">
                    <span
                      className="h-2.5 w-2.5 shrink-0 rounded-full"
                      style={{ backgroundColor: label.color || "#64748b" }}
                    />
                    <span className="truncate text-sm font-medium text-foreground">
                      {label.emoji ? `${label.emoji} ${label.text}` : label.text}
                    </span>
                    <span className="shrink-0 text-xs text-muted-foreground tabular-nums">
                      ({label.conversations.length})
                    </span>
                  </div>
                  <div className="flex shrink-0 items-center gap-1">
                    <Button
                      type="button"
                      variant="ghost"
                      size="icon-xs"
                      aria-label={`Sửa thẻ ${label.text}`}
                      onClick={() => startEdit(label)}
                      disabled={busy}
                    >
                      <Pencil className="h-3.5 w-3.5" aria-hidden="true" />
                    </Button>
                    <Button
                      type="button"
                      variant="ghost"
                      size="icon-xs"
                      aria-label={`Xóa thẻ ${label.text}`}
                      onClick={() => void handleDelete(label.id)}
                      disabled={busy}
                      className="text-destructive hover:text-destructive"
                    >
                      <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                    </Button>
                  </div>
                </div>
              ))
            )}
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}
