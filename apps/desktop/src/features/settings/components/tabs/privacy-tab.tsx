import { useState } from "react";
import { resetHiddenChatPin, setHiddenChatPin, verifyHiddenChatPin } from "@/shared/commands";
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
import { Label } from "@/shared/ui/label";
import { PinOtpInput } from "@/shared/ui/pin-otp-input";
import { useUIStore } from "@/stores";
import { RowDivider, SectionHeading, SettingCard, SwitchRow } from "../primitives";
import type { SettingsTabProps } from "../types";

export function PrivacyTab({ settings, updateSettings }: SettingsTabProps) {
  const showToast = useUIStore((s) => s.showToast);
  const [pinDialogMode, setPinDialogMode] = useState<"set" | "change" | "reset" | null>(null);
  const [oldPinInput, setOldPinInput] = useState("");
  const [pinInput, setPinInput] = useState("");
  const [pinError, setPinError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  const closePinDialog = () => {
    setPinDialogMode(null);
    setOldPinInput("");
    setPinInput("");
    setPinError(null);
  };

  const handleConfirmPinDialog = async () => {
    if (!pinDialogMode) return;
    if (pinDialogMode === "change" || pinDialogMode === "reset") {
      const oldPin = oldPinInput.trim();
      if (!/^\d{4}$/.test(oldPin)) {
        setPinError("Mã PIN hiện tại phải gồm đúng 4 chữ số.");
        return;
      }
      setSaving(true);
      try {
        await verifyHiddenChatPin(oldPin);
      } catch {
        setPinError("Mã PIN hiện tại không đúng.");
        setSaving(false);
        return;
      }
    } else {
      setSaving(true);
    }

    if (pinDialogMode === "reset") {
      try {
        await resetHiddenChatPin();
        closePinDialog();
        showToast("Đã xoá mã PIN ẩn trò chuyện", "info");
      } catch {
        setPinError("Không thể xoá mã PIN.");
      } finally {
        setSaving(false);
      }
      return;
    }

    const pin = pinInput.trim();
    if (!/^\d{4}$/.test(pin)) {
      setPinError("Mã PIN mới phải gồm đúng 4 chữ số.");
      setSaving(false);
      return;
    }
    try {
      await setHiddenChatPin(pin);
      closePinDialog();
      showToast("Đã cập nhật mã PIN ẩn trò chuyện", "success");
    } catch {
      setPinError("Không thể lưu mã PIN.");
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
        <div className="flex min-h-11 items-center justify-between gap-4 px-4 py-3">
          <div className="min-w-0 flex-1">
            <div className="flex items-center gap-2">
              <span className="text-sm text-foreground">Mã PIN ẩn trò chuyện</span>
              <Badge variant={settings.hidden_chat_pin_configured ? "online" : "secondary"}>
                {settings.hidden_chat_pin_configured ? "Đã bật" : "Chưa đặt"}
              </Badge>
            </div>
            <div className="mt-0.5 text-xs text-muted-foreground">
              {settings.hidden_chat_pin_configured
                ? "Đã thiết lập mã PIN 4 chữ số."
                : "Chưa thiết lập mã PIN."}
            </div>
          </div>
          <div className="flex shrink-0 items-center gap-2">
            {settings.hidden_chat_pin_configured && (
              <Button
                variant="destructive"
                size="sm"
                disabled={saving}
                onClick={() => {
                  setOldPinInput("");
                  setPinInput("");
                  setPinError(null);
                  setPinDialogMode("reset");
                }}
              >
                Xoá PIN
              </Button>
            )}
            <Button
              variant={settings.hidden_chat_pin_configured ? "outline" : "default"}
              size="sm"
              disabled={saving}
              onClick={() => {
                setOldPinInput("");
                setPinInput("");
                setPinError(null);
                setPinDialogMode(settings.hidden_chat_pin_configured ? "change" : "set");
              }}
            >
              {settings.hidden_chat_pin_configured ? "Đổi PIN" : "Đặt PIN"}
            </Button>
          </div>
        </div>
      </SettingCard>

      <Dialog
        open={Boolean(pinDialogMode)}
        onOpenChange={(open) => {
          if (!open) {
            closePinDialog();
          }
        }}
      >
        <DialogContent className="sm:max-w-sm">
          <DialogHeader>
            <DialogTitle>
              {pinDialogMode === "reset"
                ? "Xoá mã PIN ẩn trò chuyện"
                : pinDialogMode === "change"
                  ? "Đổi mã PIN ẩn trò chuyện"
                  : "Đặt mã PIN ẩn trò chuyện"}
            </DialogTitle>
            <DialogDescription>
              {pinDialogMode === "reset"
                ? "Nhập mã PIN hiện tại để xác nhận xoá."
                : pinDialogMode === "change"
                  ? "Nhập mã PIN hiện tại và mã PIN mới gồm 4 chữ số."
                  : "Nhập mã PIN gồm 4 chữ số để bảo vệ các hội thoại đã ẩn."}
            </DialogDescription>
          </DialogHeader>
          <div className="flex flex-col gap-4 py-2">
            {(pinDialogMode === "change" || pinDialogMode === "reset") && (
              <div className="flex flex-col items-center gap-2">
                <Label htmlFor="old-pin-otp" className="text-xs text-muted-foreground">
                  Mã PIN hiện tại
                </Label>
                <PinOtpInput
                  id="old-pin-otp"
                  value={oldPinInput}
                  disabled={saving}
                  invalid={Boolean(pinError)}
                  autoFocus
                  onChange={(value) => {
                    setOldPinInput(value);
                    setPinError(null);
                  }}
                  onSubmit={
                    pinDialogMode === "reset" ? () => void handleConfirmPinDialog() : undefined
                  }
                />
              </div>
            )}
            {pinDialogMode !== "reset" && (
              <div className="flex flex-col items-center gap-2">
                <Label htmlFor="new-pin-otp" className="text-xs text-muted-foreground">
                  {pinDialogMode === "change" ? "Mã PIN mới" : "Mã PIN 4 chữ số"}
                </Label>
                <PinOtpInput
                  id="new-pin-otp"
                  value={pinInput}
                  disabled={saving}
                  invalid={Boolean(pinError)}
                  autoFocus={pinDialogMode === "set"}
                  onChange={(value) => {
                    setPinInput(value);
                    setPinError(null);
                  }}
                  onSubmit={() => void handleConfirmPinDialog()}
                />
              </div>
            )}
            {pinError && <p className="text-center text-xs text-destructive">{pinError}</p>}
          </div>
          <DialogFooter>
            <Button variant="outline" disabled={saving} onClick={closePinDialog}>
              Hủy
            </Button>
            <Button
              variant={pinDialogMode === "reset" ? "destructive" : "default"}
              disabled={saving}
              onClick={() => void handleConfirmPinDialog()}
            >
              {pinDialogMode === "reset" ? "Xoá PIN" : "Lưu"}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  );
}
