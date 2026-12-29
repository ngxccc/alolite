import { MonitorUp } from "lucide-react";
import { UserAvatar } from "@/shared/ui/user-avatar";
import type { GroupCallParticipant } from "@/stores/types";
export type { GroupCallParticipant } from "@/stores/types";

interface GroupCallGridProps {
  participants: GroupCallParticipant[];
  activeSharerId?: string | null;
}

/**
 * Reusable tile grid for group voice/video calls.
 * Keeps 1-1 call UI untouched while sharing avatar/control styling.
 */
export function GroupCallGrid({ participants, activeSharerId }: GroupCallGridProps) {
  const cols = participants.length <= 2 ? "grid-cols-2" : "grid-cols-3";
  return (
    <div className={`grid ${cols} gap-2 p-2`}>
      {participants.map((p) => {
        const isSharing = activeSharerId ? p.id === activeSharerId : Boolean(p.isSharingScreen);
        return (
          <div
            key={p.id}
            className="relative flex flex-col items-center justify-center rounded-lg bg-muted/60 p-4"
          >
            <UserAvatar
              id={p.id}
              name={p.name}
              avatarUrl={p.avatarUrl ?? undefined}
              isGroup={false}
              size={48}
            />
            <span className="mt-2 max-w-full truncate text-xs font-medium text-foreground">
              {p.name}
            </span>
            {isSharing && (
              <span className="mt-1 inline-flex items-center gap-1 rounded-full bg-primary/15 px-2 py-0.5 text-[10px] font-medium text-primary">
                <MonitorUp className="h-3 w-3" aria-hidden="true" />
                Đang chia sẻ màn hình
              </span>
            )}
            {p.muted && (
              <span className="mt-0.5 text-[10px] text-muted-foreground">Đang tắt mic</span>
            )}
          </div>
        );
      })}
    </div>
  );
}
