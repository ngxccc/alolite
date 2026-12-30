import { useState } from "react";
import { Pencil, Plus, Trash2 } from "lucide-react";
import { formatIpcError, getIpcClient } from "@/shared/api/ipc";
import { Button } from "@/shared/ui/button";
import { Label } from "@/shared/ui/label";
import { Switch } from "@/shared/ui/switch";
import { Textarea } from "@/shared/ui/textarea";
import { useUIStore } from "@/stores";
import { cn } from "cn";
import type { ServerAutoReplyRule } from "@/shared/types/ipc.generated";
import { SectionHeading, SettingCard, SettingsSubView } from "../../primitives";

interface ServerAutoReplySubViewProps {
  editingRule: ServerAutoReplyRule | null;
  busy: boolean;
  setBusy: (busy: boolean) => void;
  onBack: () => void;
}

export function ServerAutoReplySubView({
  editingRule,
  busy,
  setBusy,
  onBack,
}: ServerAutoReplySubViewProps) {
  const showToast = useUIStore((s) => s.showToast);
  const [content, setContent] = useState(editingRule?.content ?? "");

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = content.trim();
    if (!trimmed || busy) return;
    setBusy(true);
    try {
      if (editingRule) {
        await getIpcClient().updateServerAutoReplyRule(editingRule.id, {
          enable: editingRule.enable,
          content: trimmed,
          start_time: editingRule.start_time,
          end_time: editingRule.end_time,
          recurrence: editingRule.recurrence,
          scope: editingRule.scope,
          uids: editingRule.uids,
        });
        showToast("Đã cập nhật quy tắc trả lời tự động", "success");
      } else {
        await getIpcClient().createServerAutoReplyRule({
          enable: true,
          content: trimmed,
          start_time: 0,
          end_time: 0,
          recurrence: [],
          scope: "everyone",
          uids: [],
        });
        showToast("Đã tạo quy tắc trả lời tự động", "success");
      }
      onBack();
    } catch (err) {
      showToast(
        `${editingRule ? "Không thể cập nhật" : "Không thể tạo"} quy tắc: ${formatIpcError(err)}`,
        "error",
      );
    } finally {
      setBusy(false);
    }
  };

  return (
    <SettingsSubView
      title={editingRule ? "Sửa quy tắc trả lời tự động" : "Thêm quy tắc trả lời tự động"}
      description="Tin nhắn sẽ được máy chủ Zalo Business tự động gửi lại cho khách hàng."
      backLabel="zBusiness"
      onBack={onBack}
    >
      <form onSubmit={(e) => void handleSubmit(e)} className="flex flex-col gap-3">
        <div className="flex flex-col gap-1.5">
          <Label htmlFor="biz-autoreply-content">Nội dung trả lời</Label>
          <Textarea
            id="biz-autoreply-content"
            autoFocus
            rows={4}
            value={content}
            onChange={(e) => setContent(e.target.value)}
            placeholder="Nhập nội dung trả lời tự động…"
          />
        </div>
        <div className="flex justify-end gap-2 pt-2">
          <Button type="button" variant="outline" disabled={busy} onClick={onBack}>
            Hủy
          </Button>
          <Button type="submit" disabled={busy || !content.trim()}>
            {editingRule ? "Lưu thay đổi" : "Thêm quy tắc"}
          </Button>
        </div>
      </form>
    </SettingsSubView>
  );
}

interface ServerAutoReplySectionProps {
  rules: readonly ServerAutoReplyRule[];
  busy: boolean;
  setBusy: (busy: boolean) => void;
  onOpenCreate: () => void;
  onOpenEdit: (rule: ServerAutoReplyRule) => void;
}

export function ServerAutoReplySection({
  rules,
  busy,
  setBusy,
  onOpenCreate,
  onOpenEdit,
}: ServerAutoReplySectionProps) {
  const showToast = useUIStore((s) => s.showToast);

  return (
    <>
      <SectionHeading
        description="Quy tắc tự động trả lời lưu trên máy chủ Zalo Business."
        action={
          <Button type="button" variant="outline" size="sm" disabled={busy} onClick={onOpenCreate}>
            <Plus className="h-3.5 w-3.5" aria-hidden="true" />
            Thêm
          </Button>
        }
      >
        Trả lời tự động máy chủ
      </SectionHeading>
      <SettingCard>
        {rules.length === 0 ? (
          <div className="px-4 py-4 text-xs text-muted-foreground">
            Chưa có tin nhắn trả lời tự động nào trên máy chủ.
          </div>
        ) : (
          <div className="divide-y divide-border">
            {rules.map((rule) => (
              <div key={rule.id} className="flex items-center justify-between gap-3 px-4 py-2.5">
                <div className="flex min-w-0 flex-1 items-center gap-2.5">
                  <Switch
                    checked={rule.enable}
                    disabled={busy}
                    aria-label={`Bật hoặc tắt quy tắc trả lời tự động ${rule.id}`}
                    onCheckedChange={async (checked) => {
                      setBusy(true);
                      try {
                        await getIpcClient().updateServerAutoReplyRule(rule.id, {
                          enable: checked,
                          content: rule.content,
                          start_time: rule.start_time,
                          end_time: rule.end_time,
                          recurrence: rule.recurrence,
                          scope: rule.scope,
                          uids: rule.uids,
                        });
                      } catch (err) {
                        showToast(`Không thể cập nhật quy tắc: ${formatIpcError(err)}`, "error");
                      } finally {
                        setBusy(false);
                      }
                    }}
                  />
                  <span
                    className={cn("truncate text-sm text-foreground", !rule.enable && "opacity-55")}
                  >
                    {rule.content}
                  </span>
                </div>
                <div className="flex shrink-0 items-center gap-0.5">
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    disabled={busy}
                    aria-label={`Sửa quy tắc trả lời tự động ${rule.id}`}
                    onClick={() => onOpenEdit(rule)}
                  >
                    <Pencil className="h-3.5 w-3.5 text-muted-foreground" aria-hidden="true" />
                  </Button>
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    disabled={busy}
                    aria-label={`Xóa quy tắc trả lời tự động ${rule.id}`}
                    className="text-muted-foreground hover:text-destructive"
                    onClick={async () => {
                      setBusy(true);
                      try {
                        await getIpcClient().deleteServerAutoReplyRule(rule.id);
                        showToast("Đã xóa quy tắc trả lời tự động", "success");
                      } catch (err) {
                        showToast(`Không thể xóa quy tắc: ${formatIpcError(err)}`, "error");
                      } finally {
                        setBusy(false);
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
    </>
  );
}
