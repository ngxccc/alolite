import { useEffect, useState } from "react";
import { ChevronLeft, Plus, RefreshCw } from "lucide-react";
import {
  canViewGroupBoardItem,
  extractPollIdFromBoardTopic,
  isGroupOwnerOrAdmin,
} from "@/shared/domain/board";
import type { BoardTopic, ChatMessage, Thread } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/shared/ui/dialog";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/shared/ui/tabs";
import { cn } from "cn";
import {
  useAuthStore,
  usePollStore,
  useUIStore,
  fetchPollDetailOnce,
  fetchGroupBoardOnce,
  removeGroupTopic,
  respondToReminder,
  saveGroupTopic,
  updateGroupPins,
} from "@/stores";
import { useBoardStore } from "@/stores/use-board-store";
import type { GroupBoardTab } from "@/stores/types";
import { CreatePollDialog } from "@/shared/components/create-poll-dialog";
import { PollCard } from "@/shared/components/poll-card";
import { BoardItemDialog } from "@/shared/components/board-item-dialog";
import { ReminderDetailDialog } from "@/shared/components/reminder-detail-dialog";
import { BoardNotesTab, BoardRemindersTab } from "./group-board/notes-and-reminders-tabs";
import { BoardPinnedTab, BoardPollsTab } from "./group-board/polls-and-pinned-tabs";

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
            <BoardNotesTab
              notes={notes}
              permCtx={permCtx}
              pending={pending}
              onTogglePin={(topic) => void handleTogglePin(topic)}
              onEdit={openEditDialog}
              onRemove={(topicId) => void handleRemoveTopic(topicId)}
            />
          </TabsContent>

          <TabsContent value="reminders" className="mt-0">
            <BoardRemindersTab
              reminders={reminders}
              pending={pending}
              onOpenDetail={setDetailTopicId}
              onRespond={handleRespondReminder}
            />
          </TabsContent>

          <TabsContent value="polls" className="mt-0">
            <BoardPollsTab
              polls={polls}
              pollsById={pollsById}
              permCtx={permCtx}
              pending={pending}
              onTogglePin={(topic) => void handleTogglePin(topic)}
              onRemove={(topicId) => void handleRemoveTopic(topicId)}
              onSelectPoll={setSelectedPollId}
            />
          </TabsContent>

          <TabsContent value="pinned" className="mt-0">
            <BoardPinnedTab
              pinnedTopics={pinnedTopics}
              canManagePins={canManagePins}
              pending={pending}
              onSelectPoll={setSelectedPollId}
              onOpenReminderDetail={setDetailTopicId}
              onUnpin={(topicId) => void handleUnpinEntry(topicId)}
            />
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
