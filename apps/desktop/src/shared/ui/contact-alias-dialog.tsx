import { useEffect, useState } from "react";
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

interface ContactAliasDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  friendId: string;
  displayName: string;
  currentAlias: string;
  onSave: (friendId: string, alias: string) => Promise<void>;
}

export function ContactAliasDialog({
  open,
  onOpenChange,
  friendId,
  displayName,
  currentAlias,
  onSave,
}: ContactAliasDialogProps) {
  const [value, setValue] = useState(currentAlias);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (open) {
      setValue(currentAlias);
      setError(null);
      setSaving(false);
    }
  }, [open, currentAlias, friendId]);

  const submitAlias = async (nextAlias: string) => {
    if (saving) return;
    setSaving(true);
    setError(null);
    try {
      await onSave(friendId, nextAlias);
      onOpenChange(false);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-sm">
        <DialogHeader>
          <DialogTitle>Đặt biệt danh</DialogTitle>
          <DialogDescription>
            Tên gợi nhớ riêng cho <span className="font-medium text-foreground">{displayName}</span>
            . Để trống để khôi phục tên gốc.
          </DialogDescription>
        </DialogHeader>
        <div className="flex flex-col gap-2 py-2">
          <Input
            value={value}
            onChange={(e) => {
              setValue(e.target.value);
              setError(null);
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                void submitAlias(value.trim());
              }
            }}
            placeholder="Nhập biệt danh..."
            maxLength={50}
            autoFocus
            disabled={saving}
          />
          {error && <p className="text-xs text-destructive">{error}</p>}
        </div>
        <DialogFooter>
          {currentAlias && (
            <Button
              type="button"
              variant="outline"
              disabled={saving}
              onClick={() => void submitAlias("")}
              className="mr-auto text-destructive hover:text-destructive"
            >
              Xóa biệt danh
            </Button>
          )}
          <Button
            type="button"
            variant="outline"
            disabled={saving}
            onClick={() => onOpenChange(false)}
          >
            Hủy
          </Button>
          <Button type="button" disabled={saving} onClick={() => void submitAlias(value.trim())}>
            {saving ? "Đang lưu..." : "Lưu"}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
