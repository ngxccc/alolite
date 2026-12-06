import { ArrowDown } from "lucide-react";
import { Button } from "@/shared/ui/button";
import { cn } from "cn";
import { forwardRef } from "react";

export interface ChatMessageListProps extends React.HTMLAttributes<HTMLDivElement> {
  isAtBottom?: boolean;
  showScrollToBottom?: boolean;
  newMessagesCount?: number;
  onScrollToBottom?: () => void;
  floatingActions?: React.ReactNode;
  contentRef?: React.Ref<HTMLDivElement>;
}

export const ChatMessageList = forwardRef<HTMLDivElement, ChatMessageListProps>(
  (
    {
      className,
      children,
      isAtBottom = true,
      showScrollToBottom = true,
      newMessagesCount = 0,
      onScrollToBottom,
      floatingActions,
      contentRef,
      ...props
    },
    ref,
  ) => {
    return (
      <div className="relative flex min-h-0 w-full min-w-0 flex-1 flex-col">
        <div
          ref={ref}
          className={cn(
            "flex flex-1 flex-col overflow-x-hidden overflow-y-auto px-4 py-3",
            className,
          )}
          {...props}
        >
          <div ref={contentRef} className="mt-auto flex flex-col gap-0.5">
            {children}
          </div>
        </div>

        <div className="pointer-events-none absolute right-6 bottom-3 z-30 flex flex-col items-end gap-2">
          {floatingActions ? <div className="pointer-events-auto">{floatingActions}</div> : null}
          {showScrollToBottom ? (
            <Button
              onClick={onScrollToBottom}
              tabIndex={isAtBottom ? -1 : undefined}
              aria-hidden={isAtBottom}
              size={newMessagesCount > 0 ? "sm" : "icon"}
              variant={newMessagesCount > 0 ? "default" : "outline"}
              className={cn(
                "rounded-full shadow-md transition-[opacity,transform] duration-150",
                newMessagesCount > 0
                  ? "h-8 gap-1.5 px-3 text-xs font-medium"
                  : "h-8 w-8 border-border bg-popover/90 text-foreground backdrop-blur-xs hover:bg-popover",
                isAtBottom
                  ? "pointer-events-none translate-y-1 opacity-0"
                  : "pointer-events-auto opacity-100",
              )}
              aria-label={
                newMessagesCount > 0
                  ? `Cuộn xuống ${newMessagesCount} tin nhắn mới`
                  : "Cuộn xuống cuối"
              }
            >
              <ArrowDown className="h-3.5 w-3.5" aria-hidden="true" />
              {newMessagesCount > 0 ? (
                <span className="tabular-nums">
                  {newMessagesCount === 1 ? "Tin nhắn mới" : `${newMessagesCount} tin nhắn mới`}
                </span>
              ) : null}
            </Button>
          ) : null}
        </div>
      </div>
    );
  },
);
ChatMessageList.displayName = "ChatMessageList";
