import { UserAvatar } from "@/shared/ui/user-avatar";

export interface GroupCallParticipant {
  id: string;
  name: string;
  avatarUrl?: string | null;
  muted?: boolean;
  cameraOn?: boolean;
}

interface GroupCallGridProps {
  participants: GroupCallParticipant[];
}

/**
 * Reusable tile grid for group voice/video calls.
 * Keeps 1-1 call UI untouched while sharing avatar/control styling.
 */
export function GroupCallGrid({ participants }: GroupCallGridProps) {
  const cols = participants.length <= 2 ? "grid-cols-2" : "grid-cols-3";
  return (
    <div className={`grid ${cols} gap-2 p-2`}>
      {participants.map((p) => (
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
          {p.muted && (
            <span className="mt-0.5 text-[10px] text-muted-foreground">Đang tắt mic</span>
          )}
        </div>
      ))}
    </div>
  );
}
