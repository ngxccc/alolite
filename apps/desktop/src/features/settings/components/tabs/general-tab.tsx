import { useEffect, useState } from "react";
import { FolderOpen } from "lucide-react";
import { formatIpcError, getIpcClient } from "@/shared/api/ipc";
import { useUIStore } from "@/stores";
import { Button } from "@/shared/ui/button";
import { RowDivider, SectionHeading, SettingCard, SwitchRow } from "../primitives";
import type { SettingsTabProps } from "../types";

export function GeneralTab({ settings, updateSettings }: SettingsTabProps) {
  const showToast = useUIStore((s) => s.showToast);
  const [autostartEnabled, setAutostartEnabled] = useState(false);
  const [autostartSaving, setAutostartSaving] = useState(false);

  useEffect(() => {
    let active = true;
    getIpcClient()
      .getAutostartEnabled()
      .then((val) => {
        if (active) setAutostartEnabled(Boolean(val));
      })
      .catch(() => {
        if (active) setAutostartEnabled(false);
      });
    return () => {
      active = false;
    };
  }, []);

  const handleAutostartChange = (next: boolean) => {
    if (autostartSaving) return;
    setAutostartSaving(true);
    setAutostartEnabled(next);
    void getIpcClient()
      .setAutostartEnabled(next, true)
      .then((val) => setAutostartEnabled(Boolean(val)))
      .catch((err) => {
        setAutostartEnabled(!next);
        showToast(`Không thể cập nhật khởi động cùng hệ thống: ${formatIpcError(err)}`, "error");
      })
      .finally(() => setAutostartSaving(false));
  };

  return (
    <>
      <SectionHeading>Thông báo</SectionHeading>
      <SettingCard>
        <SwitchRow
          label="Hiển thị thông báo hệ thống"
          desc="Gửi thông báo hệ điều hành khi có tin nhắn mới hoặc cuộc gọi đến."
          checked={settings.enable_notifications}
          onChange={(v) => updateSettings({ enable_notifications: v })}
        />
        <RowDivider />
        <SwitchRow
          label="Phát âm thanh thông báo"
          desc="Phát âm thanh hệ thống mặc định kèm thông báo tin nhắn hoặc cuộc gọi đến."
          checked={settings.play_notification_sound}
          disabled={!settings.enable_notifications}
          onChange={(v) => updateSettings({ play_notification_sound: v })}
        />
        <RowDivider />
        <SwitchRow
          label="Hiển thị ảnh đại diện trong thông báo"
          desc="Hiển thị ảnh đại diện người gửi/nhóm kèm thông báo khi hệ điều hành hỗ trợ."
          checked={settings.notification_show_avatar}
          disabled={!settings.enable_notifications}
          onChange={(v) => updateSettings({ notification_show_avatar: v })}
        />
      </SettingCard>

      <SectionHeading>Khay hệ thống</SectionHeading>
      <SettingCard>
        <SwitchRow
          label="Thu nhỏ xuống khay hệ thống khi đóng"
          desc="Giữ AloLite chạy nền để tiếp tục nhận tin nhắn khi bấm nút đóng cửa sổ."
          checked={settings.minimize_to_tray}
          onChange={(v) => updateSettings({ minimize_to_tray: v })}
        />
        <RowDivider />
        <SwitchRow
          label="Giải phóng WebView khi ẩn xuống khay hệ thống"
          desc="Đóng tiến trình giao diện khi ẩn vào khay để giảm tối đa RAM chạy nền (mở lại sẽ tải giao diện nhanh từ bộ nhớ đệm)."
          checked={settings.unload_webview_in_tray}
          disabled={!settings.minimize_to_tray}
          onChange={(v) => updateSettings({ unload_webview_in_tray: v })}
        />
        <RowDivider />
        <SwitchRow
          label="Khởi động cùng hệ thống"
          desc="Tự động mở AloLite ở chế độ chạy nền khi đăng nhập vào máy tính."
          checked={autostartEnabled}
          disabled={autostartSaving}
          onChange={handleAutostartChange}
        />
      </SettingCard>

      <SectionHeading>Thư mục tải xuống</SectionHeading>
      <SettingCard>
        <div className="px-4 py-3">
          <div className="mb-2 text-xs text-muted-foreground">
            Lưu tại:{" "}
            <code className="rounded bg-muted px-1.5 py-0.5 text-foreground">
              {settings.download_dir}
            </code>
          </div>
          <div className="flex gap-2">
            <Button
              variant="outline"
              size="sm"
              onClick={async () => {
                const dir = await getIpcClient().pickFile({
                  directory: true,
                  title: "Chọn thư mục lưu file",
                });
                if (dir) updateSettings({ download_dir: dir });
              }}
            >
              <FolderOpen className="h-3.5 w-3.5" /> Thay đổi thư mục
            </Button>
            <Button
              variant="outline"
              size="sm"
              onClick={() => void getIpcClient().openPathInOs(settings.download_dir)}
            >
              Mở thư mục
            </Button>
          </div>
        </div>
      </SettingCard>
    </>
  );
}
