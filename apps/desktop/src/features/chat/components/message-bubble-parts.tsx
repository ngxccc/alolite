import {
  AlarmClock,
  AlertCircle,
  Check,
  CheckCheck,
  Clock,
  Eye,
  Info,
  Minus,
  Pin,
  Star,
  StickyNote,
  Undo2,
} from "lucide-react";
import { cn } from "cn";
import {
  ANTI_PEEKING_BUBBLE_BLUR_CLASS,
  ANTI_PEEKING_ITEM_BLUR_CLASS,
} from "@/shared/domain/anti-peeking";
import type { ChatMessage, Thread } from "@/shared/types/ipc.generated";
import type { classifyMessageBubble } from "@/shared/domain/messages";

type RichCardModel = Extract<
  ReturnType<typeof classifyMessageBubble>,
  { kind: "rich_card" }
>["card"];
type InfoChatCard = Extract<RichCardModel, { kind: "info_chat" }>;
type ECard = Extract<RichCardModel, { kind: "e_card" }>;
import { Button } from "@/shared/ui/button";
import { ContextMenu, ContextMenuTrigger } from "@/shared/ui/context-menu";
import { UserAvatar } from "@/shared/ui/user-avatar";
import { PollCard } from "@/shared/components/poll-card";
import { useChatStore, useUIStore } from "@/stores";
import { MessageContextMenu } from "./message-actions";
import { MessageReactionsChip } from "./message-reactions";
import { ReminderChatCard } from "./reminder-chat-card";

interface SelectableBubbleRowProps {
  checked: boolean | "mixed";
  ariaLabel: string;
  indicatorTopClass: string;
  onToggle: () => void;
  children: React.ReactNode;
}

export function SelectableBubbleRow({
  checked,
  ariaLabel,
  indicatorTopClass,
  onToggle,
  children,
}: SelectableBubbleRowProps) {
  const isHighlighted = checked === true || checked === "mixed";
  return (
    <div
      role="checkbox"
      aria-checked={checked}
      aria-label={ariaLabel}
      tabIndex={0}
      onClick={onToggle}
      onKeyDown={(e) => {
        if (e.key === " " || e.key === "Enter") {
          e.preventDefault();
          onToggle();
        }
      }}
      className={cn(
        "flex w-full cursor-pointer items-start gap-2.5 rounded-lg px-1.5 py-1 transition-colors focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-1 focus-visible:outline-none",
        isHighlighted ? "bg-primary/10" : "hover:bg-accent/40",
      )}
    >
      <span
        aria-hidden="true"
        className={cn(
          indicatorTopClass,
          "flex h-5 w-5 shrink-0 items-center justify-center rounded-full border transition-colors",
          isHighlighted
            ? "border-primary bg-primary text-primary-foreground"
            : "border-muted-foreground/40 bg-background",
        )}
      >
        {checked === true ? (
          <Check className="h-3 w-3" />
        ) : checked === "mixed" ? (
          <Minus className="h-3 w-3" />
        ) : null}
      </span>
      <div inert className="pointer-events-none flex min-w-0 flex-1 flex-col">
        {children}
      </div>
    </div>
  );
}

export function DeliveryStatusIcon({
  delivery,
  label,
}: {
  delivery: ChatMessage["delivery"];
  label: string;
}) {
  const cleanLabel = label.replace(/^·\s*/, "");
  let icon: React.ReactNode;
  if (delivery === "Read" || (delivery as string) === "seen") {
    icon = <Eye className="h-3 w-3 opacity-95" aria-hidden="true" />;
  } else if (delivery === "Delivered" || (delivery as string) === "delivered") {
    icon = <CheckCheck className="h-3 w-3 opacity-70" aria-hidden="true" />;
  } else if (delivery === "ServerAccepted" || (delivery as string) === "sent") {
    icon = <Check className="h-3 w-3 opacity-65" aria-hidden="true" />;
  } else if (delivery === "Pending") {
    icon = <Clock className="h-3 w-3 opacity-60" aria-hidden="true" />;
  } else {
    icon = <AlertCircle className="h-3 w-3 text-destructive" aria-hidden="true" />;
  }
  return (
    <span className="inline-flex items-center" title={cleanLabel} aria-label={cleanLabel}>
      {icon}
    </span>
  );
}

export function BubbleTimestampBadges({
  isPreservedRecalled,
  isPinned,
  isStarred,
  showDeliveryIcon,
  delivery,
  deliveryLabel,
}: {
  isPreservedRecalled: boolean;
  isPinned: boolean;
  isStarred: boolean;
  showDeliveryIcon: boolean;
  delivery: ChatMessage["delivery"];
  deliveryLabel?: string | null;
}) {
  return (
    <>
      {isPreservedRecalled ? (
        <span className="inline-flex items-center gap-1 rounded-sm bg-muted/70 px-1.5 py-0.5 text-[10px] font-medium text-muted-foreground">
          <Undo2 className="h-2.5 w-2.5" aria-hidden="true" />
          Đã thu hồi
        </span>
      ) : null}
      {isPinned ? <Pin className="h-3 w-3 text-primary" aria-label="Tin nhắn đã ghim" /> : null}
      {isStarred ? <Star className="h-3 w-3 text-warning" /> : null}
      {showDeliveryIcon && deliveryLabel ? (
        <DeliveryStatusIcon delivery={delivery} label={deliveryLabel} />
      ) : null}
    </>
  );
}

export interface SeenViewer {
  id: string;
  name: string;
  avatar: string | null;
}

export function SeenStatusAvatars({
  thread,
  groupSeenViewers,
  onOpenSeenStatus,
}: {
  thread: Thread;
  groupSeenViewers: readonly SeenViewer[];
  onOpenSeenStatus?: () => void;
}) {
  if (thread.is_group) {
    return (
      <div className="mt-1 flex justify-end pr-0.5">
        <Button
          type="button"
          variant="ghost"
          size="sm"
          onClick={onOpenSeenStatus}
          className="h-auto gap-0.5 rounded-full px-1 py-0.5 hover:bg-muted/60"
          title={`Đã xem: ${groupSeenViewers.map((v) => v.name).join(", ")}`}
          aria-label={`Đã xem bởi ${groupSeenViewers.length} người`}
        >
          {groupSeenViewers.slice(0, 5).map((viewer) => (
            <UserAvatar
              key={viewer.id}
              id={viewer.id}
              name={viewer.name}
              avatarUrl={viewer.avatar}
              size={16}
              className="ring-1 ring-background"
            />
          ))}
          {groupSeenViewers.length > 5 ? (
            <span className="ml-0.5 text-[10px] font-medium text-muted-foreground tabular-nums">
              +{groupSeenViewers.length - 5}
            </span>
          ) : null}
        </Button>
      </div>
    );
  }
  return (
    <div className="mt-1 flex justify-end pr-0.5" title="Đã xem" aria-label="Đã xem">
      <UserAvatar id={thread.id} name={thread.name} avatarUrl={thread.avatar} size={16} />
    </div>
  );
}

export function InfoChatPill({
  card,
  highlighted,
  antiPeekingActive,
  setRef,
}: {
  card: InfoChatCard;
  highlighted: boolean;
  antiPeekingActive: boolean;
  setRef: (el: HTMLDivElement | null) => void;
}) {
  const titleText = card.title || card.description || "Thông báo hội thoại";
  const isBoardNotification =
    /ghi chú|nhắc hẹn/i.test(titleText) ||
    card.actions.some((a) => a.action_id === "action.open.reminder");
  return (
    <div
      ref={setRef}
      tabIndex={antiPeekingActive ? 0 : undefined}
      className={cn(
        "my-1 flex w-full justify-center px-3",
        antiPeekingActive && ANTI_PEEKING_ITEM_BLUR_CLASS,
      )}
    >
      <div
        className={cn(
          "inline-flex max-w-md flex-wrap items-center justify-center gap-1.5 rounded-full border border-border/60 bg-muted/60 px-3.5 py-1 text-center text-xs text-muted-foreground",
          highlighted && "ring-2 ring-primary/60",
        )}
      >
        {/ghi chú/i.test(titleText) ? (
          <StickyNote className="h-3.5 w-3.5 shrink-0 text-primary" aria-hidden="true" />
        ) : /nhắc hẹn/i.test(titleText) ? (
          <AlarmClock className="h-3.5 w-3.5 shrink-0 text-destructive" aria-hidden="true" />
        ) : (
          <Info className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
        )}
        <span>{titleText}</span>
        {isBoardNotification ? (
          <Button
            type="button"
            variant="link"
            size="xs"
            onClick={() => {
              if (!useChatStore.getState().infoDrawerOpen) {
                useChatStore.getState().toggleInfoDrawer();
              }
              useUIStore.getState().setInfoDrawerView("board");
            }}
            className="h-auto px-0 py-0 text-xs font-medium"
          >
            Xem
          </Button>
        ) : null}
      </div>
    </div>
  );
}

interface CenteredCardBubbleProps {
  msg: ChatMessage;
  msgKey: string;
  thread: Thread;
  highlighted: boolean;
  antiPeekingActive: boolean;
  selectionMode: boolean;
  selectionChecked: boolean | "mixed";
  onToggleSelection: () => void;
  onSelectReaction: (reaction: string) => void;
  onOpenSeenStatus?: () => void;
  setRef: (el: HTMLDivElement | null) => void;
}

export function CenteredReminderBubble({
  card,
  msg,
  msgKey,
  thread,
  highlighted,
  antiPeekingActive,
  selectionMode,
  selectionChecked,
  onToggleSelection,
  onSelectReaction,
  onOpenSeenStatus,
  setRef,
}: CenteredCardBubbleProps & { card: ECard }) {
  const centeredReminder = (
    <div ref={setRef} className="my-1.5 flex w-full flex-col items-center px-3">
      <div
        tabIndex={antiPeekingActive ? 0 : undefined}
        className={cn(
          "w-full max-w-sm rounded-xl border border-border bg-card text-card-foreground shadow-xs",
          highlighted && "ring-2 ring-primary/60",
          antiPeekingActive && ANTI_PEEKING_BUBBLE_BLUR_CLASS,
        )}
      >
        <ReminderChatCard card={card} thread={thread} />
      </div>
      <MessageReactionsChip reactions={msg.reactions} isOutgoing={false} />
    </div>
  );
  const renderedReminder = (
    <ContextMenu>
      <ContextMenuTrigger render={centeredReminder} />
      <MessageContextMenu
        msg={msg}
        msgKey={msgKey}
        thread={thread}
        onSelectReaction={onSelectReaction}
        onViewSeenStatus={onOpenSeenStatus}
      />
    </ContextMenu>
  );
  if (!selectionMode) return renderedReminder;
  return (
    <SelectableBubbleRow
      checked={selectionChecked}
      ariaLabel={selectionChecked === true ? "Bỏ chọn nhắc hẹn" : "Chọn nhắc hẹn"}
      indicatorTopClass="mt-3"
      onToggle={onToggleSelection}
    >
      {renderedReminder}
    </SelectableBubbleRow>
  );
}

export function CenteredPollBubble({
  pollId,
  senderName,
  pollRevisionCount,
  isPreservedRecalled,
  msg,
  msgKey,
  thread,
  highlighted,
  antiPeekingActive,
  selectionMode,
  selectionChecked,
  onToggleSelection,
  onSelectReaction,
  onOpenSeenStatus,
  setRef,
}: CenteredCardBubbleProps & {
  pollId: number | null;
  senderName: string;
  pollRevisionCount: number;
  isPreservedRecalled: boolean;
}) {
  const centeredPoll = (
    <div ref={setRef} className="my-1.5 flex w-full flex-col items-center px-3">
      <div
        tabIndex={antiPeekingActive ? 0 : undefined}
        className={cn(
          "w-full max-w-sm rounded-xl border border-border bg-card px-4 py-3 text-card-foreground shadow-xs",
          highlighted && "ring-2 ring-primary/60",
          antiPeekingActive && ANTI_PEEKING_BUBBLE_BLUR_CLASS,
        )}
      >
        {isPreservedRecalled ? (
          <div className="mb-1.5 inline-flex items-center gap-1 rounded-sm border border-border bg-muted/60 px-1.5 py-0.5 text-[11px] font-medium text-muted-foreground select-none">
            <Undo2 className="h-3 w-3" aria-hidden="true" />
            <span>Đã thu hồi</span>
          </div>
        ) : null}
        <PollCard
          key={pollId ?? "none"}
          msg={msg}
          thread={thread}
          pollId={pollId}
          senderName={senderName}
          pollRevisionCount={pollRevisionCount}
        />
      </div>
      <MessageReactionsChip reactions={msg.reactions} isOutgoing={false} />
    </div>
  );
  const renderedPoll = (
    <ContextMenu>
      <ContextMenuTrigger render={centeredPoll} />
      <MessageContextMenu
        msg={msg}
        msgKey={msgKey}
        thread={thread}
        onSelectReaction={onSelectReaction}
        onViewSeenStatus={onOpenSeenStatus}
      />
    </ContextMenu>
  );
  if (!selectionMode) return renderedPoll;
  return (
    <SelectableBubbleRow
      checked={selectionChecked}
      ariaLabel={selectionChecked === true ? "Bỏ chọn bình chọn" : "Chọn bình chọn"}
      indicatorTopClass="mt-3"
      onToggle={onToggleSelection}
    >
      {renderedPoll}
    </SelectableBubbleRow>
  );
}
