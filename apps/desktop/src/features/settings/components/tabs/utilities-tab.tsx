import { useEffect, useState } from "react";
import {
  Copy,
  FileText,
  FolderOpen,
  Image as ImageIcon,
  Pencil,
  Plus,
  RefreshCw,
  Trash2,
} from "lucide-react";
import { formatIpcError, type ScreenshotShortcutInfo, getIpcClient } from "@/shared/api/ipc";
import { useBusinessStore, useSettingsStore, useUIStore } from "@/stores";
import type { AutoReplyRule, QuickMessageItem } from "@/shared/types/ipc.generated";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import { Input } from "@/shared/ui/input";
import { Label } from "@/shared/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/shared/ui/select";
import { Switch } from "@/shared/ui/switch";
import { Textarea } from "@/shared/ui/textarea";
import { cn } from "cn";
import { LogCleanupPanel } from "@/shared/components/log-cleanup-panel";
import { RowDivider, SectionHeading, SettingCard, SettingsSubView, SwitchRow } from "../primitives";
import type { SettingsTabProps } from "../types";
import { CaptureDelayControls } from "./utilities/capture-delay-controls";
import { StorageUsagePanel } from "./utilities/storage-usage-panel";
import { UserscriptsManagerPanel } from "./utilities/userscripts-manager-panel";

const MATCH_MODE_OPTIONS = [
  { value: "contains", label: "Chứa từ khóa" },
  { value: "exact", label: "Khớp chính xác" },
  { value: "prefix", label: "Bắt đầu bằng" },
];

const SCOPE_OPTIONS = [
  { value: "direct", label: "Tin nhắn riêng" },
  { value: "group", label: "Nhóm" },
  { value: "all", label: "Tất cả" },
];

function matchModeLabel(mode?: string): string {
  return MATCH_MODE_OPTIONS.find((o) => o.value === mode)?.label ?? "Chứa từ khóa";
}

function scopeLabel(scope?: string): string {
  return SCOPE_OPTIONS.find((o) => o.value === scope)?.label ?? "Tất cả";
}

export function UtilitiesTab({ settings, updateSettings }: SettingsTabProps) {
  const showToast = useUIStore((s) => s.showToast);
  const screenshotSilentSave = useUIStore((s) => s.screenshotSilentSave);
  const setScreenshotSilentSave = useUIStore((s) => s.setScreenshotSilentSave);
  const autoReplyRules = useSettingsStore((s) => s.autoreplyRules);
  const loadAutoreplyRules = useSettingsStore((s) => s.loadAutoreplyRules);
  const saveAutoreplyRules = useSettingsStore((s) => s.saveAutoreplyRules);
  const quickMessages = useBusinessStore((s) => s.quickMessages);

  const [activeSubView, setActiveSubView] = useState<
    "quick-message" | "auto-reply" | "new-profile" | null
  >(null);

  // Quick message form state
  const [editingQm, setEditingQm] = useState<QuickMessageItem | null>(null);
  const [qmKw, setQmKw] = useState("");
  const [qmTitle, setQmTitle] = useState("");
  const [qmBusy, setQmBusy] = useState(false);
  const [qmSyncing, setQmSyncing] = useState(false);

  // Local auto-reply form state
  const [editingRuleId, setEditingRuleId] = useState<string | null>(null);
  const [ruleKw, setRuleKw] = useState("");
  const [ruleReply, setRuleReply] = useState("");
  const [ruleMatchMode, setRuleMatchMode] = useState("contains");
  const [ruleScope, setRuleScope] = useState("direct");
  const [ruleBusy, setRuleBusy] = useState(false);

  // Multi-profile form state
  const [profileNameDraft, setProfileNameDraft] = useState("");

  // Diagnostics state
  const [lastDiagnosticPath, setLastDiagnosticPath] = useState<string | null>(null);
  const [exportingReport, setExportingReport] = useState(false);
  const [shortcutInfo, setShortcutInfo] = useState<ScreenshotShortcutInfo | null>(null);

  useEffect(() => {
    void loadAutoreplyRules();
  }, [loadAutoreplyRules]);

  useEffect(() => {
    void getIpcClient()
      .getScreenshotShortcutInfo()
      .then(setShortcutInfo)
      .catch(() => setShortcutInfo(null));
  }, []);

  const openCreateQuickMessage = () => {
    setEditingQm(null);
    setQmKw("");
    setQmTitle("");
    setActiveSubView("quick-message");
  };

  const openEditQuickMessage = (item: QuickMessageItem) => {
    setEditingQm(item);
    setQmKw(item.keyword);
    setQmTitle(item.title);
    setActiveSubView("quick-message");
  };

  const handleSyncQuickMessages = async () => {
    setQmSyncing(true);
    setQmBusy(true);
    try {
      await getIpcClient().syncQuickMessages(true);
      showToast("Đã đồng bộ tin nhắn nhanh với máy chủ", "success");
    } catch (err) {
      showToast(`Không thể đồng bộ tin nhắn nhanh: ${formatIpcError(err)}`, "error");
    } finally {
      setQmSyncing(false);
      setQmBusy(false);
    }
  };

  const handleSubmitQuickMessage = async (e: React.FormEvent) => {
    e.preventDefault();
    const normalizedKw = qmKw.trim().replace(/^\/+/, "");
    const title = qmTitle.trim();
    if (!normalizedKw || !title || qmBusy) return;
    setQmBusy(true);
    try {
      if (editingQm) {
        await getIpcClient().updateQuickMessage(editingQm.id, {
          keyword: normalizedKw,
          title,
          media: { mode: "preserve_existing" },
        });
        showToast("Đã cập nhật tin nhắn nhanh", "success");
      } else {
        await getIpcClient().createQuickMessage({
          keyword: normalizedKw,
          title,
          media_json: null,
        });
        showToast("Đã tạo tin nhắn nhanh", "success");
      }
      setActiveSubView(null);
      setEditingQm(null);
    } catch (err) {
      showToast(
        `${editingQm ? "Không thể cập nhật" : "Không thể tạo"} tin nhắn nhanh: ${formatIpcError(err)}`,
        "error",
      );
    } finally {
      setQmBusy(false);
    }
  };

  const openCreateAutoReply = () => {
    setEditingRuleId(null);
    setRuleKw("");
    setRuleReply("");
    setRuleMatchMode("contains");
    setRuleScope("direct");
    setActiveSubView("auto-reply");
  };

  const openEditAutoReply = (rule: AutoReplyRule) => {
    setEditingRuleId(rule.id);
    setRuleKw(rule.keyword);
    setRuleReply(rule.reply_text);
    setRuleMatchMode(rule.match_mode || "contains");
    setRuleScope(rule.scope || "direct");
    setActiveSubView("auto-reply");
  };

  const handleSubmitAutoReply = async (e: React.FormEvent) => {
    e.preventDefault();
    const keyword = ruleKw.trim();
    const replyText = ruleReply.trim();
    if (!keyword || !replyText || ruleBusy) return;
    setRuleBusy(true);
    try {
      let next: AutoReplyRule[];
      if (editingRuleId) {
        next = autoReplyRules.map((r) =>
          r.id === editingRuleId
            ? {
                ...r,
                keyword,
                reply_text: replyText,
                match_mode: ruleMatchMode,
                scope: ruleScope,
              }
            : r,
        );
      } else {
        next = [
          ...autoReplyRules,
          {
            id: `rule_${Date.now()}`,
            keyword,
            match_mode: ruleMatchMode,
            reply_text: replyText,
            enabled: true,
            scope: ruleScope,
          },
        ];
      }
      await saveAutoreplyRules(next);
      setActiveSubView(null);
      setEditingRuleId(null);
      showToast(
        editingRuleId ? "Đã cập nhật quy tắc tự động trả lời" : "Đã thêm quy tắc tự động trả lời",
        "success",
      );
    } finally {
      setRuleBusy(false);
    }
  };

  const normalizedQmKwValid = Boolean(qmKw.trim().replace(/^\/+/, ""));

  if (activeSubView === "quick-message") {
    return (
      <SettingsSubView
        title={editingQm ? "Sửa tin nhắn nhanh" : "Thêm tin nhắn nhanh"}
        description={
          <>
            Gõ <code className="rounded bg-muted px-1">/từ_khóa</code> trong khung chat để chèn
            nhanh nội dung này.
          </>
        }
        backLabel="Tiện ích"
        onBack={() => {
          setActiveSubView(null);
          setEditingQm(null);
        }}
      >
        <form onSubmit={(e) => void handleSubmitQuickMessage(e)} className="flex flex-col gap-3">
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="qm-keyword">Từ khóa</Label>
            <Input
              id="qm-keyword"
              autoFocus
              value={qmKw}
              onChange={(e) => setQmKw(e.target.value)}
              placeholder="vd. chao"
            />
          </div>
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="qm-title">Nội dung tin nhắn</Label>
            <Textarea
              id="qm-title"
              rows={4}
              value={qmTitle}
              onChange={(e) => setQmTitle(e.target.value)}
              placeholder="Nhập nội dung tin nhắn nhanh…"
            />
          </div>
          <div className="flex justify-end gap-2 pt-2">
            <Button
              type="button"
              variant="outline"
              disabled={qmBusy}
              onClick={() => {
                setActiveSubView(null);
                setEditingQm(null);
              }}
            >
              Hủy
            </Button>
            <Button type="submit" disabled={qmBusy || !normalizedQmKwValid || !qmTitle.trim()}>
              {editingQm ? "Lưu thay đổi" : "Tạo tin nhắn nhanh"}
            </Button>
          </div>
        </form>
      </SettingsSubView>
    );
  }

  if (activeSubView === "auto-reply") {
    return (
      <SettingsSubView
        title={editingRuleId ? "Sửa quy tắc tự động trả lời" : "Thêm quy tắc tự động trả lời"}
        description="Quy tắc chạy cục bộ khi AloLite đang mở và nhận tin nhắn khớp điều kiện."
        backLabel="Tiện ích"
        onBack={() => {
          setActiveSubView(null);
          setEditingRuleId(null);
        }}
      >
        <form onSubmit={(e) => void handleSubmitAutoReply(e)} className="flex flex-col gap-3">
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="autoreply-keyword">Từ khóa kích hoạt</Label>
            <Input
              id="autoreply-keyword"
              autoFocus
              value={ruleKw}
              onChange={(e) => setRuleKw(e.target.value)}
              placeholder="vd. /ping hoặc báo giá"
            />
          </div>
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="autoreply-reply">Nội dung trả lời</Label>
            <Textarea
              id="autoreply-reply"
              rows={4}
              value={ruleReply}
              onChange={(e) => setRuleReply(e.target.value)}
              placeholder="Nhập nội dung sẽ tự động gửi lại…"
            />
          </div>
          <div className="grid grid-cols-2 gap-3">
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="autoreply-match-mode">Cách khớp</Label>
              <Select
                value={ruleMatchMode}
                items={MATCH_MODE_OPTIONS}
                onValueChange={(v) => v && setRuleMatchMode(v)}
              >
                <SelectTrigger id="autoreply-match-mode" className="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {MATCH_MODE_OPTIONS.map((opt) => (
                    <SelectItem key={opt.value} value={opt.value}>
                      {opt.label}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="autoreply-scope">Phạm vi áp dụng</Label>
              <Select
                value={ruleScope}
                items={SCOPE_OPTIONS}
                onValueChange={(v) => v && setRuleScope(v)}
              >
                <SelectTrigger id="autoreply-scope" className="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {SCOPE_OPTIONS.map((opt) => (
                    <SelectItem key={opt.value} value={opt.value}>
                      {opt.label}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
          </div>
          <div className="flex justify-end gap-2 pt-2">
            <Button
              type="button"
              variant="outline"
              disabled={ruleBusy}
              onClick={() => {
                setActiveSubView(null);
                setEditingRuleId(null);
              }}
            >
              Hủy
            </Button>
            <Button type="submit" disabled={ruleBusy || !ruleKw.trim() || !ruleReply.trim()}>
              {editingRuleId ? "Lưu thay đổi" : "Thêm quy tắc"}
            </Button>
          </div>
        </form>
      </SettingsSubView>
    );
  }

  if (activeSubView === "new-profile") {
    return (
      <SettingsSubView
        title="Mở Profile mới"
        description="Nhập tên hồ sơ để mở cửa sổ AloLite tách biệt dữ liệu đăng nhập."
        backLabel="Tiện ích"
        onBack={() => setActiveSubView(null)}
      >
        <form
          onSubmit={(e) => {
            e.preventDefault();
            const trimmed = profileNameDraft.trim();
            if (!trimmed) return;
            updateSettings({ multi_profile_name: trimmed });
            setActiveSubView(null);
            void getIpcClient().spawnMultiProfile(trimmed);
          }}
          className="flex flex-col gap-3"
        >
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="multi-profile-name">Tên profile</Label>
            <Input
              id="multi-profile-name"
              autoFocus
              value={profileNameDraft}
              onChange={(e) => setProfileNameDraft(e.target.value)}
              placeholder="vd. acc2"
            />
          </div>
          <div className="flex justify-end gap-2 pt-2">
            <Button type="button" variant="outline" onClick={() => setActiveSubView(null)}>
              Hủy
            </Button>
            <Button type="submit" disabled={!profileNameDraft.trim()}>
              Mở cửa sổ
            </Button>
          </div>
        </form>
      </SettingsSubView>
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

      <SectionHeading
        description="Gõ /từ_khóa trong khung soạn tin nhắn để chèn nhanh."
        action={
          <div className="flex items-center gap-1.5">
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
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={qmBusy}
              onClick={openCreateQuickMessage}
            >
              <Plus className="h-3.5 w-3.5" aria-hidden="true" />
              Thêm
            </Button>
          </div>
        }
      >
        Tin nhắn nhanh
      </SectionHeading>
      <SettingCard>
        {quickMessages.length === 0 ? (
          <div className="px-4 py-4 text-xs text-muted-foreground">
            Chưa có tin nhắn nhanh nào. Bấm Thêm để tạo mới hoặc Đồng bộ để tải từ máy chủ.
          </div>
        ) : (
          <div className="divide-y divide-border">
            {quickMessages.map((item) => (
              <div key={item.id} className="flex items-center justify-between gap-3 px-4 py-2.5">
                <div className="flex min-w-0 flex-1 items-baseline gap-2 text-sm">
                  <code className="shrink-0 rounded bg-muted px-1.5 py-0.5 text-xs text-foreground">
                    /{item.keyword}
                  </code>
                  {item.media_json ? (
                    <Badge variant="secondary" className="shrink-0 gap-1 px-1.5 py-0 text-[10px]">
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
                    onClick={() => openEditQuickMessage(item)}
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
                        await getIpcClient().deleteQuickMessages([item.id]);
                        showToast("Đã xóa tin nhắn nhanh", "success");
                      } catch (err) {
                        showToast(`Không thể xóa tin nhắn nhanh: ${formatIpcError(err)}`, "error");
                      } finally {
                        setQmBusy(false);
                      }
                    }}
                  >
                    <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                  </Button>
                </div>
              </div>
            ))}
          </div>
        )}
      </SettingCard>

      <SectionHeading
        description="Tự động phản hồi tin nhắn đến khi khớp từ khóa (chạy cục bộ trên máy)."
        action={
          <Button type="button" variant="outline" size="sm" onClick={openCreateAutoReply}>
            <Plus className="h-3.5 w-3.5" aria-hidden="true" />
            Thêm
          </Button>
        }
      >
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
                <div className="flex min-w-0 flex-1 items-center gap-2.5">
                  <Switch
                    checked={rule.enabled}
                    aria-label={`Bật hoặc tắt quy tắc ${rule.keyword}`}
                    onCheckedChange={(checked) => {
                      const next = autoReplyRules.map((r) =>
                        r.id === rule.id ? { ...r, enabled: checked } : r,
                      );
                      void saveAutoreplyRules(next);
                    }}
                  />
                  <div className={cn("min-w-0 flex-1", !rule.enabled && "opacity-55")}>
                    <div className="flex items-baseline gap-2 text-sm">
                      <code className="shrink-0 rounded bg-muted px-1.5 py-0.5 text-xs text-foreground">
                        {rule.keyword}
                      </code>
                      <span className="truncate text-foreground">{rule.reply_text}</span>
                    </div>
                    <div className="mt-0.5 text-[11px] text-muted-foreground">
                      {matchModeLabel(rule.match_mode)} · {scopeLabel(rule.scope)}
                    </div>
                  </div>
                </div>
                <div className="flex shrink-0 items-center gap-0.5">
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    aria-label={`Sửa quy tắc tự động trả lời ${rule.keyword}`}
                    onClick={() => openEditAutoReply(rule)}
                  >
                    <Pencil className="h-3.5 w-3.5 text-muted-foreground" aria-hidden="true" />
                  </Button>
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    aria-label={`Xóa quy tắc tự động trả lời ${rule.keyword}`}
                    className="text-muted-foreground hover:text-destructive"
                    onClick={async () => {
                      const next = autoReplyRules.filter((r) => r.id !== rule.id);
                      await saveAutoreplyRules(next);
                    }}
                  >
                    <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                  </Button>
                </div>
              </div>
            ))}
          </div>
        )}
      </SettingCard>

      <SectionHeading
        description="Mở thêm cửa sổ AloLite độc lập với hồ sơ dữ liệu riêng."
        action={
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => {
              setProfileNameDraft(settings.multi_profile_name);
              setActiveSubView("new-profile");
            }}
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

      <SectionHeading>Chụp ảnh màn hình</SectionHeading>
      <SettingCard>
        <SwitchRow
          label="Lưu thẳng vào máy khi bấm phím tắt chụp (Ctrl+Alt+S)"
          desc="Lưu ảnh trực tiếp vào thư mục Pictures/AloLite và không tự bật cửa sổ AloLite lên. Hỗ trợ thêm cờ dòng lệnh --screenshot-save."
          checked={screenshotSilentSave}
          onChange={setScreenshotSilentSave}
        />
        <RowDivider />
        <CaptureDelayControls />
        {shortcutInfo?.is_wayland && !shortcutInfo.global_shortcut_active ? (
          <>
            <RowDivider />
            <div className="flex flex-col gap-2 px-4 py-3">
              <p className="text-xs leading-relaxed text-muted-foreground">
                Phiên Wayland{shortcutInfo.compositor ? ` (${shortcutInfo.compositor})` : ""} chặn
                ứng dụng chạy ngầm hoặc không focus bắt phím tắt toàn cục{" "}
                <code className="rounded bg-muted px-1">Ctrl+Alt+S</code>. Để chụp khi chạy ngầm,
                hãy gán phím tắt trong cấu hình compositor trỏ tới lệnh sau:
              </p>
              <div className="flex items-center justify-between gap-2 rounded-md border border-border/60 bg-muted/40 px-2.5 py-1.5">
                <code className="truncate text-xs text-foreground">
                  {shortcutInfo.compositor === "niri"
                    ? `Ctrl+Alt+S { spawn "${shortcutInfo.cli_command.replace(" --screenshot", "")}" "--screenshot"; }`
                    : shortcutInfo.cli_command}
                </code>
                <Button
                  type="button"
                  variant="ghost"
                  size="xs"
                  onClick={() => {
                    const snippet =
                      shortcutInfo.compositor === "niri"
                        ? `Ctrl+Alt+S { spawn "${shortcutInfo.cli_command.replace(" --screenshot", "")}" "--screenshot"; }`
                        : shortcutInfo.cli_command;
                    void navigator.clipboard.writeText(snippet).then(
                      () => showToast("Đã sao chép lệnh phím tắt.", "success"),
                      () => showToast("Không thể sao chép vào bộ nhớ tạm.", "error"),
                    );
                  }}
                >
                  <Copy className="mr-1 size-3.5" aria-hidden="true" />
                  Sao chép
                </Button>
              </div>
            </div>
          </>
        ) : null}
      </SettingCard>

      <StorageUsagePanel />

      <UserscriptsManagerPanel />

      <SectionHeading>Chẩn đoán &amp; Báo lỗi</SectionHeading>
      <SettingCard>
        <div className="flex flex-col gap-3 px-4 py-3">
          <p className="text-xs leading-relaxed text-muted-foreground">
            Xuất tệp báo cáo từ thư mục <code className="rounded bg-muted px-1">logs/</code> (nhật
            ký ứng dụng và crash theo phiên) đã ẩn token/cookie, tuyệt đối không kèm{" "}
            <code className="rounded bg-muted px-1">session.json</code> hay lịch sử trò chuyện.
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
                  const p = await getIpcClient().exportDiagnosticReport();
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
                void getIpcClient()
                  .openDiagnosticsDir()
                  .catch((err) =>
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
          <div className="border-t border-border pt-3">
            <LogCleanupPanel />
          </div>
        </div>
      </SettingCard>
    </>
  );
}
