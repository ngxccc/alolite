import { formatIpcError } from "@/shared/api/ipc";
import { useEffect, useId, useRef, useState } from "react";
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
  const errorId = useId();
  const prevOpenRef = useRef(false);
  const prevFriendIdRef = useRef(friendId);

  useEffect(() => {
    const justOpened = open && !prevOpenRef.current;
    const friendChanged = open && friendId !== prevFriendIdRef.current;
    if (justOpened || friendChanged) {
      setValue(currentAlias);
      setError(null);
      setSaving(false);
    }
    prevOpenRef.current = open;
    prevFriendIdRef.current = friendId;
  }, [open, currentAlias, friendId]);

  const submitAlias = async (rawAlias: string) => {
    if (saving) return;
    const nextAlias = rawAlias.trim();
    if (nextAlias === currentAlias.trim()) {
      onOpenChange(false);
      return;
    }
    setSaving(true);
    setError(null);
    try {
      await onSave(friendId, nextAlias);
      onOpenChange(false);
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Dialog
      open={open}
      onOpenChange={(nextOpen) => {
        if (!saving) onOpenChange(nextOpen);
      }}
    >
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
            aria-label="Biệt danh"
            aria-invalid={Boolean(error)}
            aria-describedby={error ? errorId : undefined}
            value={value}
            onChange={(e) => {
              setValue(e.target.value);
              setError(null);
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.nativeEvent.isComposing) {
                e.preventDefault();
                void submitAlias(value);
              }
            }}
            placeholder="Nhập biệt danh..."
            maxLength={50}
            autoFocus
            disabled={saving}
          />
          {error && (
            <p id={errorId} role="alert" className="text-xs text-destructive">
              {error}
            </p>
          )}
        </div>
        <DialogFooter>
          {currentAlias && (
            <Button
              type="button"
              variant="outline"
              disabled={saving}
              onClick={() => void submitAlias("")}
              className="text-destructive hover:text-destructive sm:mr-auto"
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
          <Button type="button" disabled={saving} onClick={() => void submitAlias(value)}>
            {saving ? "Đang lưu..." : "Lưu"}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
