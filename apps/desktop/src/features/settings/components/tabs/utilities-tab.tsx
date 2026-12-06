import { useEffect, useState } from "react";
import {
  Check,
  FileText,
  FolderOpen,
  Image as ImageIcon,
  Pencil,
  RefreshCw,
  X,
} from "lucide-react";
import {
  createQuickMessage,
  deleteQuickMessages,
  exportDiagnosticReport,
  formatIpcError,
  openDiagnosticsDir,
  spawnMultiProfile,
  syncQuickMessages,
  updateQuickMessage,
} from "@/shared/commands";
import { useBusinessStore, useSettingsStore, useUIStore } from "@/stores";
import type { AutoReplyRule } from "@/shared/types/ipc.generated";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import { Input } from "@/shared/ui/input";
import { SectionHeading, SettingCard, SwitchRow } from "../primitives";
import type { SettingsTabProps } from "../types";

export function UtilitiesTab({ settings, updateSettings }: SettingsTabProps) {
  const showToast = useUIStore((s) => s.showToast);
  const autoReplyRules = useSettingsStore((s) => s.autoreplyRules);
  const loadAutoreplyRules = useSettingsStore((s) => s.loadAutoreplyRules);
  const saveAutoreplyRules = useSettingsStore((s) => s.saveAutoreplyRules);
  const quickMessages = useBusinessStore((s) => s.quickMessages);
  const [newQmKw, setNewQmKw] = useState("");
  const [newQmTitle, setNewQmTitle] = useState("");
  const [editingQmId, setEditingQmId] = useState<number | null>(null);
  const [editingQmKw, setEditingQmKw] = useState("");
  const [editingQmTitle, setEditingQmTitle] = useState("");
  const [qmBusy, setQmBusy] = useState(false);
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

      <div className="flex items-center justify-between">
        <SectionHeading>Tin nhắn nhanh</SectionHeading>
        <Button
          type="button"
          variant="outline"
          size="sm"
          disabled={qmBusy}
          onClick={async () => {
            setQmBusy(true);
            try {
              await syncQuickMessages(true);
              showToast("Đã đồng bộ tin nhắn nhanh với máy chủ", "success");
            } catch (err) {
              showToast(`Không thể đồng bộ tin nhắn nhanh: ${formatIpcError(err)}`, "error");
            } finally {
              setQmBusy(false);
            }
          }}
        >
          <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
          Đồng bộ
        </Button>
      </div>
      <SettingCard>
        <div className="px-4 py-3">
          {quickMessages.length === 0 ? (
            <div className="pb-2 text-xs text-muted-foreground">
              Chưa có tin nhắn nhanh. Gõ <code className="rounded bg-muted px-1">/từ_khóa</code>{" "}
              trong khung soạn để chèn nhanh.
            </div>
          ) : (
            quickMessages.map((item) => (
              <div
                key={item.id}
                className="flex items-center justify-between gap-2 border-b border-border py-2 last:border-0"
              >
                {editingQmId === item.id ? (
                  <div className="flex flex-1 items-center gap-1.5">
                    <Input
                      value={editingQmKw}
                      onChange={(e) => setEditingQmKw(e.target.value)}
                      placeholder="Từ khóa"
                      className="w-32"
                    />
                    <Input
                      value={editingQmTitle}
                      onChange={(e) => setEditingQmTitle(e.target.value)}
                      placeholder="Nội dung tin nhắn nhanh…"
                    />
                    <Button
                      type="button"
                      variant="default"
                      size="icon-sm"
                      disabled={qmBusy || !editingQmKw.trim() || !editingQmTitle.trim()}
                      aria-label="Lưu tin nhắn nhanh"
                      onClick={async () => {
                        setQmBusy(true);
                        try {
                          const normalizedKw = editingQmKw.trim().replace(/^\/+/, "");
                          if (!normalizedKw) return;
                          await updateQuickMessage(item.id, {
                            keyword: normalizedKw,
                            title: editingQmTitle.trim(),
                            media: { mode: "preserve_existing" },
                          });
                          setEditingQmId(null);
                          showToast("Đã cập nhật tin nhắn nhanh", "success");
                        } catch (err) {
                          showToast(
                            `Không thể cập nhật tin nhắn nhanh: ${formatIpcError(err)}`,
                            "error",
                          );
                        } finally {
                          setQmBusy(false);
                        }
                      }}
                    >
                      <Check className="h-3.5 w-3.5" aria-hidden="true" />
                    </Button>
                    <Button
                      type="button"
                      variant="ghost"
                      size="icon-sm"
                      aria-label="Hủy sửa"
                      onClick={() => setEditingQmId(null)}
                    >
                      <X className="h-3.5 w-3.5" aria-hidden="true" />
                    </Button>
                  </div>
                ) : (
                  <>
                    <div className="min-w-0 flex-1 text-sm">
                      <code className="rounded bg-muted px-1.5 py-0.5 text-xs">
                        /{item.keyword}
                      </code>{" "}
                      {item.media_json ? (
                        <Badge variant="secondary" className="mr-1 gap-1 px-1.5 py-0 text-[10px]">
                          <ImageIcon className="h-2.5 w-2.5" aria-hidden="true" />
                          Ảnh
                        </Badge>
                      ) : null}
                      <span className="text-foreground">{item.title}</span>
                    </div>
                    <div className="flex shrink-0 items-center gap-1">
                      <Button
                        type="button"
                        variant="ghost"
                        size="icon-sm"
                        disabled={qmBusy}
                        aria-label={`Sửa tin nhắn nhanh ${item.keyword}`}
                        onClick={() => {
                          setEditingQmId(item.id);
                          setEditingQmKw(item.keyword);
                          setEditingQmTitle(item.title);
                        }}
                      >
                        <Pencil className="h-3.5 w-3.5" aria-hidden="true" />
                      </Button>
                      <Button
                        type="button"
                        variant="destructive"
                        size="sm"
                        disabled={qmBusy}
                        onClick={async () => {
                          setQmBusy(true);
                          try {
                            await deleteQuickMessages([item.id]);
                            showToast("Đã xóa tin nhắn nhanh", "success");
                          } catch (err) {
                            showToast(
                              `Không thể xóa tin nhắn nhanh: ${formatIpcError(err)}`,
                              "error",
                            );
                          } finally {
                            setQmBusy(false);
                          }
                        }}
                      >
                        Xóa
                      </Button>
                    </div>
                  </>
                )}
              </div>
            ))
          )}
          <div className="mt-2 flex gap-1.5">
            <Input
              value={newQmKw}
              onChange={(e) => setNewQmKw(e.target.value)}
              placeholder="Từ khóa (vd. chao)"
              className="w-40"
            />
            <Input
              value={newQmTitle}
              onChange={(e) => setNewQmTitle(e.target.value)}
              placeholder="Nội dung tin nhắn nhanh…"
            />
            <Button
              type="button"
              variant="default"
              disabled={qmBusy || !newQmKw.trim() || !newQmTitle.trim()}
              onClick={async () => {
                setQmBusy(true);
                try {
                  const normalizedKw = newQmKw.trim().replace(/^\/+/, "");
                  if (!normalizedKw) return;
                  await createQuickMessage({
                    keyword: normalizedKw,
                    title: newQmTitle.trim(),
                    media_json: null,
                  });
                  setNewQmKw("");
                  setNewQmTitle("");
                  showToast("Đã tạo tin nhắn nhanh", "success");
                } catch (err) {
                  showToast(`Không thể tạo tin nhắn nhanh: ${formatIpcError(err)}`, "error");
                } finally {
                  setQmBusy(false);
                }
              }}
            >
              Thêm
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
