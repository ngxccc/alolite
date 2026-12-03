import { useState } from "react";
import { resetHiddenChatPin, setHiddenChatPin } from "@/shared/commands";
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
import { useUIStore } from "@/stores";
import { RowDivider, SectionHeading, SettingCard, SwitchRow } from "../primitives";
import type { SettingsTabProps } from "../types";

export function PrivacyTab({ settings, updateSettings }: SettingsTabProps) {
  const showToast = useUIStore((s) => s.showToast);
  const [pinDialogOpen, setPinDialogOpen] = useState(false);
  const [pinInput, setPinInput] = useState("");
  const [pinError, setPinError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  const handleSavePin = async () => {
    const pin = pinInput.trim();
    if (!/^\d{4}$/.test(pin)) {
      setPinError("Mã PIN phải gồm đúng 4 chữ số.");
      return;
    }
    setSaving(true);
    try {
      await setHiddenChatPin(pin);
      setPinDialogOpen(false);
      setPinInput("");
      setPinError(null);
      showToast("Đã cập nhật mã PIN ẩn trò chuyện", "success");
    } catch {
      setPinError("Không thể lưu mã PIN.");
    } finally {
      setSaving(false);
    }
  };

  const handleResetPin = async () => {
    setSaving(true);
    try {
      await resetHiddenChatPin();
      showToast("Đã xoá mã PIN ẩn trò chuyện", "info");
    } catch {
      showToast("Không thể xoá mã PIN", "error");
    } finally {
      setSaving(false);
    }
  };

  return (
    <>
      <SectionHeading>Trạng thái hoạt động</SectionHeading>
      <SettingCard>
        <SwitchRow
          label="Hiển thị trạng thái truy cập"
          checked={settings.show_online_status}
          onChange={(v) => updateSettings({ show_online_status: v })}
        />
      </SettingCard>

      <SectionHeading>Tin nhắn</SectionHeading>
      <SettingCard>
        <SwitchRow
          label='Hiển thị trạng thái "Đã xem"'
          checked={settings.show_seen_status}
          onChange={(v) => updateSettings({ show_seen_status: v, block_seen: !v })}
        />
        <RowDivider />
        <SwitchRow
          label='Ẩn trạng thái "Đang soạn tin"'
          desc="Chặn gửi gói typing đến người khác."
          checked={settings.block_typing}
          onChange={(v) => updateSettings({ block_typing: v })}
        />
        <RowDivider />
        <SwitchRow
          label='Ẩn trạng thái "Đã nhận"'
          desc="Chặn gửi xác nhận đã nhận tin."
          checked={settings.block_delivered}
          onChange={(v) => updateSettings({ block_delivered: v })}
        />
        <RowDivider />
        <div className="flex items-center justify-between gap-4 py-2.5">
          <div>
            <div className="text-sm font-medium text-foreground">Mã PIN ẩn trò chuyện</div>
            <div className="text-xs text-muted-foreground">
              {settings.hidden_chat_pin_configured
                ? "Đã thiết lập mã PIN 4 chữ số."
                : "Chưa thiết lập mã PIN."}
            </div>
          </div>
          <div className="flex items-center gap-2">
            {settings.hidden_chat_pin_configured && (
              <Button
                variant="outline"
                size="sm"
                disabled={saving}
                onClick={() => void handleResetPin()}
              >
                Xoá PIN
              </Button>
            )}
            <Button
              variant="outline"
              size="sm"
              disabled={saving}
              onClick={() => {
                setPinInput("");
                setPinError(null);
                setPinDialogOpen(true);
              }}
            >
              {settings.hidden_chat_pin_configured ? "Đổi PIN" : "Đặt PIN"}
            </Button>
          </div>
        </div>
      </SettingCard>

      <Dialog
        open={pinDialogOpen}
        onOpenChange={(open) => {
          if (!open) {
            setPinDialogOpen(false);
            setPinInput("");
            setPinError(null);
          }
        }}
      >
        <DialogContent className="sm:max-w-sm">
          <DialogHeader>
            <DialogTitle>
              {settings.hidden_chat_pin_configured
                ? "Đổi mã PIN ẩn trò chuyện"
                : "Đặt mã PIN ẩn trò chuyện"}
            </DialogTitle>
            <DialogDescription>
              Nhập mã PIN gồm 4 chữ số để bảo vệ các hội thoại đã ẩn.
            </DialogDescription>
          </DialogHeader>
          <div className="flex flex-col gap-2 py-2">
            <Input
              type="password"
              inputMode="numeric"
              maxLength={4}
              placeholder="Nhập 4 chữ số..."
              value={pinInput}
              onChange={(e) => {
                setPinInput(e.target.value.replace(/\D/g, "").slice(0, 4));
                setPinError(null);
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  void handleSavePin();
                }
              }}
              autoFocus
            />
            {pinError && <p className="text-xs text-destructive">{pinError}</p>}
          </div>
          <DialogFooter>
            <Button
              variant="outline"
              onClick={() => {
                setPinDialogOpen(false);
                setPinInput("");
                setPinError(null);
              }}
            >
              Hủy
            </Button>
            <Button disabled={saving} onClick={() => void handleSavePin()}>
              Lưu
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  );
}
