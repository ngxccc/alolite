import { useEffect, useState } from "react";
import { Check, ChevronLeft, Lock, LogOut, Trash2 } from "lucide-react";
import { formatIpcError, getIpcClient } from "@/shared/api/ipc";
import type { GroupMemberRole } from "@/shared/domain/threads";
import type { GroupSettings, Thread } from "@/shared/types/ipc.generated";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/shared/ui/alert-dialog";
import { Button } from "@/shared/ui/button";
import { Switch } from "@/shared/ui/switch";
import { cn } from "cn";
import { useUIStore } from "@/stores";
import { GroupNameEditorSection } from "./group-name-editor-section";

const DEFAULT_GROUP_SETTINGS: GroupSettings = {
  block_name: false,
  set_topic_only: false,
  lock_create_post: false,
  lock_create_poll: false,
  lock_send_msg: false,
  join_appr: false,
  sign_admin_msg: true,
  enable_msg_history: true,
  lock_view_member: false,
};

interface GroupManagePanelProps {
  thread: Thread;
  myRole: GroupMemberRole;
  onBack: () => void;
}

export function GroupManagePanel({ thread, myRole, onBack }: GroupManagePanelProps) {
  const showToast = useUIStore((s) => s.showToast);
  const isLeader = myRole === "owner" || myRole === "admin";
  const isOwner = myRole === "owner";

  const [settings, setSettings] = useState<GroupSettings>(
    () => thread.presentation.group_settings ?? DEFAULT_GROUP_SETTINGS,
  );
  const [savingKey, setSavingKey] = useState<string | null>(null);
  const [leaveConfirmOpen, setLeaveConfirmOpen] = useState(false);
  const [disperseConfirmOpen, setDisperseConfirmOpen] = useState(false);

  useEffect(() => {
    if (thread.presentation.group_settings) {
      setSettings(thread.presentation.group_settings);
    }
  }, [thread.presentation.group_settings]);

  const applySettingPatch = async (key: keyof GroupSettings, nextVal: boolean) => {
    if (!isLeader || savingKey) return;
    const prev = settings;
    const next: GroupSettings = { ...settings, [key]: nextVal };
    setSettings(next);
    setSavingKey(key);
    try {
      await getIpcClient().updateGroupSettings(thread.id, next);
    } catch (err) {
      setSettings(prev);
      showToast(formatIpcError(err), "error");
    } finally {
      setSavingKey(null);
    }
  };

  const permissionItems: {
    key: keyof GroupSettings;
    label: string;
    allowed: boolean;
  }[] = [
    {
      key: "block_name",
      label: "Thay đổi tên & ảnh đại diện của nhóm",
      allowed: !settings.block_name,
    },
    {
      key: "set_topic_only",
      label: "Ghim tin nhắn, ghi chú, bình chọn lên đầu hội thoại",
      allowed: !settings.set_topic_only,
    },
    {
      key: "lock_create_post",
      label: "Tạo mới ghi chú, nhắc hẹn",
      allowed: !settings.lock_create_post,
    },
    {
      key: "lock_create_poll",
      label: "Tạo mới bình chọn",
      allowed: !settings.lock_create_poll,
    },
    {
      key: "lock_send_msg",
      label: "Gửi tin nhắn",
      allowed: !settings.lock_send_msg,
    },
  ];

  const handleLeave = async () => {
    setLeaveConfirmOpen(false);
    try {
      await getIpcClient().leaveGroup(thread.id, false);
      showToast("Đã rời nhóm", "success");
    } catch (err) {
      showToast(formatIpcError(err), "error");
    }
  };

  const handleDisperse = async () => {
    setDisperseConfirmOpen(false);
    try {
      await getIpcClient().disperseGroup(thread.id);
      showToast("Đã giải tán nhóm", "success");
    } catch (err) {
      showToast(formatIpcError(err), "error");
    }
  };

  return (
    <aside
      aria-label="Quản lý nhóm"
      className="fixed inset-y-0 right-0 z-40 flex h-full w-75 shrink-0 flex-col border-l border-border bg-background/95 text-foreground shadow-xl backdrop-blur-xs lg:static lg:bg-muted/20 lg:shadow-none"
    >
      <div className="relative flex h-16 shrink-0 items-center justify-center border-b border-border px-4">
        <Button
          type="button"
          variant="ghost"
          size="icon-sm"
          aria-label="Quay lại thông tin nhóm"
          onClick={onBack}
          className="absolute left-3 h-7 w-7 text-muted-foreground hover:bg-accent hover:text-foreground"
        >
          <ChevronLeft className="h-4.5 w-4.5" aria-hidden="true" />
        </Button>
        <span className="text-sm font-semibold text-foreground">Quản lý nhóm</span>
      </div>

      <div className="flex-1 overflow-y-auto">
        {!isLeader ? (
          <div className="flex items-center gap-2 border-b border-border bg-muted/40 px-4 py-2.5 text-xs text-muted-foreground">
            <Lock className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            <span>Chỉ Trưởng/Phó nhóm mới có thể thay đổi cài đặt này</span>
          </div>
        ) : null}

        <GroupNameEditorSection groupId={thread.id} currentName={thread.name} myRole={myRole} />

        <div className="border-b border-border px-4 py-3">
          <div className="mb-2.5 text-xs font-semibold text-foreground">
            Cho phép thành viên nhóm
          </div>
          <div className="flex flex-col gap-2.5">
            {permissionItems.map((item) => (
              <Button
                key={item.key}
                type="button"
                variant="ghost"
                role="checkbox"
                aria-checked={item.allowed}
                disabled={!isLeader || savingKey !== null}
                onClick={() => void applySettingPatch(item.key, item.allowed)}
                className={cn(
                  "flex h-auto w-full items-center justify-between gap-3 rounded-none px-0 py-0.5 text-left text-xs font-normal whitespace-normal hover:bg-transparent",
                  isLeader ? "cursor-pointer" : "cursor-not-allowed opacity-60",
                )}
              >
                <span className="leading-snug text-foreground/90">{item.label}</span>
                <span
                  className={cn(
                    "flex h-4 w-4 shrink-0 items-center justify-center rounded border transition-colors",
                    item.allowed
                      ? "border-primary bg-primary text-primary-foreground"
                      : "border-input bg-background",
                  )}
                >
                  {item.allowed ? <Check className="h-3 w-3" aria-hidden="true" /> : null}
                </span>
              </Button>
            ))}
          </div>
        </div>

        <div className="flex flex-col divide-y divide-border border-b border-border">
          <div className="flex items-center justify-between gap-3 px-4 py-3">
            <span className="text-xs font-medium text-foreground">Chế độ phê duyệt thành viên</span>
            <Switch
              checked={settings.join_appr}
              disabled={!isLeader || savingKey !== null}
              onCheckedChange={(checked) => void applySettingPatch("join_appr", checked)}
            />
          </div>
          <div className="flex items-center justify-between gap-3 px-4 py-3">
            <span className="text-xs font-medium text-foreground">
              Đánh dấu tin nhắn từ trưởng/phó nhóm
            </span>
            <Switch
              checked={settings.sign_admin_msg}
              disabled={!isLeader || savingKey !== null}
              onCheckedChange={(checked) => void applySettingPatch("sign_admin_msg", checked)}
            />
          </div>
          <div className="flex items-center justify-between gap-3 px-4 py-3">
            <span className="text-xs font-medium text-foreground">
              Cho phép thành viên mới đọc tin nhắn gần nhất
            </span>
            <Switch
              checked={settings.enable_msg_history}
              disabled={!isLeader || savingKey !== null}
              onCheckedChange={(checked) => void applySettingPatch("enable_msg_history", checked)}
            />
          </div>
        </div>

        <div className="flex flex-col divide-y divide-border">
          <Button
            type="button"
            variant="ghost"
            onClick={() => setLeaveConfirmOpen(true)}
            className="flex h-auto w-full cursor-pointer items-center justify-start gap-2.5 rounded-none px-4 py-3 text-xs font-medium text-destructive hover:bg-destructive/5 hover:text-destructive"
          >
            <LogOut className="h-4 w-4 shrink-0" aria-hidden="true" />
            <span>Rời nhóm</span>
          </Button>
          {isOwner ? (
            <Button
              type="button"
              variant="ghost"
              onClick={() => setDisperseConfirmOpen(true)}
              className="flex h-auto w-full cursor-pointer items-center justify-start gap-2.5 rounded-none px-4 py-3 text-xs font-medium text-destructive hover:bg-destructive/5 hover:text-destructive"
            >
              <Trash2 className="h-4 w-4 shrink-0" aria-hidden="true" />
              <span>Giải tán nhóm</span>
            </Button>
          ) : null}
        </div>
      </div>

      <AlertDialog open={leaveConfirmOpen} onOpenChange={setLeaveConfirmOpen}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Rời khỏi nhóm?</AlertDialogTitle>
            <AlertDialogDescription>
              Bạn có chắc muốn rời nhóm{" "}
              <span className="font-medium text-foreground">{thread.name}</span>?
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Huỷ</AlertDialogCancel>
            <AlertDialogAction variant="destructive" onClick={() => void handleLeave()}>
              Rời nhóm
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>

      <AlertDialog open={disperseConfirmOpen} onOpenChange={setDisperseConfirmOpen}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Giải tán nhóm?</AlertDialogTitle>
            <AlertDialogDescription>
              Nhóm <span className="font-medium text-foreground">{thread.name}</span> và toàn bộ
              thành viên sẽ bị xoá khỏi nhóm. Hành động này không thể hoàn tác.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Huỷ</AlertDialogCancel>
            <AlertDialogAction variant="destructive" onClick={() => void handleDisperse()}>
              Giải tán nhóm
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </aside>
  );
}
