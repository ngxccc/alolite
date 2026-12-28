import { ChevronLeft, MoreHorizontal, Search, UserPlus, X } from "lucide-react";
import { formatIpcError, getIpcClient } from "@/shared/api/ipc";
import { getGroupMemberRole, type GroupMemberRole } from "@/shared/domain/threads";
import type { Thread } from "@/shared/types/ipc.generated";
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
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/shared/ui/dropdown-menu";
import { GroupRoleKeyBadge, GroupRoleLabel } from "@/shared/ui/group-role-badge";
import { Input } from "@/shared/ui/input";
import { UserAvatar } from "@/shared/ui/user-avatar";
import { foldVnSearch } from "@/shared/utils/text";
import { useContactsStore, useUIStore } from "@/stores";
import { AddGroupMembersDialog } from "../add-group-members-dialog";

export interface MemberActionConfirmState {
  kind: "kick" | "owner";
  memberId: string;
  memberName: string;
}

interface InfoDrawerMembersViewProps {
  thread: Thread;
  currentUin: string | null;
  myRole: GroupMemberRole;
  memberCount: number;
  memberQuery: string;
  onMemberQueryChange: (query: string) => void;
  addMembersOpen: boolean;
  onAddMembersOpenChange: (open: boolean) => void;
  memberActionConfirm: MemberActionConfirmState | null;
  onMemberActionConfirmChange: (state: MemberActionConfirmState | null) => void;
  onBack: () => void;
}

export function InfoDrawerMembersView({
  thread,
  currentUin,
  myRole,
  memberCount,
  memberQuery,
  onMemberQueryChange,
  addMembersOpen,
  onAddMembersOpenChange,
  memberActionConfirm,
  onMemberActionConfirmChange,
  onBack,
}: InfoDrawerMembersViewProps) {
  const friendStatusMap = useContactsStore((s) => s.friendStatusByUid);
  const showToast = useUIStore((s) => s.showToast);

  const foldedMemberQuery = foldVnSearch(memberQuery.trim());
  const filteredMembers = thread.presentation.members.filter((m) => {
    if (!foldedMemberQuery) return true;
    const displayName = m.id === currentUin ? "Bạn" : m.name || m.id;
    return (
      foldVnSearch(displayName).includes(foldedMemberQuery) ||
      foldVnSearch(m.id).includes(foldedMemberQuery)
    );
  });

  const handleToggleAdmin = async (memberId: string, isCurrentlyAdmin: boolean) => {
    try {
      if (isCurrentlyAdmin) {
        await getIpcClient().removeGroupAdmin(thread.id, memberId);
        showToast("Đã gỡ quyền phó nhóm", "success");
      } else {
        await getIpcClient().addGroupAdmin(thread.id, memberId);
        showToast("Đã chỉ định phó nhóm", "success");
      }
    } catch (err) {
      showToast(formatIpcError(err), "error");
    }
  };

  const handleConfirmMemberAction = async () => {
    if (!memberActionConfirm) return;
    const target = memberActionConfirm;
    onMemberActionConfirmChange(null);
    try {
      if (target.kind === "kick") {
        await getIpcClient().removeGroupMember(thread.id, target.memberId);
        showToast(`Đã mời ${target.memberName} ra khỏi nhóm`, "success");
      } else {
        await getIpcClient().changeGroupOwner(thread.id, target.memberId);
        showToast(`Đã chuyển quyền trưởng nhóm cho ${target.memberName}`, "success");
      }
    } catch (err) {
      showToast(formatIpcError(err), "error");
    }
  };

  return (
    <aside
      aria-label="Thành viên nhóm"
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
        <span className="text-sm font-semibold text-foreground">Thành viên</span>
      </div>

      <div className="flex flex-col gap-2.5 border-b border-border px-4 py-3">
        <Button
          type="button"
          variant="secondary"
          size="sm"
          onClick={() => onAddMembersOpenChange(true)}
          className="h-8 w-full justify-center gap-1.5 text-xs font-medium"
        >
          <UserPlus className="h-3.5 w-3.5" aria-hidden="true" />
          <span>Thêm thành viên</span>
        </Button>
        <div className="flex items-center justify-between text-xs font-semibold text-foreground">
          <span>Danh sách thành viên ({memberCount})</span>
        </div>
        <div className="flex h-8 items-center gap-2 rounded-md border border-input bg-background px-2.5 focus-within:ring-1 focus-within:ring-ring">
          <Search className="h-3.5 w-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
          <Input
            type="text"
            aria-label="Tìm kiếm thành viên"
            value={memberQuery}
            onChange={(e) => onMemberQueryChange(e.target.value)}
            placeholder="Tìm kiếm thành viên"
            // hygiene-allow: parent-focus-within
            className="h-full w-full border-0 bg-transparent p-0 text-xs shadow-none focus-visible:ring-0 dark:bg-transparent"
          />
          {memberQuery ? (
            <Button
              type="button"
              variant="ghost"
              size="icon-xs"
              aria-label="Xóa tìm kiếm thành viên"
              onClick={() => onMemberQueryChange("")}
              className="h-4 w-4 p-0 text-muted-foreground hover:text-foreground"
            >
              <X className="h-3 w-3" aria-hidden="true" />
            </Button>
          ) : null}
        </div>
      </div>

      <div className="flex-1 overflow-y-auto px-2 py-2">
        {filteredMembers.length === 0 ? (
          <p className="py-8 text-center text-xs text-muted-foreground">
            Không tìm thấy thành viên phù hợp
          </p>
        ) : (
          <div className="flex flex-col gap-0.5">
            {filteredMembers.map((m) => {
              const isSelf = Boolean(currentUin && m.id === currentUin);
              const status = friendStatusMap[m.id];
              const displayName = isSelf ? "Bạn" : m.name || m.id;
              const role = getGroupMemberRole(thread, m.id);
              const canKick =
                !isSelf && (myRole === "owner" || (myRole === "admin" && role === "member"));
              const canManageRole = !isSelf && myRole === "owner";

              return (
                <div
                  key={m.id}
                  className="flex items-center justify-between gap-2 rounded-md px-2 py-1.5 hover:bg-accent/40"
                >
                  <div className="flex min-w-0 items-center gap-2.5">
                    <div className="relative shrink-0">
                      <UserAvatar id={m.id} name={displayName} avatarUrl={m.avatar} size={36} />
                      <GroupRoleKeyBadge role={role} className="absolute -right-0.5 -bottom-0.5" />
                    </div>
                    <div className="flex min-w-0 flex-col">
                      <span className="truncate text-sm font-medium text-foreground">
                        {displayName}
                      </span>
                      <GroupRoleLabel role={role} />
                    </div>
                  </div>
                  <div className="flex shrink-0 items-center gap-1">
                    {!isSelf && status === "Stranger" ? (
                      <Button
                        type="button"
                        variant="default"
                        size="xs"
                        onClick={() => void getIpcClient().addFriend(m.id, displayName)}
                        className="h-7 shrink-0 px-2.5 text-xs"
                      >
                        Kết bạn
                      </Button>
                    ) : !isSelf && status === "OutgoingPending" ? (
                      <span className="shrink-0 text-[11px] text-muted-foreground">Đã gửi</span>
                    ) : null}
                    {canManageRole || canKick ? (
                      <DropdownMenu>
                        <DropdownMenuTrigger
                          render={
                            <Button
                              type="button"
                              variant="ghost"
                              size="icon-xs"
                              aria-label={`Tuỳ chọn cho ${displayName}`}
                              className="h-7 w-7 text-muted-foreground hover:text-foreground"
                            >
                              <MoreHorizontal className="h-4 w-4" aria-hidden="true" />
                            </Button>
                          }
                        />
                        <DropdownMenuContent align="end">
                          {canManageRole ? (
                            <>
                              <DropdownMenuItem
                                onClick={() => void handleToggleAdmin(m.id, role === "admin")}
                              >
                                {role === "admin" ? "Gỡ quyền phó nhóm" : "Chỉ định làm phó nhóm"}
                              </DropdownMenuItem>
                              <DropdownMenuItem
                                onClick={() =>
                                  onMemberActionConfirmChange({
                                    kind: "owner",
                                    memberId: m.id,
                                    memberName: displayName,
                                  })
                                }
                              >
                                Chuyển quyền trưởng nhóm
                              </DropdownMenuItem>
                            </>
                          ) : null}
                          {canKick ? (
                            <DropdownMenuItem
                              className="text-destructive focus:text-destructive"
                              onClick={() =>
                                onMemberActionConfirmChange({
                                  kind: "kick",
                                  memberId: m.id,
                                  memberName: displayName,
                                })
                              }
                            >
                              Mời ra khỏi nhóm
                            </DropdownMenuItem>
                          ) : null}
                        </DropdownMenuContent>
                      </DropdownMenu>
                    ) : null}
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>

      <AddGroupMembersDialog
        open={addMembersOpen}
        onOpenChange={onAddMembersOpenChange}
        thread={thread}
      />

      <AlertDialog
        open={memberActionConfirm !== null}
        onOpenChange={(open) => {
          if (!open) onMemberActionConfirmChange(null);
        }}
      >
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>
              {memberActionConfirm?.kind === "owner"
                ? "Chuyển quyền trưởng nhóm?"
                : "Mời thành viên ra khỏi nhóm?"}
            </AlertDialogTitle>
            <AlertDialogDescription>
              {memberActionConfirm?.kind === "owner" ? (
                <>
                  Bạn sẽ chuyển quyền trưởng nhóm cho{" "}
                  <span className="font-medium text-foreground">
                    {memberActionConfirm.memberName}
                  </span>
                  .
                </>
              ) : (
                <>
                  Bạn có chắc muốn mời{" "}
                  <span className="font-medium text-foreground">
                    {memberActionConfirm?.memberName}
                  </span>{" "}
                  ra khỏi nhóm?
                </>
              )}
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Huỷ</AlertDialogCancel>
            <AlertDialogAction
              variant={memberActionConfirm?.kind === "kick" ? "destructive" : "default"}
              onClick={() => void handleConfirmMemberAction()}
            >
              Xác nhận
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </aside>
  );
}
