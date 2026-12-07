import { AlarmClock, BarChart3, Pin, PinOff, StickyNote } from "lucide-react";
import { ANTI_PEEKING_THREAD_BLUR_CLASS } from "@/shared/domain/anti-peeking";
import { resolvePinnedBoardKind } from "@/shared/domain/board";
import { cn } from "cn";
import type { ChatMessage } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "@/shared/ui/popover";
import { ScrollArea } from "@/shared/ui/scroll-area";
import { selectAntiPeekingActive, useUIStore } from "@/stores";

interface PinnedBarProps {
  pinnedMessages: ChatMessage[];
  onJumpToPinned: (msg: ChatMessage) => void;
  onToggleInfoDrawer: () => void;
  canManagePins?: boolean;
  onUnpin?: (msg: ChatMessage) => void;
}

function PinnedItemIcon({ msg }: { msg: ChatMessage }) {
  const kind = resolvePinnedBoardKind(msg);
  if (kind === "note")
    return <StickyNote className="h-4 w-4 shrink-0 text-primary" aria-hidden="true" />;
  if (kind === "reminder")
    return <AlarmClock className="h-4 w-4 shrink-0 text-primary" aria-hidden="true" />;
  if (kind === "poll")
    return <BarChart3 className="h-4 w-4 shrink-0 text-primary" aria-hidden="true" />;
  return <Pin className="h-4 w-4 shrink-0 text-foreground" aria-hidden="true" />;
}

function formatPinnedPrefix(msg: ChatMessage): string {
  const kind = resolvePinnedBoardKind(msg);
  if (kind === "note") return "Ghi chú";
  if (kind === "reminder") return "Nhắc hẹn";
  if (kind === "poll") return "Bình chọn";
  return msg.sender && msg.sender !== "Tin nhắn ghim" ? msg.sender : "Tin nhắn ghim";
}

export function PinnedBar({
  pinnedMessages,
  onJumpToPinned,
  canManagePins = false,
  onUnpin,
}: PinnedBarProps) {
  const antiPeekingActive = useUIStore(selectAntiPeekingActive);
  const pinnedMessage = pinnedMessages.at(0);
  if (!pinnedMessage) return null;
  const primaryPrefix = formatPinnedPrefix(pinnedMessage);

  return (
    <div className="flex shrink-0 items-center justify-between gap-3 border-b border-border bg-muted/40 px-5 py-2">
      <Button
        type="button"
        variant="ghost"
        onClick={() => onJumpToPinned(pinnedMessage)}
        className="group/thread flex h-auto min-w-0 flex-1 items-center justify-start gap-2 overflow-hidden px-0 py-0 font-normal hover:bg-transparent hover:opacity-80"
      >
        <PinnedItemIcon msg={pinnedMessage} />
        <span className="shrink-0 text-xs font-medium text-foreground">Ghim:</span>
        <span
          className={cn(
            "truncate text-xs text-muted-foreground",
            antiPeekingActive && ANTI_PEEKING_THREAD_BLUR_CLASS,
          )}
        >
          {primaryPrefix !== "Tin nhắn ghim" ? `${primaryPrefix}: ` : ""}
          {pinnedMessage.text || "[Hình ảnh/Tập tin]"}
        </span>
      </Button>
      {pinnedMessages.length > 1 ? (
        <Popover>
          <PopoverTrigger
            render={
              <Button
                type="button"
                variant="link"
                className="h-auto shrink-0 cursor-pointer p-0 text-xs font-medium text-foreground tabular-nums"
              />
            }
          >
            Xem ({pinnedMessages.length})
          </PopoverTrigger>
          <PopoverContent align="end" className="w-85 p-0">
            <div className="border-b border-border px-3 py-2 text-xs font-semibold text-foreground">
              Tin nhắn đã ghim ({pinnedMessages.length})
            </div>
            <ScrollArea className="max-h-64 **:data-[slot=scroll-area-viewport]:max-h-64">
              <div className="flex flex-col divide-y divide-border">
                {pinnedMessages.map((pm, idx) => (
                  <div
                    key={pm.id || pm.client_message_id || `${pm.ts}_${idx}`}
                    className="flex items-center gap-1 transition-colors hover:bg-accent"
                  >
                    <Button
                      type="button"
                      variant="ghost"
                      onClick={() => onJumpToPinned(pm)}
                      className="group/thread flex h-auto min-w-0 flex-1 cursor-pointer flex-col items-stretch gap-0.5 rounded-none px-3 py-2 text-left hover:bg-transparent"
                    >
                      <div className="flex items-center justify-between gap-2">
                        <span
                          className={cn(
                            "truncate text-xs font-medium text-foreground",
                            antiPeekingActive && ANTI_PEEKING_THREAD_BLUR_CLASS,
                          )}
                        >
                          {formatPinnedPrefix(pm)}
                        </span>
                        {pm.time ? (
                          <span className="shrink-0 text-[11px] text-muted-foreground tabular-nums">
                            {pm.time}
                          </span>
                        ) : null}
                      </div>
                      <span
                        className={cn(
                          "line-clamp-2 text-xs text-muted-foreground",
                          antiPeekingActive && ANTI_PEEKING_THREAD_BLUR_CLASS,
                        )}
                      >
                        {pm.text || "[Hình ảnh/Tập tin]"}
                      </span>
                    </Button>
                    {canManagePins && onUnpin ? (
                      <Button
                        type="button"
                        variant="ghost"
                        size="icon-xs"
                        aria-label="Bỏ ghim tin nhắn"
                        title="Bỏ ghim tin nhắn"
                        onClick={() => onUnpin(pm)}
                        className="mr-2 shrink-0 text-muted-foreground hover:text-foreground"
                      >
                        <PinOff className="h-3.5 w-3.5" aria-hidden="true" />
                      </Button>
                    ) : null}
                  </div>
                ))}
              </div>
            </ScrollArea>
          </PopoverContent>
        </Popover>
      ) : (
        <div className="flex shrink-0 items-center gap-1.5">
          <Button
            type="button"
            variant="link"
            onClick={() => onJumpToPinned(pinnedMessage)}
            className="h-auto shrink-0 cursor-pointer p-0 text-xs font-medium text-foreground"
          >
            Xem
          </Button>
          {canManagePins && onUnpin ? (
            <Button
              type="button"
              variant="ghost"
              size="icon-xs"
              aria-label="Bỏ ghim tin nhắn"
              title="Bỏ ghim tin nhắn"
              onClick={() => onUnpin(pinnedMessage)}
              className="h-6 w-6 shrink-0 text-muted-foreground hover:text-foreground"
            >
              <PinOff className="h-3.5 w-3.5" aria-hidden="true" />
            </Button>
          ) : null}
        </div>
      )}
    </div>
  );
}
