import {
  AlarmClock,
  BarChart3,
  ChevronRight,
  Lock,
  Pin,
  PinOff,
  StickyNote,
  Trash2,
} from "lucide-react";
import {
  canManageGroupBoardItem,
  extractPollIdFromBoardTopic,
  formatBoardTimestamp,
} from "@/shared/domain/board";
import type {
  BoardTopic,
  PinnedTopicEntry,
  PollDetail,
  Thread,
} from "@/shared/types/ipc.generated";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";

interface BoardPollsTabProps {
  polls: readonly BoardTopic[];
  pollsById: Record<number, PollDetail>;
  permCtx: { currentUserUin: string; thread: Thread };
  pending: boolean;
  onTogglePin: (topic: BoardTopic) => void;
  onRemove: (topicId: string) => void;
  onSelectPoll: (pollId: number) => void;
}

export function BoardPollsTab({
  polls,
  pollsById,
  permCtx,
  pending,
  onTogglePin,
  onRemove,
  onSelectPoll,
}: BoardPollsTabProps) {
  if (polls.length === 0) {
    return <p className="py-6 text-center text-xs text-muted-foreground">Chưa có bình chọn nào</p>;
  }

  return (
    <div className="flex flex-col gap-2">
      {polls.map((pollTopic) => {
        const pollId = extractPollIdFromBoardTopic(pollTopic);
        const detail = pollId ? pollsById[pollId] : undefined;
        const canEdit = canManageGroupBoardItem(pollTopic, permCtx);
        const isClosed = detail
          ? detail.is_closed || (detail.expired_time > 0 && detail.expired_time <= Date.now())
          : false;
        const question = detail?.question || pollTopic.title || "Bình chọn trong nhóm";
        const tsMs =
          pollTopic.created_at > 0 && pollTopic.created_at < 10_000_000_000
            ? pollTopic.created_at * 1000
            : pollTopic.created_at;

        return (
          <div
            key={pollTopic.topic_id}
            className="flex flex-col gap-1.5 rounded-md border border-border bg-muted/20 p-2.5"
          >
            <div className="flex items-start justify-between gap-2">
              <div className="flex min-w-0 items-start gap-2">
                <BarChart3
                  className="mt-0.5 h-3.5 w-3.5 shrink-0 text-primary"
                  aria-hidden="true"
                />
                <div className="flex min-w-0 flex-1 flex-col gap-1">
                  <p className="text-xs font-medium wrap-break-word text-foreground">{question}</p>
                  {detail ? (
                    <div className="flex flex-wrap items-center gap-1.5 text-[11px] text-muted-foreground tabular-nums">
                      <Badge
                        variant={isClosed ? "secondary" : "outline"}
                        className="h-4 px-1.5 text-[10px]"
                      >
                        {isClosed ? (
                          <span className="inline-flex items-center gap-0.5">
                            <Lock className="h-2.5 w-2.5" aria-hidden="true" />
                            Đã khóa
                          </span>
                        ) : (
                          "Đang mở"
                        )}
                      </Badge>
                      <span>{detail.total_votes} lượt chọn</span>
                      <span>· {detail.options.length} phương án</span>
                    </div>
                  ) : tsMs > 0 ? (
                    <span className="text-[11px] text-muted-foreground tabular-nums">
                      {formatBoardTimestamp(tsMs)}
                    </span>
                  ) : null}
                </div>
              </div>
              {canEdit ? (
                <div className="flex shrink-0 items-center gap-0.5">
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-xs"
                    aria-label={pollTopic.is_pinned ? "Bỏ ghim bình chọn" : "Ghim bình chọn"}
                    disabled={pending}
                    onClick={() => onTogglePin(pollTopic)}
                  >
                    {pollTopic.is_pinned ? (
                      <PinOff className="h-3 w-3" aria-hidden="true" />
                    ) : (
                      <Pin className="h-3 w-3" aria-hidden="true" />
                    )}
                  </Button>
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-xs"
                    aria-label="Xóa bình chọn khỏi bảng tin"
                    disabled={pending}
                    onClick={() => onRemove(pollTopic.topic_id)}
                  >
                    <Trash2 className="h-3 w-3" aria-hidden="true" />
                  </Button>
                </div>
              ) : null}
            </div>
            {pollId ? (
              <Button
                type="button"
                variant="link"
                size="xs"
                onClick={() => onSelectPoll(pollId)}
                className="h-auto w-fit gap-0.5 px-0 py-0 text-[11px] font-medium text-primary"
              >
                Xem và bình chọn
                <ChevronRight className="h-3 w-3" aria-hidden="true" />
              </Button>
            ) : null}
          </div>
        );
      })}
    </div>
  );
}

interface BoardPinnedTabProps {
  pinnedTopics: readonly PinnedTopicEntry[];
  canManagePins: boolean;
  pending: boolean;
  onSelectPoll: (pollId: number) => void;
  onOpenReminderDetail: (topicId: string) => void;
  onUnpin: (topicId: string) => void;
}

export function BoardPinnedTab({
  pinnedTopics,
  canManagePins,
  pending,
  onSelectPoll,
  onOpenReminderDetail,
  onUnpin,
}: BoardPinnedTabProps) {
  if (pinnedTopics.length === 0) {
    return <p className="py-6 text-center text-xs text-muted-foreground">Chưa có mục ghim nào</p>;
  }

  return (
    <div className="flex flex-col gap-2">
      {pinnedTopics.map((entry) => {
        const pollId = entry.kind === "poll" ? extractPollIdFromBoardTopic(entry) : null;
        return (
          <div
            key={entry.topic_id}
            className="flex items-start justify-between gap-2 rounded-md border border-border bg-muted/20 p-2.5"
          >
            <div className="flex min-w-0 flex-1 items-start gap-2">
              {entry.kind === "poll" ? (
                <BarChart3
                  className="mt-0.5 h-3.5 w-3.5 shrink-0 text-primary"
                  aria-hidden="true"
                />
              ) : entry.kind === "reminder" ? (
                <AlarmClock
                  className="mt-0.5 h-3.5 w-3.5 shrink-0 text-primary"
                  aria-hidden="true"
                />
              ) : entry.kind === "note" ? (
                <StickyNote
                  className="mt-0.5 h-3.5 w-3.5 shrink-0 text-muted-foreground"
                  aria-hidden="true"
                />
              ) : (
                <Pin
                  className="mt-0.5 h-3.5 w-3.5 shrink-0 text-muted-foreground"
                  aria-hidden="true"
                />
              )}
              <div className="flex min-w-0 flex-1 flex-col gap-1">
                <p className="text-xs wrap-break-word text-foreground">{entry.title}</p>
                {entry.kind === "poll" && pollId ? (
                  <Button
                    type="button"
                    variant="link"
                    size="xs"
                    onClick={() => onSelectPoll(pollId)}
                    className="h-auto w-fit gap-0.5 px-0 py-0 text-[11px] font-medium text-primary"
                  >
                    Mở bình chọn
                    <ChevronRight className="h-3 w-3" aria-hidden="true" />
                  </Button>
                ) : entry.kind === "reminder" ? (
                  <Button
                    type="button"
                    variant="link"
                    size="xs"
                    onClick={() => onOpenReminderDetail(entry.topic_id)}
                    className="h-auto w-fit gap-0.5 px-0 py-0 text-[11px] font-medium text-primary"
                  >
                    Xem nhắc hẹn
                    <ChevronRight className="h-3 w-3" aria-hidden="true" />
                  </Button>
                ) : null}
              </div>
            </div>
            {canManagePins ? (
              <Button
                type="button"
                variant="ghost"
                size="icon-xs"
                aria-label="Bỏ ghim mục này"
                disabled={pending}
                onClick={() => onUnpin(entry.topic_id)}
              >
                <PinOff className="h-3 w-3" aria-hidden="true" />
              </Button>
            ) : null}
          </div>
        );
      })}
    </div>
  );
}
