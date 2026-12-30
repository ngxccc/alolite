import { useEffect, useState } from "react";
import { Plus } from "lucide-react";
import { getIpcClient } from "@/shared/api/ipc";
import type { AutoReplyRule, QuickMessageItem } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { useSettingsStore } from "@/stores";
import { RowDivider, SectionHeading, SettingCard, SwitchRow } from "../primitives";
import type { SettingsTabProps } from "../types";
import { AutoReplyFormView, AutoReplySection } from "./utilities/auto-reply-section";
import { NewProfileFormView } from "./utilities/multi-profile-form";
import { QuickMessageFormView, QuickMessagesSection } from "./utilities/quick-message-section";
import { DiagnosticsSection, ScreenshotSection } from "./utilities/screenshot-and-diagnostics";
import { StorageUsagePanel } from "./utilities/storage-usage-panel";
import { UserscriptsManagerPanel } from "./utilities/userscripts-manager-panel";

export function UtilitiesTab({ settings, updateSettings }: SettingsTabProps) {
  const loadAutoreplyRules = useSettingsStore((s) => s.loadAutoreplyRules);

  const [activeSubView, setActiveSubView] = useState<
    "quick-message" | "auto-reply" | "new-profile" | null
  >(null);
  const [editingQm, setEditingQm] = useState<QuickMessageItem | null>(null);
  const [editingRule, setEditingRule] = useState<AutoReplyRule | null>(null);

  useEffect(() => {
    void loadAutoreplyRules();
  }, [loadAutoreplyRules]);

  if (activeSubView === "quick-message") {
    return (
      <QuickMessageFormView
        editingQm={editingQm}
        onDone={() => {
          setActiveSubView(null);
          setEditingQm(null);
        }}
      />
    );
  }

  if (activeSubView === "auto-reply") {
    return (
      <AutoReplyFormView
        editingRule={editingRule}
        onDone={() => {
          setActiveSubView(null);
          setEditingRule(null);
        }}
      />
    );
  }

  if (activeSubView === "new-profile") {
    return (
      <NewProfileFormView
        initialName={settings.multi_profile_name}
        onSaveName={(name) => updateSettings({ multi_profile_name: name })}
        onDone={() => setActiveSubView(null)}
      />
    );
  }

  return (
    <>
      <SectionHeading>Nhãn dán &amp; GIF</SectionHeading>
      <SettingCard>
        <SwitchRow
          label="Hiển thị gợi ý sticker theo từ khóa đang soạn"
          checked={settings.suggest_stickers_while_typing}
          onChange={(v) => updateSettings({ suggest_stickers_while_typing: v })}
        />
        <RowDivider />
        <SwitchRow
          label="Bật tìm kiếm và duyệt GIF trực tuyến"
          checked={settings.enable_gif_search}
          onChange={(v) => updateSettings({ enable_gif_search: v })}
        />
      </SettingCard>

      <QuickMessagesSection
        onOpenCreate={() => {
          setEditingQm(null);
          setActiveSubView("quick-message");
        }}
        onOpenEdit={(item) => {
          setEditingQm(item);
          setActiveSubView("quick-message");
        }}
      />

      <AutoReplySection
        onOpenCreate={() => {
          setEditingRule(null);
          setActiveSubView("auto-reply");
        }}
        onOpenEdit={(rule) => {
          setEditingRule(rule);
          setActiveSubView("auto-reply");
        }}
      />

      <SectionHeading
        description="Mở thêm cửa sổ AloLite độc lập với hồ sơ dữ liệu riêng."
        action={
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => setActiveSubView("new-profile")}
          >
            <Plus className="h-3.5 w-3.5" aria-hidden="true" />
            Mở Profile mới
          </Button>
        }
      >
        Đa phiên bản
      </SectionHeading>
      {settings.multi_profile_name.trim() ? (
        <SettingCard>
          <div className="flex items-center justify-between gap-3 px-4 py-2.5 text-sm">
            <span className="text-muted-foreground">
              Profile gần nhất:{" "}
              <code className="rounded bg-muted px-1.5 py-0.5 text-xs text-foreground">
                {settings.multi_profile_name.trim()}
              </code>
            </span>
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onClick={() => void getIpcClient().spawnMultiProfile(settings.multi_profile_name)}
            >
              Mở lại
            </Button>
          </div>
        </SettingCard>
      ) : null}

      <ScreenshotSection />
      <StorageUsagePanel />
      <UserscriptsManagerPanel />
      <DiagnosticsSection />
    </>
  );
}
