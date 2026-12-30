import { useEffect, useState } from "react";
import { RotateCcw } from "lucide-react";
import { Button } from "@/shared/ui/button";
import { Label } from "@/shared/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/shared/ui/select";
import { Slider } from "@/shared/ui/slider";
import {
  CHAT_FONT_FAMILY_OPTIONS,
  CHAT_FONT_SIZE_DEFAULT_PX,
  CHAT_FONT_SIZE_MAX_PX,
  CHAT_FONT_SIZE_MIN_PX,
  TRANSLATE_TARGET_LANGUAGES,
} from "@/shared/utils/chat-typography.constants";
import {
  applyChatTypographyCssVars,
  clampChatFontSizePx,
  defaultChatTypographyPrefs,
  loadChatTypographyPrefs,
  resolveFontFamilyCss,
  saveChatTypographyPrefs,
} from "@/shared/utils/chat-typography";
import { SectionHeading, SettingCard } from "../../primitives";

export function ChatTypographySettings() {
  const [prefs, setPrefs] = useState(() => loadChatTypographyPrefs());

  useEffect(() => {
    applyChatTypographyCssVars(prefs);
  }, [prefs]);

  const update = (patch: Partial<typeof prefs>) => {
    const next = { ...prefs, ...patch };
    setPrefs(next);
    saveChatTypographyPrefs(next);
  };

  const isDefault =
    prefs.fontFamilyId === "inter" &&
    prefs.fontSizePx === CHAT_FONT_SIZE_DEFAULT_PX &&
    prefs.translateTargetLang === "vi";

  return (
    <>
      <SectionHeading
        description="Tùy chỉnh phông chữ, cỡ chữ khung chat và ngôn ngữ đích cho dịch nhanh tin nhắn."
        action={
          <Button
            type="button"
            variant="ghost"
            size="sm"
            disabled={isDefault}
            onClick={() => {
              const next = defaultChatTypographyPrefs();
              setPrefs(next);
              saveChatTypographyPrefs(next);
            }}
          >
            <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
            Đặt lại
          </Button>
        }
      >
        Phông chữ chat &amp; Dịch nhanh
      </SectionHeading>
      <SettingCard>
        <div className="flex flex-col gap-4 px-4 py-3.5">
          <div className="grid gap-3 sm:grid-cols-2">
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="chat-font-family">Phông chữ tin nhắn</Label>
              <Select
                value={prefs.fontFamilyId}
                onValueChange={(val: unknown) => {
                  if (typeof val === "string") update({ fontFamilyId: val });
                }}
              >
                <SelectTrigger id="chat-font-family" className="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {CHAT_FONT_FAMILY_OPTIONS.map((opt) => (
                    <SelectItem key={opt.id} value={opt.id}>
                      {opt.label}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>

            <div className="flex flex-col gap-1.5">
              <Label htmlFor="chat-translate-lang">Ngôn ngữ dịch mặc định</Label>
              <Select
                value={prefs.translateTargetLang}
                onValueChange={(val: unknown) => {
                  if (typeof val === "string") update({ translateTargetLang: val });
                }}
              >
                <SelectTrigger id="chat-translate-lang" className="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {TRANSLATE_TARGET_LANGUAGES.map((lang) => (
                    <SelectItem key={lang.code} value={lang.code}>
                      {lang.label}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
          </div>

          <div className="flex flex-col gap-2">
            <div className="flex items-center justify-between text-xs">
              <Label htmlFor="chat-font-size">Cỡ chữ tin nhắn</Label>
              <span className="font-medium text-foreground tabular-nums">
                {prefs.fontSizePx} px
              </span>
            </div>
            <Slider
              id="chat-font-size"
              min={CHAT_FONT_SIZE_MIN_PX}
              max={CHAT_FONT_SIZE_MAX_PX}
              step={1}
              value={[prefs.fontSizePx]}
              onValueChange={(vals: unknown) => {
                const raw: unknown = Array.isArray(vals) ? vals[0] : vals;
                update({ fontSizePx: clampChatFontSizePx(raw) });
              }}
            />
          </div>

          <div
            className="rounded-md border border-border bg-muted/40 px-3 py-2 text-foreground"
            style={{
              fontFamily: resolveFontFamilyCss(prefs.fontFamilyId),
              fontSize: `${prefs.fontSizePx}px`,
            }}
          >
            Xem trước: Tiếng Việt rõ nét với đầy đủ dấu thanh (ă, â, đ, ê, ô, ơ, ư).
          </div>
        </div>
      </SettingCard>
    </>
  );
}
