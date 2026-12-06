import { RowDivider, SectionHeading, SelectRow, SettingCard, SwitchRow } from "../primitives";
import type { SettingsTabProps } from "../types";

export function MessagesTab({ settings, updateSettings }: SettingsTabProps) {
  return (
    <>
      <SectionHeading>Cài đặt tin nhắn</SectionHeading>
      <SettingCard>
        <SwitchRow
          label="Hiển thị trạng thái đang soạn tin"
          checked={settings.show_typing_indicator}
          onChange={(v) => updateSettings({ show_typing_indicator: v })}
        />
        <RowDivider />
        <SelectRow
          label="Phím gửi tin nhắn"
          value={settings.send_message_key}
          onChange={(v) =>
            updateSettings({
              send_message_key: v,
            })
          }
          options={[
            { value: "enter", label: "Enter để gửi" },
            { value: "cmd_enter", label: "Ctrl/Cmd + Enter để gửi" },
          ]}
        />
        <RowDivider />
        <SwitchRow
          label="Giữ lại tin nhắn đã thu hồi (cục bộ)"
          desc="Lưu lại nội dung gốc đã nhận trên máy này kèm nhãn Đã thu hồi. Chỉ áp dụng cho tin nhắn mới sau khi bật."
          checked={settings.preserve_recalled_messages}
          onChange={(v) => updateSettings({ preserve_recalled_messages: v })}
        />
      </SettingCard>
    </>
  );
}
