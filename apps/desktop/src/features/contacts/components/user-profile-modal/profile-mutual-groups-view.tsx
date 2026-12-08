import { Button } from "@/shared/ui/button";
import { ScrollArea } from "@/shared/ui/scroll-area";
import { UserAvatar } from "@/shared/ui/user-avatar";
import type { Thread } from "@/shared/types/ipc.generated";

export function ProfileMutualGroupsView({
  mutualGroups,
  onSelectGroup,
}: {
  mutualGroups: readonly Thread[];
  onSelectGroup: (groupId: string) => void;
}) {
  return (
    <ScrollArea className="max-h-[78vh]">
      <div className="flex flex-col gap-1 p-3">
        {mutualGroups.length === 0 ? (
          <p className="py-8 text-center text-xs text-muted-foreground">Không có nhóm chung nào</p>
        ) : (
          mutualGroups.map((group) => (
            <Button
              key={group.id}
              type="button"
              variant="ghost"
              size="sm"
              onClick={() => onSelectGroup(group.id)}
              className="h-auto w-full justify-start gap-2.5 px-2.5 py-2 text-left text-xs font-normal"
            >
              <UserAvatar
                id={group.id}
                name={group.name}
                avatarUrl={group.avatar}
                isGroup
                size={28}
              />
              <span className="truncate font-medium text-foreground">{group.name}</span>
            </Button>
          ))
        )}
      </div>
    </ScrollArea>
  );
}
