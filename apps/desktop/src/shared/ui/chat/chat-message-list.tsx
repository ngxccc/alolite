import { ArrowDown } from "lucide-react";
import { Button } from "@/shared/ui/button";
import { isNearBottom, shouldAutoStickOnResize } from "@/shared/domain/scroll";
import { cn } from "cn";
import { forwardRef, useCallback, useEffect, useRef, useState } from "react";

export interface ChatMessageListProps extends React.HTMLAttributes<HTMLDivElement> {
  smooth?: boolean;
  showScrollToBottom?: boolean;
  stickToBottomSignal?: number;
  suspendAutoStick?: boolean;
  newMessagesCount?: number;
  onScrollToBottom?: () => void;
  floatingActions?: React.ReactNode;
}

export const ChatMessageList = forwardRef<HTMLDivElement, ChatMessageListProps>(
  (
    {
      className,
      children,
      smooth = false,
      showScrollToBottom = true,
      stickToBottomSignal = 0,
      suspendAutoStick = false,
      newMessagesCount = 0,
      onScrollToBottom,
      floatingActions,
      onScroll,
      ...props
    },
    ref,
  ) => {
    const scrollElRef = useRef<HTMLDivElement | null>(null);
    const contentRef = useRef<HTMLDivElement | null>(null);
    const isAtBottomRef = useRef(true);
    const suspendAutoStickRef = useRef(suspendAutoStick);
    suspendAutoStickRef.current = suspendAutoStick;
    const [isAtBottom, setIsAtBottom] = useState(true);

    useEffect(() => {
      if (suspendAutoStick) {
        isAtBottomRef.current = false;
      }
    }, [suspendAutoStick]);

    const setMergedRef = useCallback(
      (node: HTMLDivElement | null) => {
        scrollElRef.current = node;
        if (typeof ref === "function") {
          ref(node);
        } else if (ref) {
          ref.current = node;
        }
      },
      [ref],
    );

    const handleScroll = (e: React.UIEvent<HTMLDivElement>) => {
      onScroll?.(e);
      const target = e.currentTarget;
      const atBottom = isNearBottom(target.scrollHeight, target.scrollTop, target.clientHeight);
      isAtBottomRef.current = atBottom;
      setIsAtBottom(atBottom);
    };

    useEffect(() => {
      if (stickToBottomSignal <= 0) return;
      isAtBottomRef.current = true;
      setIsAtBottom(true);
      const scroller = scrollElRef.current;
      if (scroller) {
        scroller.scrollTop = scroller.scrollHeight;
      }
    }, [stickToBottomSignal]);

    useEffect(() => {
      const content = contentRef.current;
      const scroller = scrollElRef.current;
      if (!content || !scroller || typeof ResizeObserver === "undefined") return;

      const observer = new ResizeObserver(() => {
        if (
          shouldAutoStickOnResize({
            isAtBottom: isAtBottomRef.current,
            suspendAutoStick: suspendAutoStickRef.current,
          })
        ) {
          scroller.scrollTop = scroller.scrollHeight;
        }
      });
      observer.observe(content);
      return () => observer.disconnect();
    }, []);

    const scrollToBottom = () => {
      const container = scrollElRef.current;
      if (container) {
        isAtBottomRef.current = true;
        setIsAtBottom(true);
        onScrollToBottom?.();
        container.scrollTo({
          top: container.scrollHeight,
          behavior: smooth ? "smooth" : "auto",
        });
      }
    };

    return (
      <div className="relative flex min-h-0 w-full min-w-0 flex-1 flex-col">
        <div
          ref={setMergedRef}
          onScroll={handleScroll}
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
              onClick={scrollToBottom}
              size={newMessagesCount > 0 ? "sm" : "icon"}
              variant={newMessagesCount > 0 ? "default" : "outline"}
              className={cn(
                "rounded-full shadow-md transition-all duration-150",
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
