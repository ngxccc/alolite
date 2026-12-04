import { useEffect, useState } from "react";
import { FileText, FolderOpen } from "lucide-react";
import { exportDiagnosticReport, openDiagnosticsDir, spawnMultiProfile } from "@/shared/commands";
import { useSettingsStore, useUIStore } from "@/stores";
import type { AutoReplyRule } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { Input } from "@/shared/ui/input";
import { SectionHeading, SettingCard, SwitchRow } from "../primitives";
import type { SettingsTabProps } from "../types";

export function UtilitiesTab({ settings, updateSettings }: SettingsTabProps) {
  const showToast = useUIStore((s) => s.showToast);
  const autoReplyRules = useSettingsStore((s) => s.autoreplyRules);
  const loadAutoreplyRules = useSettingsStore((s) => s.loadAutoreplyRules);
  const saveAutoreplyRules = useSettingsStore((s) => s.saveAutoreplyRules);
  const [newRuleKw, setNewRuleKw] = useState("");
  const [newRuleReply, setNewRuleReply] = useState("");
  const [lastDiagnosticPath, setLastDiagnosticPath] = useState<string | null>(null);
  const [exportingReport, setExportingReport] = useState(false);

  useEffect(() => {
    void loadAutoreplyRules();
  }, [loadAutoreplyRules]);

  return (
    <>
      <SectionHeading>Nhãn dán &amp; GIF</SectionHeading>
      <SettingCard>
        <SwitchRow
          label="Hiển thị gợi ý sticker theo từ khóa đang soạn"
          checked={settings.suggest_stickers_while_typing}
          onChange={(v) => updateSettings({ suggest_stickers_while_typing: v })}
        />
        <SwitchRow
          label="Bật tìm kiếm và duyệt GIF trực tuyến"
          checked={settings.enable_gif_search}
          onChange={(v) => updateSettings({ enable_gif_search: v })}
        />
        <div className="flex flex-col gap-1.5 border-t border-border px-4 py-3">
          <div className="text-sm font-medium text-foreground">
            Khóa API Google Tenor v2 mở rộng (tùy chọn)
          </div>
          <p className="text-xs text-muted-foreground">
            Để trống sẽ dùng kho GIF mặc định của Zalo (Giphy). Nhập khóa Google Tenor API v2
            (tenor.googleapis.com) để tìm thêm nhiều GIF ngoài kho mặc định, hoặc dán trực tiếp liên
            kết HTTPS của ảnh GIF vào ô tìm kiếm.
          </p>
          <Input
            type="password"
            value={settings.gif_external_api_key}
            onChange={(e) => updateSettings({ gif_external_api_key: e.target.value })}
            placeholder="Nhập khóa Google Tenor API v2 (không bắt buộc)…"
            aria-label="Khóa API Google Tenor v2 tìm kiếm GIF"
          />
        </div>
      </SettingCard>

      <SectionHeading>Đa phiên bản</SectionHeading>
      <SettingCard>
        <div className="px-4 py-3">
          <div className="flex gap-1.5">
            <Input
              value={settings.multi_profile_name}
              onChange={(e) => updateSettings({ multi_profile_name: e.target.value })}
              placeholder="Tên profile phụ (vd. acc2)"
            />
            <Button
              variant="outline"
              onClick={() => void spawnMultiProfile(settings.multi_profile_name)}
            >
              Mở Profile mới
            </Button>
          </div>
        </div>
      </SettingCard>

      <SectionHeading>Tự động trả lời</SectionHeading>
      <SettingCard>
        <div className="px-4 py-3">
          {autoReplyRules.map((rule) => (
            <div
              key={rule.id}
              className="flex items-center justify-between border-b border-border py-2 last:border-0"
            >
              <span className="text-sm">
                <code className="rounded bg-muted px-1.5 py-0.5 text-xs">{rule.keyword}</code> →{" "}
                {rule.reply_text}
              </span>
              <Button
                variant="destructive"
                size="sm"
                onClick={async () => {
                  const next = autoReplyRules.filter((r) => r.id !== rule.id);
                  await saveAutoreplyRules(next);
                }}
              >
                Xóa
              </Button>
            </div>
          ))}
          <div className="mt-2 flex gap-1.5">
            <Input
              value={newRuleKw}
              onChange={(e) => setNewRuleKw(e.target.value)}
              placeholder="Từ khóa (vd. /ping)"
            />
            <Input
              value={newRuleReply}
              onChange={(e) => setNewRuleReply(e.target.value)}
              placeholder="Nội dung trả lời…"
            />
            <Button
              variant="default"
              onClick={async () => {
                if (!newRuleKw.trim() || !newRuleReply.trim()) return;
                const next: AutoReplyRule[] = [
                  ...autoReplyRules,
                  {
                    id: `rule_${Date.now()}`,
                    keyword: newRuleKw.trim(),
                    match_mode: "contains",
                    reply_text: newRuleReply.trim(),
                    enabled: true,
                    scope: "direct",
                  },
                ];
                setNewRuleKw("");
                setNewRuleReply("");
                await saveAutoreplyRules(next);
              }}
            >
              Thêm
            </Button>
          </div>
        </div>
      </SettingCard>

      <SectionHeading>Chẩn đoán &amp; Báo lỗi</SectionHeading>
      <SettingCard>
        <div className="flex flex-col gap-2.5 px-4 py-3">
          <div className="text-xs text-muted-foreground">
            Xuất tệp báo cáo chỉ gồm nhật ký{" "}
            <code className="rounded bg-muted px-1">alolite.log</code> và{" "}
            <code className="rounded bg-muted px-1">crash.log</code> đã ẩn token/cookie, tuyệt đối
            không kèm <code className="rounded bg-muted px-1">session.json</code> hay lịch sử trò
            chuyện.
          </div>
          <div className="flex flex-wrap gap-2">
            <Button
              variant="outline"
              size="sm"
              disabled={exportingReport}
              onClick={async () => {
                setExportingReport(true);
                try {
                  const p = await exportDiagnosticReport();
                  setLastDiagnosticPath(p);
                  showToast(`Đã xuất báo cáo chẩn đoán: ${p}`, "success");
                } catch (err) {
                  showToast(`Không thể xuất báo cáo: ${String(err)}`, "error");
                } finally {
                  setExportingReport(false);
                }
              }}
            >
              <FileText className="h-3.5 w-3.5" aria-hidden="true" />{" "}
              {exportingReport ? "Đang xuất…" : "Xuất báo cáo chẩn đoán"}
            </Button>
            <Button
              variant="outline"
              size="sm"
              onClick={() => {
                void openDiagnosticsDir().catch((err) =>
                  showToast(`Không thể mở thư mục báo cáo: ${String(err)}`, "error"),
                );
              }}
            >
              <FolderOpen className="h-3.5 w-3.5" aria-hidden="true" /> Mở thư mục báo cáo
            </Button>
          </div>
          {lastDiagnosticPath ? (
            <div className="text-xs text-muted-foreground">
              Đã lưu tại:{" "}
              <code className="rounded bg-muted px-1.5 py-0.5 break-all text-foreground">
                {lastDiagnosticPath}
              </code>
            </div>
          ) : null}
        </div>
      </SettingCard>
    </>
  );
}
