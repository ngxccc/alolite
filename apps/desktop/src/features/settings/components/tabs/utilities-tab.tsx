import { useEffect, useState } from "react";
import {
  Check,
  FileText,
  FolderOpen,
  Image as ImageIcon,
  Pencil,
  Plus,
  RefreshCw,
  Trash2,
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
import { cn } from "cn";
import { RowDivider, SectionHeading, SettingCard, SwitchRow } from "../primitives";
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
  const [qmSyncing, setQmSyncing] = useState(false);
  const [newRuleKw, setNewRuleKw] = useState("");
  const [newRuleReply, setNewRuleReply] = useState("");
  const [lastDiagnosticPath, setLastDiagnosticPath] = useState<string | null>(null);
  const [exportingReport, setExportingReport] = useState(false);

  useEffect(() => {
    void loadAutoreplyRules();
  }, [loadAutoreplyRules]);

  const handleSyncQuickMessages = async () => {
    setQmSyncing(true);
    setQmBusy(true);
    try {
      await syncQuickMessages(true);
      showToast("Đã đồng bộ tin nhắn nhanh với máy chủ", "success");
    } catch (err) {
      showToast(`Không thể đồng bộ tin nhắn nhanh: ${formatIpcError(err)}`, "error");
    } finally {
      setQmSyncing(false);
      setQmBusy(false);
    }
  };

  const handleCreateQuickMessage = async (e: React.FormEvent) => {
    e.preventDefault();
    const normalizedKw = newQmKw.trim().replace(/^\/+/, "");
    const title = newQmTitle.trim();
    if (!normalizedKw || !title || qmBusy) return;
    setQmBusy(true);
    try {
      await createQuickMessage({
        keyword: normalizedKw,
        title,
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
  };

  const handleSaveQuickMessageEdit = async (e: React.FormEvent, itemId: number) => {
    e.preventDefault();
    const normalizedKw = editingQmKw.trim().replace(/^\/+/, "");
    const title = editingQmTitle.trim();
    if (!normalizedKw || !title || qmBusy) return;
    setQmBusy(true);
    try {
      await updateQuickMessage(itemId, {
        keyword: normalizedKw,
        title,
        media: { mode: "preserve_existing" },
      });
      setEditingQmId(null);
      showToast("Đã cập nhật tin nhắn nhanh", "success");
    } catch (err) {
      showToast(`Không thể cập nhật tin nhắn nhanh: ${formatIpcError(err)}`, "error");
    } finally {
      setQmBusy(false);
    }
  };

  const handleAddAutoReplyRule = async (e: React.FormEvent) => {
    e.preventDefault();
    const keyword = newRuleKw.trim();
    const replyText = newRuleReply.trim();
    if (!keyword || !replyText) return;
    const next: AutoReplyRule[] = [
      ...autoReplyRules,
      {
        id: `rule_${Date.now()}`,
        keyword,
        match_mode: "contains",
        reply_text: replyText,
        enabled: true,
        scope: "direct",
      },
    ];
    setNewRuleKw("");
    setNewRuleReply("");
    await saveAutoreplyRules(next);
  };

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

      <SectionHeading
        description="Gõ /từ_khóa trong khung soạn tin nhắn để chèn nhanh."
        action={
          <Button
            type="button"
            variant="ghost"
            size="sm"
            disabled={qmBusy}
            onClick={() => void handleSyncQuickMessages()}
          >
            <RefreshCw
              className={cn("h-3.5 w-3.5", qmSyncing && "animate-spin")}
              aria-hidden="true"
            />
            {qmSyncing ? "Đang đồng bộ…" : "Đồng bộ"}
          </Button>
        }
      >
        Tin nhắn nhanh
      </SectionHeading>
      <SettingCard>
        {quickMessages.length === 0 ? (
          <div className="px-4 py-4 text-xs text-muted-foreground">
            Chưa có tin nhắn nhanh nào. Thêm từ khóa bên dưới hoặc bấm Đồng bộ để tải từ máy chủ.
          </div>
        ) : (
          <div className="divide-y divide-border">
            {quickMessages.map((item) => (
              <div key={item.id} className="px-4 py-2.5">
                {editingQmId === item.id ? (
                  <form
                    className="flex items-center gap-2"
                    onSubmit={(e) => void handleSaveQuickMessageEdit(e, item.id)}
                    onKeyDown={(e) => {
                      if (e.key === "Escape") {
                        e.stopPropagation();
                        setEditingQmId(null);
                      }
                    }}
                  >
                    <Input
                      autoFocus
                      value={editingQmKw}
                      onChange={(e) => setEditingQmKw(e.target.value)}
                      placeholder="Từ khóa"
                      aria-label="Từ khóa tin nhắn nhanh"
                      className="w-32 shrink-0"
                    />
                    <Input
                      value={editingQmTitle}
                      onChange={(e) => setEditingQmTitle(e.target.value)}
                      placeholder="Nội dung tin nhắn nhanh…"
                      aria-label="Nội dung tin nhắn nhanh"
                    />
                    <Button
                      type="submit"
                      variant="default"
                      size="icon"
                      disabled={
                        qmBusy || !editingQmKw.trim().replace(/^\/+/, "") || !editingQmTitle.trim()
                      }
                      aria-label="Lưu tin nhắn nhanh"
                    >
                      <Check className="h-3.5 w-3.5" aria-hidden="true" />
                    </Button>
                    <Button
                      type="button"
                      variant="ghost"
                      size="icon"
                      aria-label="Hủy sửa tin nhắn nhanh"
                      onClick={() => setEditingQmId(null)}
                    >
                      <X className="h-3.5 w-3.5" aria-hidden="true" />
                    </Button>
                  </form>
                ) : (
                  <div className="flex items-center justify-between gap-3">
                    <div className="flex min-w-0 flex-1 items-baseline gap-2 text-sm">
                      <code className="shrink-0 rounded bg-muted px-1.5 py-0.5 font-mono text-xs text-foreground">
                        /{item.keyword}
                      </code>
                      {item.media_json ? (
                        <Badge
                          variant="secondary"
                          className="shrink-0 gap-1 px-1.5 py-0 text-[10px]"
                        >
                          <ImageIcon className="h-2.5 w-2.5" aria-hidden="true" />
                          Ảnh
                        </Badge>
                      ) : null}
                      <span className="truncate text-foreground">{item.title}</span>
                    </div>
                    <div className="flex shrink-0 items-center gap-0.5">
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
                        <Pencil className="h-3.5 w-3.5 text-muted-foreground" aria-hidden="true" />
                      </Button>
                      <Button
                        type="button"
                        variant="ghost"
                        size="icon-sm"
                        disabled={qmBusy}
                        aria-label={`Xóa tin nhắn nhanh ${item.keyword}`}
                        className="text-muted-foreground hover:text-destructive"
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
                        <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                      </Button>
                    </div>
                  </div>
                )}
              </div>
            ))}
          </div>
        )}
        <form
          onSubmit={(e) => void handleCreateQuickMessage(e)}
          className="flex items-center gap-2 border-t border-border bg-muted/25 px-4 py-2.5"
        >
          <Input
            value={newQmKw}
            onChange={(e) => setNewQmKw(e.target.value)}
            placeholder="Từ khóa (vd. chao)"
            aria-label="Từ khóa tin nhắn nhanh mới"
            className="w-36 shrink-0"
          />
          <Input
            value={newQmTitle}
            onChange={(e) => setNewQmTitle(e.target.value)}
            placeholder="Nội dung tin nhắn nhanh…"
            aria-label="Nội dung tin nhắn nhanh mới"
          />
          <Button
            type="submit"
            variant="default"
            disabled={qmBusy || !newQmKw.trim().replace(/^\/+/, "") || !newQmTitle.trim()}
          >
            <Plus className="h-3.5 w-3.5" aria-hidden="true" />
            Thêm
          </Button>
        </form>
      </SettingCard>

      <SectionHeading description="Tự động phản hồi tin nhắn trực tiếp khi khớp từ khóa (chạy cục bộ trên máy).">
        Tự động trả lời
      </SectionHeading>
      <SettingCard>
        {autoReplyRules.length === 0 ? (
          <div className="px-4 py-4 text-xs text-muted-foreground">
            Chưa có quy tắc tự động trả lời nào.
          </div>
        ) : (
          <div className="divide-y divide-border">
            {autoReplyRules.map((rule) => (
              <div key={rule.id} className="flex items-center justify-between gap-3 px-4 py-2.5">
                <div className="flex min-w-0 flex-1 items-baseline gap-2 text-sm">
                  <code className="shrink-0 rounded bg-muted px-1.5 py-0.5 font-mono text-xs text-foreground">
                    {rule.keyword}
                  </code>
                  <span className="truncate text-foreground">{rule.reply_text}</span>
                </div>
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  aria-label={`Xóa quy tắc tự động trả lời ${rule.keyword}`}
                  className="shrink-0 text-muted-foreground hover:text-destructive"
                  onClick={async () => {
                    const next = autoReplyRules.filter((r) => r.id !== rule.id);
                    await saveAutoreplyRules(next);
                  }}
                >
                  <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                </Button>
              </div>
            ))}
          </div>
        )}
        <form
          onSubmit={(e) => void handleAddAutoReplyRule(e)}
          className="flex items-center gap-2 border-t border-border bg-muted/25 px-4 py-2.5"
        >
          <Input
            value={newRuleKw}
            onChange={(e) => setNewRuleKw(e.target.value)}
            placeholder="Từ khóa (vd. /ping)"
            aria-label="Từ khóa tự động trả lời"
            className="w-36 shrink-0"
          />
          <Input
            value={newRuleReply}
            onChange={(e) => setNewRuleReply(e.target.value)}
            placeholder="Nội dung trả lời…"
            aria-label="Nội dung tự động trả lời"
          />
          <Button
            type="submit"
            variant="default"
            disabled={!newRuleKw.trim() || !newRuleReply.trim()}
          >
            <Plus className="h-3.5 w-3.5" aria-hidden="true" />
            Thêm
          </Button>
        </form>
      </SettingCard>

      <SectionHeading description="Mở thêm cửa sổ AloLite độc lập với hồ sơ dữ liệu riêng.">
        Đa phiên bản
      </SectionHeading>
      <SettingCard>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            if (!settings.multi_profile_name.trim()) return;
            void spawnMultiProfile(settings.multi_profile_name);
          }}
          className="flex items-center gap-2 px-4 py-3"
        >
          <Input
            value={settings.multi_profile_name}
            onChange={(e) => updateSettings({ multi_profile_name: e.target.value })}
            placeholder="Tên profile phụ (vd. acc2)"
            aria-label="Tên profile phụ"
          />
          <Button type="submit" variant="outline" disabled={!settings.multi_profile_name.trim()}>
            Mở Profile mới
          </Button>
        </form>
      </SettingCard>

      <SectionHeading>Chẩn đoán &amp; Báo lỗi</SectionHeading>
      <SettingCard>
        <div className="flex flex-col gap-3 px-4 py-3">
          <p className="text-xs leading-relaxed text-muted-foreground">
            Xuất tệp báo cáo chỉ gồm nhật ký{" "}
            <code className="rounded bg-muted px-1">alolite.log</code> và{" "}
            <code className="rounded bg-muted px-1">crash.log</code> đã ẩn token/cookie, tuyệt đối
            không kèm <code className="rounded bg-muted px-1">session.json</code> hay lịch sử trò
            chuyện.
          </p>
          <div className="flex flex-wrap gap-2">
            <Button
              type="button"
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
                  showToast(`Không thể xuất báo cáo: ${formatIpcError(err)}`, "error");
                } finally {
                  setExportingReport(false);
                }
              }}
            >
              <FileText className="h-3.5 w-3.5" aria-hidden="true" />
              {exportingReport ? "Đang xuất…" : "Xuất báo cáo chẩn đoán"}
            </Button>
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => {
                void openDiagnosticsDir().catch((err) =>
                  showToast(`Không thể mở thư mục báo cáo: ${formatIpcError(err)}`, "error"),
                );
              }}
            >
              <FolderOpen className="h-3.5 w-3.5" aria-hidden="true" />
              Mở thư mục báo cáo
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
