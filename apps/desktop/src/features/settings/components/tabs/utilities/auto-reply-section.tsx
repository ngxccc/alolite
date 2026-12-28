import { useState } from "react";
import { Pencil, Plus, Trash2 } from "lucide-react";
import type { AutoReplyRule } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { Input } from "@/shared/ui/input";
import { Label } from "@/shared/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/shared/ui/select";
import { Switch } from "@/shared/ui/switch";
import { Textarea } from "@/shared/ui/textarea";
import { cn } from "cn";
import { useSettingsStore, useUIStore } from "@/stores";
import { SectionHeading, SettingCard, SettingsSubView } from "../../primitives";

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

export function AutoReplyFormView({
  editingRule,
  onDone,
}: {
  editingRule: AutoReplyRule | null;
  onDone: () => void;
}) {
  const showToast = useUIStore((s) => s.showToast);
  const autoReplyRules = useSettingsStore((s) => s.autoreplyRules);
  const saveAutoreplyRules = useSettingsStore((s) => s.saveAutoreplyRules);
  const [ruleKw, setRuleKw] = useState(editingRule?.keyword ?? "");
  const [ruleReply, setRuleReply] = useState(editingRule?.reply_text ?? "");
  const [ruleMatchMode, setRuleMatchMode] = useState(editingRule?.match_mode || "contains");
  const [ruleScope, setRuleScope] = useState(editingRule?.scope || "direct");
  const [ruleBusy, setRuleBusy] = useState(false);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const keyword = ruleKw.trim();
    const replyText = ruleReply.trim();
    if (!keyword || !replyText || ruleBusy) return;
    setRuleBusy(true);
    try {
      const next: AutoReplyRule[] = editingRule
        ? autoReplyRules.map((r) =>
            r.id === editingRule.id
              ? {
                  ...r,
                  keyword,
                  reply_text: replyText,
                  match_mode: ruleMatchMode,
                  scope: ruleScope,
                }
              : r,
          )
        : [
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
      await saveAutoreplyRules(next);
      onDone();
      showToast(
        editingRule ? "Đã cập nhật quy tắc tự động trả lời" : "Đã thêm quy tắc tự động trả lời",
        "success",
      );
    } finally {
      setRuleBusy(false);
    }
  };

  return (
    <SettingsSubView
      title={editingRule ? "Sửa quy tắc tự động trả lời" : "Thêm quy tắc tự động trả lời"}
      description="Quy tắc chạy cục bộ khi AloLite đang mở và nhận tin nhắn khớp điều kiện."
      backLabel="Tiện ích"
      onBack={onDone}
    >
      <form onSubmit={(e) => void handleSubmit(e)} className="flex flex-col gap-3">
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
          <Button type="button" variant="outline" disabled={ruleBusy} onClick={onDone}>
            Hủy
          </Button>
          <Button type="submit" disabled={ruleBusy || !ruleKw.trim() || !ruleReply.trim()}>
            {editingRule ? "Lưu thay đổi" : "Thêm quy tắc"}
          </Button>
        </div>
      </form>
    </SettingsSubView>
  );
}

export function AutoReplySection({
  onOpenCreate,
  onOpenEdit,
}: {
  onOpenCreate: () => void;
  onOpenEdit: (rule: AutoReplyRule) => void;
}) {
  const autoReplyRules = useSettingsStore((s) => s.autoreplyRules);
  const saveAutoreplyRules = useSettingsStore((s) => s.saveAutoreplyRules);

  return (
    <>
      <SectionHeading
        description="Tự động phản hồi tin nhắn đến khi khớp từ khóa (chạy cục bộ trên máy)."
        action={
          <Button type="button" variant="outline" size="sm" onClick={onOpenCreate}>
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
                    onClick={() => onOpenEdit(rule)}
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
    </>
  );
}
