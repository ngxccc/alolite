import { Image as ImageIcon, Zap } from "lucide-react";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import { ScrollArea } from "@/shared/ui/scroll-area";
import { cn } from "cn";
import type { QuickMessageItem } from "@/shared/types/ipc.generated";

interface QuickMessageSuggestionsPopupProps {
  candidates: readonly QuickMessageItem[];
  activeIndex: number;
  onHoverIndex: (index: number) => void;
  onSelect: (item: QuickMessageItem) => void;
}

export function QuickMessageSuggestionsPopup({
  candidates,
  activeIndex,
  onHoverIndex,
  onSelect,
}: QuickMessageSuggestionsPopupProps) {
  if (candidates.length === 0) return null;

  return (
    <div
      role="listbox"
      aria-label="Gợi ý tin nhắn nhanh"
      className="absolute right-4 bottom-full left-4 z-30 mb-1.5 overflow-hidden rounded-lg border border-border bg-popover text-popover-foreground shadow-md"
    >
      <ScrollArea className="max-h-56">
        <div className="flex flex-col p-1">
          {candidates.map((item, index) => {
            const isActive = index === activeIndex;
            const hasMedia = Boolean(item.media_json);
            return (
              <Button
                key={item.id}
                type="button"
                variant="ghost"
                role="option"
                aria-selected={isActive}
                onMouseEnter={() => onHoverIndex(index)}
                onMouseDown={(e) => {
                  e.preventDefault();
                  onSelect(item);
                }}
                className={cn(
                  "flex h-auto w-full cursor-pointer items-center justify-start gap-2.5 rounded-md px-2.5 py-1.5 text-left text-sm font-normal",
                  isActive && "bg-accent text-accent-foreground",
                )}
              >
                <div className="flex h-6.5 w-6.5 shrink-0 items-center justify-center rounded-full bg-primary/10 text-primary">
                  <Zap className="h-3.5 w-3.5" aria-hidden="true" />
                </div>
                <div className="flex min-w-0 flex-1 flex-col">
                  <div className="flex items-center gap-1.5">
                    <code className="rounded bg-muted px-1.5 py-0.5 text-xs font-medium text-foreground">
                      /{item.keyword}
                    </code>
                    {hasMedia ? (
                      <Badge variant="secondary" className="gap-1 px-1.5 py-0 text-[10px]">
                        <ImageIcon className="h-2.5 w-2.5" aria-hidden="true" />
                        Ảnh
                      </Badge>
                    ) : null}
                  </div>
                  <span className="truncate text-xs text-muted-foreground">{item.title}</span>
                </div>
              </Button>
            );
          })}
        </div>
      </ScrollArea>
    </div>
  );
}
