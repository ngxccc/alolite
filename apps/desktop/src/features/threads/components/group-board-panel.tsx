import { useEffect, useState } from "react";
import {
  AlarmClock,
  BarChart3,
  Check,
  ChevronLeft,
  ChevronRight,
  Clock,
  HelpCircle,
  Lock,
  Pencil,
  Pin,
  PinOff,
  Plus,
  RefreshCw,
  StickyNote,
  Trash2,
  X,
} from "lucide-react";
import { fetchPollDetailOnce } from "@/shared/commands";
import {
  fetchGroupBoardOnce,
  removeGroupTopic,
  respondToReminder,
  saveGroupTopic,
  updateGroupPins,
} from "@/shared/commands/board";
import {
  canManageGroupBoardItem,
  canRsvpGroupReminder,
  canViewGroupBoardItem,
  extractPollIdFromBoardTopic,
  formatBoardTimestamp,
  formatReminderRelativeTime,
  isGroupOwnerOrAdmin,
} from "@/shared/domain/board";
import type { BoardTopic, ChatMessage, Thread } from "@/shared/types/ipc.generated";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/shared/ui/dialog";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/shared/ui/tabs";
import { cn } from "cn";
import { useAuthStore, usePollStore, useUIStore } from "@/stores";
import { useBoardStore } from "@/stores/use-board-store";
import type { GroupBoardTab } from "@/stores/types";
import { CreatePollDialog } from "@/shared/components/create-poll-dialog";
import { PollCard } from "@/shared/components/poll-card";
import { BoardItemDialog } from "@/shared/components/board-item-dialog";
import { ReminderCalendarBadge } from "@/shared/components/reminder-calendar-badge";
import { ReminderDetailDialog } from "@/shared/components/reminder-detail-dialog";
import { ReminderRsvpDropdown } from "@/shared/components/reminder-rsvp-dropdown";

interface GroupBoardPanelProps {
  thread: Thread;
  onBack: () => void;
}

function makeSyntheticPollMessage(
  pollId: number,
  question: string,
  creatorId: string,
): ChatMessage {
  return {
    id: `board_poll_${pollId}`,
    kind: "poll",
    sender: "",
    sender_id: creatorId || null,
    text: question,
    time: "",
    is_outgoing: false,
    ts: 0,
    reactions: [],
    reaction_summaries: [],
    reaction_snapshot: false,
    reaction_authoritative_snapshot: false,
    reaction_versions: {},
    client_message_id: "",
    is_pinned: false,
    is_starred: false,
    is_recalled: false,
    poll_id: pollId,
    resolved_mention_uids: {},
    wire_ref: {},
    unread_policy: { params_ext_present: false },
    delivery: "Unknown",
  };
}

export function GroupBoardPanel({ thread, onBack }: GroupBoardPanelProps) {
  const activeTab = useUIStore((s) => s.groupBoardTab);
  const setActiveTab = useUIStore((s) => s.setGroupBoardTab);
  const [dialogOpen, setDialogOpen] = useState(false);
  const [dialogKind, setDialogKind] = useState<"note" | "reminder">("note");
  const [pollDialogOpen, setPollDialogOpen] = useState(false);
  const [selectedPollId, setSelectedPollId] = useState<number | null>(null);
  const [editingTopic, setEditingTopic] = useState<BoardTopic | null>(null);
  const [detailTopicId, setDetailTopicId] = useState<string | null>(null);

  const currentUserUin = useAuthStore((s) => s.uin);
  const pollsById = usePollStore((s) => s.pollsById);
  const boardState = useBoardStore((s) => s.groupBoardByThread[thread.id]);
  const loading = useBoardStore((s) => Boolean(s.loadingByScope[thread.id]));
  const pending = useBoardStore((s) => Boolean(s.pendingByScope[thread.id]));
  const lastError = useBoardStore((s) => s.lastErrorByScope[thread.id] ?? null);

  useEffect(() => {
    if (!boardState?.loaded) {
      void fetchGroupBoardOnce(thread.id);
    }
  }, [boardState?.loaded, thread.id]);

  const permCtx = { currentUserUin, thread };
  const canManagePins = isGroupOwnerOrAdmin(permCtx);
  const visibleTopics = (boardState?.topics ?? []).filter((item) =>
    canViewGroupBoardItem(item, currentUserUin),
  );
  const notes = visibleTopics.filter((item) => item.kind === "note");
  const reminders = visibleTopics.filter((item) => item.kind === "reminder");
  const polls = visibleTopics.filter((item) => item.kind === "poll");
  const pinnedTopics = boardState?.pinnedTopics ?? [];
  const boardVersion = boardState?.boardVersion ?? 0;

  useEffect(() => {
    if (activeTab !== "polls") return;
    for (const item of polls) {
      const pollId = extractPollIdFromBoardTopic(item);
      if (pollId && !pollsById[pollId]) {
        void fetchPollDetailOnce(pollId);
      }
    }
  }, [activeTab, polls, pollsById]);

  const openCreateDialog = (kind: "note" | "reminder") => {
    setEditingTopic(null);
    setDialogKind(kind);
    setDialogOpen(true);
  };

  const openEditDialog = (topic: BoardTopic) => {
    setEditingTopic(topic);
    setDialogKind(topic.kind === "reminder" ? "reminder" : "note");
    setDialogOpen(true);
  };

  const handleTogglePin = async (topic: BoardTopic) => {
    try {
      if (topic.is_pinned) {
        await updateGroupPins({
          group_id: thread.id,
          action: { op: "unpin", topic_id: topic.topic_id, board_version: boardVersion },
        });
      } else {
        await updateGroupPins({
          group_id: thread.id,
          action: {
            op: "pin",
            topic_id: topic.topic_id,
            topic_type: topic.kind === "poll" ? 3 : 0,
          },
        });
      }
    } catch {
      return;
    }
  };

  const handleRemoveTopic = async (topicId: string) => {
    try {
      await removeGroupTopic(thread.id, topicId);
    } catch {
      return;
    }
  };

  const handleUnpinEntry = async (topicId: string) => {
    try {
      await updateGroupPins({
        group_id: thread.id,
        action: { op: "unpin", topic_id: topicId, board_version: boardVersion },
      });
    } catch {
      return;
    }
  };

  const detailTopic =
    detailTopicId !== null
      ? (visibleTopics.find((item) => item.topic_id === detailTopicId) ?? null)
      : null;

  const handleRespondReminder = async (topicId: string, responseType: 1 | 2) => {
    try {
      await respondToReminder(thread.id, topicId, responseType);
    } catch {
      return;
    }
  };

  return (
    <aside
      aria-label="Bảng tin nhóm"
      className="fixed inset-y-0 right-0 z-40 flex h-full w-75 shrink-0 flex-col border-l border-border bg-background/95 text-foreground shadow-xl backdrop-blur-xs lg:static lg:bg-muted/20 lg:shadow-none"
    >
      <div className="relative flex h-16 shrink-0 items-center justify-center border-b border-border px-4">
        <Button
          type="button"
          variant="ghost"
          size="icon-sm"
          aria-label="Quay lại thông tin hội thoại"
          onClick={onBack}
          className="absolute left-3 h-7 w-7 text-muted-foreground hover:bg-accent hover:text-foreground"
        >
          <ChevronLeft className="h-4.5 w-4.5" aria-hidden="true" />
        </Button>
        <span className="text-sm font-semibold text-foreground">Bảng tin nhóm</span>
        <Button
          type="button"
          variant="ghost"
          size="icon-sm"
          aria-label="Làm mới bảng tin nhóm"
          disabled={loading}
          onClick={() => void fetchGroupBoardOnce(thread.id, { force: true })}
          className="absolute right-3 h-7 w-7 text-muted-foreground hover:bg-accent hover:text-foreground"
        >
          <RefreshCw className={cn("h-4 w-4", loading && "animate-spin")} aria-hidden="true" />
        </Button>
      </div>

      <Tabs
        value={activeTab}
        onValueChange={(v) => setActiveTab(v as GroupBoardTab)}
        className="flex min-h-0 flex-1 flex-col"
      >
        <div className="border-b border-border px-2">
          <TabsList
            variant="line"
            className="flex h-auto w-full items-center justify-between gap-0 p-0"
          >
            {(
              [
                { value: "notes", label: "Ghi chú", count: notes.length },
                { value: "reminders", label: "Nhắc hẹn", count: reminders.length },
                { value: "polls", label: "Bình chọn", count: polls.length },
                { value: "pinned", label: "Ghim", count: pinnedTopics.length },
              ] satisfies readonly { value: GroupBoardTab; label: string; count: number }[]
            ).map((tab) => (
              <TabsTrigger
                key={tab.value}
                value={tab.value}
                className="flex-none gap-1 rounded-none px-1 py-2 text-[11px] font-medium whitespace-nowrap tabular-nums after:bg-primary group-data-[orientation=horizontal]/tabs:after:bottom-0"
              >
                <span>{tab.label}</span>
                <span className="text-[10px] text-muted-foreground">{tab.count}</span>
              </TabsTrigger>
            ))}
          </TabsList>
        </div>

        <div className="flex flex-1 flex-col gap-2.5 overflow-y-auto p-3">
          {activeTab !== "pinned" ? (
            <Button
              type="button"
              variant="outline"
              size="sm"
              className="w-full shrink-0 justify-center gap-1.5 text-xs"
              disabled={pending}
              onClick={() => {
                if (activeTab === "polls") {
                  setPollDialogOpen(true);
                } else {
                  openCreateDialog(activeTab === "reminders" ? "reminder" : "note");
                }
              }}
            >
              <Plus className="h-3.5 w-3.5" aria-hidden="true" />
              {activeTab === "reminders"
                ? "Tạo nhắc hẹn"
                : activeTab === "polls"
                  ? "Tạo bình chọn"
                  : "Tạo ghi chú"}
            </Button>
          ) : null}

          {lastError ? <p className="text-xs text-destructive">{lastError}</p> : null}

          {loading && !boardState?.loaded ? (
            <p className="py-6 text-center text-xs text-muted-foreground">Đang tải bảng tin...</p>
          ) : null}

          <TabsContent value="notes" className="mt-0">
            {notes.length === 0 ? (
              <p className="py-6 text-center text-xs text-muted-foreground">Chưa có ghi chú nào</p>
            ) : (
              <div className="flex flex-col gap-2">
                {notes.map((note) => {
                  const canEdit = canManageGroupBoardItem(note, permCtx);
                  return (
                    <div
                      key={note.topic_id}
                      className="flex flex-col gap-1.5 rounded-md border border-border bg-muted/20 p-2.5"
                    >
                      <div className="flex items-start justify-between gap-2">
                        <div className="flex min-w-0 items-start gap-2">
                          <StickyNote
                            className="mt-0.5 h-3.5 w-3.5 shrink-0 text-muted-foreground"
                            aria-hidden="true"
                          />
                          <p className="text-xs wrap-break-word text-foreground">{note.title}</p>
                        </div>
                        {canEdit ? (
                          <div className="flex shrink-0 items-center gap-0.5">
                            <Button
                              type="button"
                              variant="ghost"
                              size="icon-xs"
                              aria-label={note.is_pinned ? "Bỏ ghim ghi chú" : "Ghim ghi chú"}
                              disabled={pending}
                              onClick={() => void handleTogglePin(note)}
                            >
                              {note.is_pinned ? (
                                <PinOff className="h-3 w-3" aria-hidden="true" />
                              ) : (
                                <Pin className="h-3 w-3" aria-hidden="true" />
                              )}
                            </Button>
                            <Button
                              type="button"
                              variant="ghost"
                              size="icon-xs"
                              aria-label="Sửa ghi chú"
                              disabled={pending}
                              onClick={() => openEditDialog(note)}
                            >
                              <Pencil className="h-3 w-3" aria-hidden="true" />
                            </Button>
                            <Button
                              type="button"
                              variant="ghost"
                              size="icon-xs"
                              aria-label="Xóa ghi chú"
                              disabled={pending}
                              onClick={() => void handleRemoveTopic(note.topic_id)}
                            >
                              <Trash2 className="h-3 w-3" aria-hidden="true" />
                            </Button>
                          </div>
                        ) : null}
                      </div>
                      {note.updated_at > 0 || note.created_at > 0 ? (
                        <span className="text-[11px] text-muted-foreground tabular-nums">
                          {formatBoardTimestamp(note.updated_at || note.created_at)}
                        </span>
                      ) : null}
                    </div>
                  );
                })}
              </div>
            )}
          </TabsContent>

          <TabsContent value="reminders" className="mt-0">
            {reminders.length === 0 ? (
              <p className="py-6 text-center text-xs text-muted-foreground">Chưa có nhắc hẹn nào</p>
            ) : (
              <div className="flex flex-col gap-2">
                {reminders.map((rem) => {
                  const canRsvp = canRsvpGroupReminder(rem);
                  const rsvpLabel =
                    rem.my_response === 1
                      ? "Bạn đã phản hồi: Tham gia."
                      : rem.my_response === 2
                        ? "Bạn đã phản hồi: Từ chối."
                        : "Bạn chưa phản hồi.";
                  return (
                    <div
                      key={rem.topic_id}
                      className="flex flex-col gap-2 rounded-lg border border-border bg-card p-2.5 shadow-xs"
                    >
                      <Button
                        type="button"
                        variant="ghost"
                        onClick={() => setDetailTopicId(rem.topic_id)}
                        className="flex h-auto w-full items-start justify-start gap-2.5 rounded-md p-0.5 text-left hover:bg-transparent"
                      >
                        <ReminderCalendarBadge ms={rem.start_time} size="sm" />
                        <div className="flex min-w-0 flex-1 flex-col gap-1">
                          <p className="text-xs font-semibold wrap-break-word text-foreground">
                            {rem.title}
                          </p>
                          <div className="flex items-center gap-1 text-[11px] text-muted-foreground tabular-nums">
                            <Clock className="h-3 w-3 shrink-0" aria-hidden="true" />
                            <span className="truncate">
                              {formatReminderRelativeTime(rem.start_time)}
                            </span>
                          </div>
                          {canRsvp ? (
                            <span className="inline-flex items-center gap-0.5 text-[11px] font-medium text-primary tabular-nums">
                              {rem.accept_count} người tham gia
                              <ChevronRight className="h-3 w-3" aria-hidden="true" />
                            </span>
                          ) : (
                            <span className="text-[11px] text-muted-foreground">Chỉ mình tôi</span>
                          )}
                        </div>
                      </Button>

                      {canRsvp ? (
                        <div className="flex items-center justify-between gap-2 rounded-md border border-border bg-muted/30 px-2.5 py-1.5">
                          <div className="flex min-w-0 items-center gap-1.5 text-[11px] text-foreground">
                            {rem.my_response === 1 ? (
                              <Check className="h-3 w-3 shrink-0 text-primary" aria-hidden="true" />
                            ) : rem.my_response === 2 ? (
                              <X
                                className="h-3 w-3 shrink-0 text-muted-foreground"
                                aria-hidden="true"
                              />
                            ) : (
                              <HelpCircle
                                className="h-3 w-3 shrink-0 text-muted-foreground"
                                aria-hidden="true"
                              />
                            )}
                            <span className="truncate">{rsvpLabel}</span>
                          </div>
                          <ReminderRsvpDropdown
                            myResponse={rem.my_response}
                            pending={pending}
                            triggerClassName="text-[11px]"
                            onRespond={(responseType) =>
                              handleRespondReminder(rem.topic_id, responseType)
                            }
                          />
                        </div>
                      ) : null}
                    </div>
                  );
                })}
              </div>
            )}
          </TabsContent>

          <TabsContent value="polls" className="mt-0">
            {polls.length === 0 ? (
              <p className="py-6 text-center text-xs text-muted-foreground">
                Chưa có bình chọn nào
              </p>
            ) : (
              <div className="flex flex-col gap-2">
                {polls.map((pollTopic) => {
                  const pollId = extractPollIdFromBoardTopic(pollTopic);
                  const detail = pollId ? pollsById[pollId] : undefined;
                  const canEdit = canManageGroupBoardItem(pollTopic, permCtx);
                  const isClosed = detail
                    ? detail.is_closed ||
                      (detail.expired_time > 0 && detail.expired_time <= Date.now())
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
                            <p className="text-xs font-medium wrap-break-word text-foreground">
                              {question}
                            </p>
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
                              aria-label={
                                pollTopic.is_pinned ? "Bỏ ghim bình chọn" : "Ghim bình chọn"
                              }
                              disabled={pending}
                              onClick={() => void handleTogglePin(pollTopic)}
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
                              onClick={() => void handleRemoveTopic(pollTopic.topic_id)}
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
                          onClick={() => setSelectedPollId(pollId)}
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
            )}
          </TabsContent>

          <TabsContent value="pinned" className="mt-0">
            {pinnedTopics.length === 0 ? (
              <p className="py-6 text-center text-xs text-muted-foreground">Chưa có mục ghim nào</p>
            ) : (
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
                              onClick={() => setSelectedPollId(pollId)}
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
                              onClick={() => setDetailTopicId(entry.topic_id)}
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
                          onClick={() => void handleUnpinEntry(entry.topic_id)}
                        >
                          <PinOff className="h-3 w-3" aria-hidden="true" />
                        </Button>
                      ) : null}
                    </div>
                  );
                })}
              </div>
            )}
          </TabsContent>
        </div>
      </Tabs>

      <BoardItemDialog
        open={dialogOpen}
        onOpenChange={setDialogOpen}
        groupId={thread.id}
        initialKind={dialogKind}
        editingTopic={editingTopic}
        pending={pending}
        onSubmit={saveGroupTopic}
      />

      <ReminderDetailDialog
        open={detailTopic !== null}
        onOpenChange={(nextOpen) => {
          if (!nextOpen) setDetailTopicId(null);
        }}
        topic={detailTopic}
        thread={thread}
        boardVersion={boardVersion}
        onEdit={openEditDialog}
      />

      <CreatePollDialog
        open={pollDialogOpen}
        onOpenChange={setPollDialogOpen}
        groupId={thread.id}
        groupName={thread.name}
      />

      <Dialog
        open={selectedPollId !== null}
        onOpenChange={(nextOpen) => {
          if (!nextOpen) setSelectedPollId(null);
        }}
      >
        <DialogContent className="max-w-[min(calc(100%-2rem),26rem)]">
          <DialogHeader>
            <DialogTitle>Chi tiết bình chọn</DialogTitle>
          </DialogHeader>
          {selectedPollId !== null ? (
            <PollCard
              msg={makeSyntheticPollMessage(
                selectedPollId,
                pollsById[selectedPollId]?.question ??
                  polls.find((p) => extractPollIdFromBoardTopic(p) === selectedPollId)?.title ??
                  "",
                pollsById[selectedPollId]?.creator ?? "",
              )}
              thread={thread}
              pollId={selectedPollId}
            />
          ) : null}
        </DialogContent>
      </Dialog>
    </aside>
  );
}
