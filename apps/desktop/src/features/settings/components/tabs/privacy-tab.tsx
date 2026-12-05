import { useState } from "react";
import type { HiddenChatPinMode } from "@/shared/domain/hidden-chat-pin";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import { HiddenChatPinDialog } from "@/shared/ui/hidden-chat-pin-dialog";
import { useUIStore } from "@/stores";
import { RowDivider, SectionHeading, SettingCard, SwitchRow } from "../primitives";
import type { SettingsTabProps } from "../types";

export function PrivacyTab({ settings, updateSettings }: SettingsTabProps) {
  const showToast = useUIStore((s) => s.showToast);
  const [pinDialogMode, setPinDialogMode] = useState<HiddenChatPinMode | null>(null);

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
              <Button variant="destructive" size="sm" onClick={() => setPinDialogMode("reset")}>
                Xoá PIN
              </Button>
            )}
            <Button
              variant={settings.hidden_chat_pin_configured ? "outline" : "default"}
              size="sm"
              onClick={() =>
                setPinDialogMode(settings.hidden_chat_pin_configured ? "change" : "set")
              }
            >
              {settings.hidden_chat_pin_configured ? "Đổi PIN" : "Đặt PIN"}
            </Button>
          </div>
        </div>
      </SettingCard>

      <HiddenChatPinDialog
        mode={pinDialogMode}
        onOpenChange={(open) => {
          if (!open) setPinDialogMode(null);
        }}
        onSuccess={(completedMode) => {
          if (completedMode === "reset") {
            showToast("Đã xoá mã PIN ẩn trò chuyện", "info");
          } else {
            showToast("Đã cập nhật mã PIN ẩn trò chuyện", "success");
          }
        }}
      />
    </>
  );
}
