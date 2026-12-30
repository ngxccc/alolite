import type { MutableRefObject } from "react";
import type { VirtualItem } from "@tanstack/react-virtual";
import type { ChatMessage, Thread } from "@/shared/types/ipc.generated";
import { extractPollIdFromMessage } from "@/shared/domain/polls";
import type { CollapsedPollActivityInfo } from "@/shared/domain/polls";
import { cn } from "cn";
import type { ChatTimelineEntry } from "@/features/chat/utils/photo-albums";
import { DateDivider } from "../date-divider";
import { MessageBubble } from "../message-bubble";
import type { ResolvedSender } from "../use-sender-lookup";

interface ChatTimelineRowsProps {
  timelineEntries: readonly ChatTimelineEntry[];
  virtualItems: readonly VirtualItem[];
  totalSize: number;
  measureElement: (node: Element | null) => void;
  thread: Thread;
  quoteHighlightId: string | null;
  lastOutgoingDeliveryKey: string | null;
  seenUids: string[] | undefined;
  mentionNames: readonly string[];
  primaryPollKeys: ReadonlyMap<number, string>;
  pollActivitySummaryByKey: ReadonlyMap<string, CollapsedPollActivityInfo>;
  pollCountByPollId: ReadonlyMap<number, number>;
  resolveSender: (msg: ChatMessage, thread: Thread) => ResolvedSender | null;
  resolveReplySenderName: (raw?: string | null) => string;
  jumpToQuoted: (msg: ChatMessage) => void;
  jumpToMessageKey: (key: string) => void;
  onOpenSeenStatus: (msg: ChatMessage) => void;
  msgRefs: MutableRefObject<Record<string, HTMLDivElement | null>>;
}

export function ChatTimelineRows({
  timelineEntries,
  virtualItems,
  totalSize,
  measureElement,
  thread,
  quoteHighlightId,
  lastOutgoingDeliveryKey,
  seenUids,
  mentionNames,
  primaryPollKeys,
  pollActivitySummaryByKey,
  pollCountByPollId,
  resolveSender,
  resolveReplySenderName,
  jumpToQuoted,
  jumpToMessageKey,
  onOpenSeenStatus,
  msgRefs,
}: ChatTimelineRowsProps) {
  if (timelineEntries.length === 0) return null;

  return (
    <div className="relative w-full" style={{ height: `${totalSize}px` }}>
      {virtualItems.map((virtualRow) => {
        const entry = timelineEntries[virtualRow.index];
        if (!entry) return null;

        if (entry.kind === "album" || entry.kind === "sticker_group") {
          const first = entry.items[0];
          if (!first) return null;
          const highlighted = entry.items.some((item) => item.msgKey === quoteHighlightId);
          const senderInfo = !first.msg.is_outgoing ? resolveSender(first.msg, thread) : null;
          const hasLastOutgoingDelivery = entry.items.some(
            (item) => item.msgKey === lastOutgoingDeliveryKey,
          );
          return (
            <div
              key={virtualRow.key}
              data-index={virtualRow.index}
              ref={measureElement}
              style={{
                position: "absolute",
                top: 0,
                left: 0,
                width: "100%",
                transform: `translateY(${virtualRow.start}px)`,
              }}
              className={cn(
                "flex min-w-0 flex-col pb-0.5",
                entry.isGroupedWithPrev ? "pt-0.5" : "pt-2",
              )}
            >
              {entry.showDivider ? <DateDivider ts={first.msg.ts} /> : null}
              <MessageBubble
                msg={first.msg}
                msgKey={first.msgKey}
                albumItems={entry.kind === "album" ? entry.items : undefined}
                stickerItems={entry.kind === "sticker_group" ? entry.items : undefined}
                thread={thread}
                isGroupedWithPrev={entry.isGroupedWithPrev}
                highlighted={highlighted}
                senderInfo={senderInfo}
                mentionNames={mentionNames}
                jumpToQuoted={jumpToQuoted}
                resolveReplySenderName={resolveReplySenderName}
                showDeliveryBadge={hasLastOutgoingDelivery}
                seenUids={hasLastOutgoingDelivery ? seenUids : undefined}
                onOpenSeenStatus={() => onOpenSeenStatus(first.msg)}
                setRef={(el) => {
                  for (const item of entry.items) {
                    msgRefs.current[item.msgKey] = el;
                  }
                }}
              />
            </div>
          );
        }

        const { msg, msgKey, showDivider, isGroupedWithPrev } = entry;
        const pollSummary = pollActivitySummaryByKey.get(msgKey);
        const highlighted = quoteHighlightId === msgKey;
        const senderInfo = !msg.is_outgoing ? resolveSender(msg, thread) : null;
        const msgPollId = extractPollIdFromMessage(msg);
        const primaryKey = msgPollId !== null ? primaryPollKeys.get(msgPollId) : undefined;
        const isPollActivityOnly = Boolean(primaryKey && primaryKey !== msgKey);

        return (
          <div
            key={virtualRow.key}
            data-index={virtualRow.index}
            ref={measureElement}
            style={{
              position: "absolute",
              top: 0,
              left: 0,
              width: "100%",
              transform: `translateY(${virtualRow.start}px)`,
            }}
            className={cn("flex min-w-0 flex-col pb-0.5", isGroupedWithPrev ? "pt-0.5" : "pt-2")}
          >
            {showDivider ? <DateDivider ts={msg.ts} /> : null}
            <MessageBubble
              msg={msg}
              msgKey={msgKey}
              thread={thread}
              isGroupedWithPrev={isGroupedWithPrev}
              highlighted={highlighted}
              senderInfo={senderInfo}
              mentionNames={mentionNames}
              jumpToQuoted={jumpToQuoted}
              resolveReplySenderName={resolveReplySenderName}
              showDeliveryBadge={msgKey === lastOutgoingDeliveryKey}
              seenUids={msgKey === lastOutgoingDeliveryKey ? seenUids : undefined}
              onOpenSeenStatus={() => onOpenSeenStatus(msg)}
              isPollActivityOnly={isPollActivityOnly}
              pollCollapsedCount={pollSummary?.count ?? 1}
              pollCollapsedMultipleActors={pollSummary?.multipleActors ?? false}
              pollRevisionCount={msgPollId !== null ? (pollCountByPollId.get(msgPollId) ?? 1) : 1}
              onJumpToPrimaryPoll={primaryKey ? () => jumpToMessageKey(primaryKey) : undefined}
              setRef={(el) => {
                msgRefs.current[msgKey] = el;
              }}
            />
          </div>
        );
      })}
    </div>
  );
}
