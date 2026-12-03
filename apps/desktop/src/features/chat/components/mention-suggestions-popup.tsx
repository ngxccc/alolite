import { Users } from "lucide-react";
import { Button } from "@/shared/ui/button";
import { ScrollArea } from "@/shared/ui/scroll-area";
import { UserAvatar } from "@/shared/ui/user-avatar";
import { cn } from "cn";
import type { MentionCandidate } from "@/features/chat/utils/composer-mentions";

interface MentionSuggestionsPopupProps {
  candidates: readonly MentionCandidate[];
  activeIndex: number;
  mediaCache: Record<string, string | undefined>;
  onHoverIndex: (index: number) => void;
  onSelect: (candidate: MentionCandidate) => void;
}

export function MentionSuggestionsPopup({
  candidates,
  activeIndex,
  mediaCache,
  onHoverIndex,
  onSelect,
}: MentionSuggestionsPopupProps) {
  if (candidates.length === 0) return null;

  return (
    <div
      role="listbox"
      aria-label="Gợi ý nhắc đến thành viên"
      className="absolute right-4 bottom-full left-4 z-30 mb-1.5 overflow-hidden rounded-lg border border-border bg-popover text-popover-foreground shadow-md"
    >
      <ScrollArea className="max-h-56">
        <div className="flex flex-col p-1">
          {candidates.map((candidate, index) => {
            const isActive = index === activeIndex;
            return (
              <Button
                key={candidate.uid}
                type="button"
                variant="ghost"
                role="option"
                aria-selected={isActive}
                onMouseEnter={() => onHoverIndex(index)}
                onMouseDown={(e) => {
                  e.preventDefault();
                  onSelect(candidate);
                }}
                className={cn(
                  "flex h-auto w-full cursor-pointer items-center justify-start gap-2.5 rounded-md px-2.5 py-1.5 text-left text-sm font-normal",
                  isActive && "bg-accent text-accent-foreground",
                )}
              >
                {candidate.isAll ? (
                  <div className="flex h-6.5 w-6.5 shrink-0 items-center justify-center rounded-full bg-primary/10 text-primary">
                    <Users className="h-3.5 w-3.5" aria-hidden="true" />
                  </div>
                ) : (
                  <UserAvatar
                    id={candidate.uid}
                    name={candidate.name}
                    avatarUrl={candidate.avatar}
                    size={26}
                    mediaCache={mediaCache}
                  />
                )}
                <div className="flex min-w-0 flex-col">
                  <span className="truncate font-medium text-foreground">
                    {candidate.isAll ? "@all" : candidate.name}
                  </span>
                  {candidate.isAll ? (
                    <span className="truncate text-xs text-muted-foreground">
                      Thông báo cho tất cả thành viên
                    </span>
                  ) : null}
                </div>
              </Button>
            );
          })}
        </div>
      </ScrollArea>
    </div>
  );
}
