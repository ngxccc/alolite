import { Pencil, UserCheck, UserPlus, UserX } from "lucide-react";
import { getIpcClient } from "@/shared/api/ipc";
import type { Thread } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { UserAvatar } from "@/shared/ui/user-avatar";

interface InfoDrawerProfileHeaderProps {
  thread: Thread;
  isCloud: boolean;
  friendStatus: string;
  memberCount: number;
  onlineLabel: string;
  canEditAlias: boolean;
  canEditGroupName: boolean;
  onEditAlias: () => void;
  onEditGroupName: () => void;
}

export function InfoDrawerProfileHeader({
  thread,
  isCloud,
  friendStatus,
  memberCount,
  onlineLabel,
  canEditAlias,
  canEditGroupName,
  onEditAlias,
  onEditGroupName,
}: InfoDrawerProfileHeaderProps) {
  return (
    <div className="flex flex-col items-center gap-1.5 border-b border-border px-4 py-4 text-center">
      <UserAvatar
        id={thread.id}
        name={thread.name}
        avatarUrl={thread.avatar}
        isGroup={thread.is_group}
        size={56}
      />
      <div
        className={`relative mt-1 inline-flex max-w-full items-center justify-center${
          canEditAlias || canEditGroupName ? " px-7" : ""
        }`}
      >
        <span className="max-w-48 truncate text-sm font-semibold text-foreground">
          {thread.name || thread.id}
        </span>
        {canEditAlias ? (
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            aria-label="Đặt biệt danh"
            onClick={onEditAlias}
            className="absolute right-0 h-6 w-6 shrink-0 text-muted-foreground hover:text-foreground"
          >
            <Pencil className="h-3.5 w-3.5" aria-hidden="true" />
          </Button>
        ) : canEditGroupName ? (
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            aria-label="Đổi tên nhóm"
            onClick={onEditGroupName}
            className="absolute right-0 h-6 w-6 shrink-0 text-muted-foreground hover:text-foreground"
          >
            <Pencil className="h-3.5 w-3.5" aria-hidden="true" />
          </Button>
        ) : null}
      </div>

      <div className="text-xs text-muted-foreground tabular-nums">
        {thread.is_group
          ? `${memberCount} thành viên`
          : isCloud
            ? "Lưu trữ đám mây cá nhân"
            : friendStatus === "Friend"
              ? `Đã kết bạn${onlineLabel ? ` · ${onlineLabel}` : ""}`
              : friendStatus === "Stranger"
                ? "Người lạ · Chưa kết bạn"
                : "Đang kiểm tra…"}
      </div>

      {!thread.is_group && !isCloud && friendStatus !== "Friend" ? (
        <div className="mt-2 flex flex-wrap justify-center gap-1.5">
          {friendStatus === "Stranger" ? (
            <Button
              variant="default"
              size="sm"
              onClick={() => void getIpcClient().addFriend(thread.id, thread.name)}
            >
              <UserPlus className="h-3.5 w-3.5" /> Kết bạn
            </Button>
          ) : null}
          {friendStatus === "IncomingPending" ? (
            <>
              <Button
                variant="default"
                size="sm"
                onClick={() => void getIpcClient().acceptFriend(thread.id, thread.name)}
              >
                <UserCheck className="h-3.5 w-3.5" /> Đồng ý
              </Button>
              <Button
                variant="outline"
                size="sm"
                onClick={() => void getIpcClient().rejectFriend(thread.id, thread.name)}
              >
                <UserX className="h-3.5 w-3.5" /> Từ chối
              </Button>
            </>
          ) : null}
          {friendStatus === "OutgoingPending" ? (
            <Button
              variant="outline"
              size="sm"
              onClick={() => void getIpcClient().undoFriend(thread.id, thread.name)}
            >
              Thu hồi lời mời
            </Button>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}
