import { useMemo } from "react";
import type { PollDetail, Thread } from "@/shared/types/ipc.generated";
import { Badge } from "@/shared/ui/badge";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/shared/ui/dialog";
import { ScrollArea } from "@/shared/ui/scroll-area";
import { UserAvatar } from "@/shared/ui/user-avatar";
import { useAuthStore, useContactsStore } from "@/stores";

interface PollVotersDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  poll: PollDetail;
  thread: Thread;
}

export function PollVotersDialog({ open, onOpenChange, poll, thread }: PollVotersDialogProps) {
  const currentUserUin = useAuthStore((s) => s.uin);
  const contactAliases = useContactsStore((s) => s.contactAliases);

  const memberByUid = useMemo(() => {
    const map = new Map<string, { name: string; avatar: string }>();
    for (const member of thread.presentation.members) {
      map.set(member.id, { name: member.name, avatar: member.avatar ?? "" });
    }
    return map;
  }, [thread.presentation.members]);

  const resolveVoter = (uid: string) => {
    const member = memberByUid.get(uid);
    const alias = contactAliases[uid];
    const baseName =
      alias || member?.name || (uid === currentUserUin ? "Bạn" : `Người dùng ${uid}`);
    const label = uid === currentUserUin && baseName !== "Bạn" ? `${baseName} (Bạn)` : baseName;
    return {
      id: uid,
      name: label,
      avatar: member?.avatar ?? "",
    };
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-[min(calc(100%-2rem),26rem)]">
        <DialogHeader>
          <DialogTitle>Chi tiết bình chọn</DialogTitle>
          <DialogDescription className="line-clamp-2">{poll.question}</DialogDescription>
        </DialogHeader>

        <ScrollArea className="max-h-80 pr-2">
          <div className="flex flex-col gap-4 py-1">
            {poll.options.map((opt) => (
              <div key={opt.option_id} className="flex flex-col gap-2">
                <div className="flex items-center justify-between gap-2">
                  <span className="text-sm font-medium text-foreground">{opt.content}</span>
                  <Badge variant="secondary" className="shrink-0 tabular-nums">
                    {opt.votes}
                  </Badge>
                </div>

                {opt.voters.length > 0 ? (
                  <div className="flex flex-col gap-1.5 pl-1">
                    {opt.voters.map((uid) => {
                      const voter = resolveVoter(uid);
                      return (
                        <div key={uid} className="flex items-center gap-2">
                          <UserAvatar
                            id={voter.id}
                            name={voter.name}
                            avatarUrl={voter.avatar}
                            size={24}
                          />
                          <span className="truncate text-xs text-foreground">{voter.name}</span>
                        </div>
                      );
                    })}
                  </div>
                ) : (
                  <p className="pl-1 text-xs text-muted-foreground">
                    {opt.votes > 0 ? "Không có danh sách người chọn" : "Chưa có lượt chọn"}
                  </p>
                )}
              </div>
            ))}
          </div>
        </ScrollArea>
      </DialogContent>
    </Dialog>
  );
}
