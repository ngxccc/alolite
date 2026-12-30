import { Label } from "@/shared/ui/label";
import { RadioGroup, RadioGroupItem } from "@/shared/ui/radio-group";
import { cn } from "cn";
import { SectionHeading, SelectRow, SettingCard, ThemeThumbnail } from "../primitives";
import type { SettingsTabProps } from "../types";
import { ChatTypographySettings } from "./appearance/chat-typography-settings";
import { ChatWallpaperSettings } from "./appearance/chat-wallpaper-settings";

export function AppearanceTab({ settings, updateSettings }: SettingsTabProps) {
  return (
    <>
      <SectionHeading>Chủ đề giao diện</SectionHeading>
      <SettingCard>
        <div className="px-4 py-4">
          <RadioGroup
            value={settings.theme_mode}
            onValueChange={(value: unknown) => {
              if (value === "light" || value === "dark" || value === "system") {
                const mode: "light" | "dark" | "system" = value;
                updateSettings({ theme_mode: mode });
              }
            }}
            className="grid grid-cols-3 gap-3"
          >
            {(
              [
                { id: "light" as const, label: "Sáng" },
                { id: "dark" as const, label: "Tối" },
                { id: "system" as const, label: "Hệ thống" },
              ] as const
            ).map((opt) => {
              const selected = settings.theme_mode === opt.id;
              const radioId = `theme-mode-${opt.id}`;
              return (
                <div
                  key={opt.id}
                  className={cn(
                    "flex flex-col items-center gap-2 rounded-lg border-2 p-2 transition-colors",
                    selected ? "border-primary" : "border-border hover:border-muted-foreground",
                  )}
                >
                  <Label htmlFor={radioId} className="w-full cursor-pointer">
                    <ThemeThumbnail mode={opt.id} />
                  </Label>
                  <div className="flex items-center gap-1.5">
                    <RadioGroupItem id={radioId} value={opt.id} />
                    <Label
                      htmlFor={radioId}
                      className="cursor-pointer text-xs font-normal text-foreground"
                    >
                      {opt.label}
                    </Label>
                  </div>
                </div>
              );
            })}
          </RadioGroup>
        </div>
      </SettingCard>

      <SectionHeading>Cỡ chữ & Hiển thị</SectionHeading>
      <SettingCard>
        <SelectRow
          label="Cỡ chữ toàn ứng dụng"
          value={settings.font_size}
          onChange={(v) => updateSettings({ font_size: v })}
          options={[
            { value: "small", label: "Nhỏ" },
            { value: "medium", label: "Tiêu chuẩn" },
            { value: "large", label: "Lớn" },
          ]}
        />
      </SettingCard>

      <ChatTypographySettings />

      <ChatWallpaperSettings />
    </>
  );
}
