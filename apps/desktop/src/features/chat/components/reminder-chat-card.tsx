import { useEffect, useState } from "react";
import { Check, ChevronRight, Clock, HelpCircle, X } from "lucide-react";
import { fetchGroupBoardOnce, respondToReminder, saveGroupTopic } from "@/shared/commands/board";
import { canRsvpGroupReminder, formatReminderRelativeTime } from "@/shared/domain/board";
import type { BoardTopic, ECardPayload, Thread } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { useBoardStore } from "@/stores/use-board-store";
import { useChatStore, useUIStore } from "@/stores";
import { BoardItemDialog } from "@/shared/components/board-item-dialog";
import { ReminderCalendarBadge } from "@/shared/components/reminder-calendar-badge";
import { ReminderDetailDialog } from "@/shared/components/reminder-detail-dialog";
import { ReminderRsvpDropdown } from "@/shared/components/reminder-rsvp-dropdown";

export function isReminderECard(card: ECardPayload): boolean {
  return card.actions.some((act) => act.action_id === "action.open.reminder");
}

function parseActionReminderMeta(card: ECardPayload): {
  eventId: string | null;
  startTime: number | null;
} {
  const act = card.actions.find((a) => a.action_id === "action.open.reminder");
  if (act?.data) {
    try {
      const raw = JSON.parse(act.data) as Record<string, unknown>;
      const eventIdRaw =
        raw.eventId ?? raw.event_id ?? raw.topicId ?? raw.topic_id ?? raw.reminderId ?? raw.id;
      const eventId =
        typeof eventIdRaw === "string" || typeof eventIdRaw === "number"
          ? String(eventIdRaw)
          : null;
      const stRaw = raw.startTime ?? raw.start_time;
      const stNum = typeof stRaw === "number" ? stRaw : Number(stRaw);
      const startTime = Number.isFinite(stNum) && stNum > 0 ? stNum : null;
      if (eventId || startTime) {
        return { eventId, startTime };
      }
    } catch {
      // Fall through to description parsing.
    }
  }
  return { eventId: null, startTime: parseVietnameseDateDescription(card.description) };
}

function parseVietnameseDateDescription(desc: string): number | null {
  const match = desc.match(
    /(\d{1,2})\s+tháng\s+(\d{1,2})(?:\s+năm\s+(\d{4}))?\s+lúc\s+(\d{1,2}):(\d{2})/i,
  );
  if (!match) return null;
  const day = Number(match[1]);
  const month = Number(match[2]);
  const year = match[3] ? Number(match[3]) : new Date().getFullYear();
  const hour = Number(match[4]);
  const minute = Number(match[5]);
  if (
    !Number.isInteger(day) ||
    !Number.isInteger(month) ||
    !Number.isInteger(year) ||
    !Number.isInteger(hour) ||
    !Number.isInteger(minute)
  ) {
    return null;
  }
  const d = new Date(year, month - 1, day, hour, minute, 0, 0);
  const ts = d.getTime();
  return Number.isFinite(ts) && ts > 0 ? ts : null;
}

function cleanReminderTitle(title: string): string {
  return title.replace(/^⏰\s*/, "").trim() || "Nhắc hẹn";
}

interface ReminderChatCardProps {
  card: ECardPayload;
  thread: Thread;
}

export function ReminderChatCard({ card, thread }: ReminderChatCardProps) {
  const [detailOpen, setDetailOpen] = useState(false);
  const [editOpen, setEditOpen] = useState(false);
  const [editingTopic, setEditingTopic] = useState<BoardTopic | null>(null);

  const boardState = useBoardStore((s) => s.groupBoardByThread[thread.id]);
  const pending = useBoardStore((s) => Boolean(s.pendingByScope[thread.id]));

  const cleanTitle = cleanReminderTitle(card.title);
  const { eventId: metaEventId, startTime: metaStartTime } = parseActionReminderMeta(card);

  useEffect(() => {
    if (thread.is_group && !boardState?.loaded) {
      void fetchGroupBoardOnce(thread.id);
    }
  }, [thread.id, thread.is_group, boardState?.loaded]);

  const reminderTopics = (boardState?.topics ?? []).filter((t) => t.kind === "reminder");
  const matchedTopic =
    (metaEventId ? reminderTopics.find((t) => t.topic_id === metaEventId) : undefined) ??
    (metaStartTime
      ? reminderTopics.find(
          (t) =>
            cleanReminderTitle(t.title) === cleanTitle &&
            Math.abs(t.start_time - metaStartTime) <= 60_000,
        )
      : undefined) ??
    reminderTopics.find((t) => cleanReminderTitle(t.title) === cleanTitle) ??
    null;

  const eventId = matchedTopic?.topic_id ?? metaEventId;
  const startTime = matchedTopic?.start_time ?? metaStartTime ?? 0;
  const canRsvp = matchedTopic ? canRsvpGroupReminder(matchedTopic) : Boolean(eventId);
  const myResponse = matchedTopic?.my_response ?? 0;
  const acceptCount = matchedTopic?.accept_count ?? 0;

  const handleOpenReminder = () => {
    if (matchedTopic) {
      setDetailOpen(true);
      return;
    }
    if (!useChatStore.getState().infoDrawerOpen) {
      useChatStore.getState().toggleInfoDrawer();
    }
    useUIStore.getState().setInfoDrawerView("board");
  };

  const handleRespond = async (responseType: 1 | 2) => {
    if (!eventId) return;
    try {
      await respondToReminder(thread.id, eventId, responseType);
    } catch {
      return;
    }
  };

  const rsvpLabel =
    myResponse === 1
      ? "Bạn đã phản hồi: Tham gia."
      : myResponse === 2
        ? "Bạn đã phản hồi: Từ chối."
        : "Bạn chưa phản hồi.";

  return (
    <>
      <div className="flex flex-col gap-2.5 p-3">
        <Button
          type="button"
          variant="ghost"
          onClick={handleOpenReminder}
          className="flex h-auto w-full items-start justify-start gap-3 rounded-md p-0 text-left hover:bg-transparent"
        >
          <ReminderCalendarBadge ms={startTime} size="sm" />
          <div className="flex min-w-0 flex-1 flex-col gap-1">
            <p className="text-sm font-semibold wrap-break-word text-foreground">{cleanTitle}</p>
            <div className="flex items-center gap-1.5 text-xs text-muted-foreground tabular-nums">
              <Clock className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
              <span className="truncate">
                {startTime > 0 ? formatReminderRelativeTime(startTime) : card.description}
              </span>
            </div>
            <span className="inline-flex items-center gap-0.5 text-xs font-medium text-primary tabular-nums">
              {matchedTopic ? `${acceptCount} người tham gia` : "Xem nhắc hẹn"}
              <ChevronRight className="h-3.5 w-3.5" aria-hidden="true" />
            </span>
          </div>
        </Button>

        {canRsvp && eventId ? (
          <div className="flex items-center justify-between gap-2 rounded-md border border-border bg-muted/30 px-3 py-1.5">
            <div className="flex min-w-0 items-center gap-1.5 text-xs text-foreground">
              {myResponse === 1 ? (
                <Check className="h-3.5 w-3.5 shrink-0 text-primary" aria-hidden="true" />
              ) : myResponse === 2 ? (
                <X className="h-3.5 w-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
              ) : (
                <HelpCircle
                  className="h-3.5 w-3.5 shrink-0 text-muted-foreground"
                  aria-hidden="true"
                />
              )}
              <span className="truncate">{rsvpLabel}</span>
            </div>
            <ReminderRsvpDropdown
              myResponse={myResponse}
              pending={pending}
              onRespond={handleRespond}
            />
          </div>
        ) : null}
      </div>

      <ReminderDetailDialog
        open={detailOpen}
        onOpenChange={setDetailOpen}
        topic={matchedTopic}
        thread={thread}
        boardVersion={boardState?.boardVersion ?? 0}
        onEdit={(topic) => {
          setEditingTopic(topic);
          setEditOpen(true);
        }}
      />

      <BoardItemDialog
        open={editOpen}
        onOpenChange={setEditOpen}
        groupId={thread.id}
        initialKind="reminder"
        editingTopic={editingTopic}
        pending={pending}
        onSubmit={saveGroupTopic}
      />
    </>
  );
}
