import { useEffect, useState } from "react";
import {
  Bell,
  ChevronDown,
  ChevronRight,
  Pencil,
  Pin,
  PinOff,
  Plus,
  RefreshCw,
  StickyNote,
  Trash2,
  Users,
} from "lucide-react";
import {
  fetchGroupBoardOnce,
  fetchReminderResponses,
  removeGroupTopic,
  saveGroupTopic,
  updateGroupPins,
} from "@/shared/commands/board";
import {
  canManageGroupBoardItem,
  canRsvpGroupReminder,
  canViewGroupBoardItem,
  formatBoardTimestamp,
  formatRepeatLabel,
  isGroupOwnerOrAdmin,
} from "@/shared/domain/board";
import { Button } from "@/shared/ui/button";
import type { BoardTopic, Thread } from "@/shared/types/ipc.generated";
import { useAuthStore } from "@/stores/use-auth-store";
import { useBoardStore } from "@/stores/use-board-store";
import { BoardItemDialog } from "./board-item-dialog";

interface GroupBoardSectionProps {
  thread: Thread;
}

type BoardTab = "notes" | "reminders" | "pinned";

export function GroupBoardSection({ thread }: GroupBoardSectionProps) {
  const [expanded, setExpanded] = useState(false);
  const [activeTab, setActiveTab] = useState<BoardTab>("notes");
  const [dialogOpen, setDialogOpen] = useState(false);
  const [dialogKind, setDialogKind] = useState<"note" | "reminder">("note");
  const [editingTopic, setEditingTopic] = useState<BoardTopic | null>(null);
  const [expandedRsvpId, setExpandedRsvpId] = useState<string | null>(null);

  const currentUserUin = useAuthStore((s) => s.uin);
  const boardState = useBoardStore((s) => s.groupBoardByThread[thread.id]);
  const loading = useBoardStore((s) => Boolean(s.loadingByScope[thread.id]));
  const pending = useBoardStore((s) => Boolean(s.pendingByScope[thread.id]));
  const lastError = useBoardStore((s) => s.lastErrorByScope[thread.id] ?? null);
  const rsvpMap = useBoardStore((s) => s.reminderResponsesByEvent);

  useEffect(() => {
    if (expanded && !boardState?.loaded) {
      void fetchGroupBoardOnce(thread.id);
    }
  }, [expanded, boardState?.loaded, thread.id]);

  const permCtx = { currentUserUin, thread };
  const canManagePins = isGroupOwnerOrAdmin(permCtx);
  const visibleTopics = (boardState?.topics ?? []).filter((item) =>
    canViewGroupBoardItem(item, currentUserUin),
  );
  const notes = visibleTopics.filter((item) => item.kind === "note");
  const reminders = visibleTopics.filter((item) => item.kind === "reminder");
  const pinnedTopics = boardState?.pinnedTopics ?? [];
  const boardVersion = boardState?.boardVersion ?? 0;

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
          action: { op: "pin", topic_id: topic.topic_id, topic_type: 0 },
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

  const resolveMemberLabel = (uid: string): string => {
    const member = thread.presentation.members.find((m) => m.id === uid);
    return member?.name || uid;
  };

  const handleToggleRsvpList = (eventId: string) => {
    if (expandedRsvpId === eventId) {
      setExpandedRsvpId(null);
      return;
    }
    setExpandedRsvpId(eventId);
    void fetchReminderResponses(eventId);
  };

  return (
    <div className="border-b border-border">
      <Button
        type="button"
        variant="ghost"
        aria-expanded={expanded}
        onClick={() => setExpanded((prev) => !prev)}
        className="flex h-auto w-full cursor-pointer items-center justify-between rounded-none px-4 py-3 text-left transition-colors hover:bg-muted/40"
      >
        <span className="text-xs font-semibold text-foreground">Bảng tin nhóm</span>
        {expanded ? (
          <ChevronDown className="h-4 w-4 text-muted-foreground" aria-hidden="true" />
        ) : (
          <ChevronRight className="h-4 w-4 text-muted-foreground" aria-hidden="true" />
        )}
      </Button>

      {expanded ? (
        <div className="flex flex-col gap-2.5 px-4 pb-3">
          <div className="flex items-center justify-between gap-1">
            <div className="flex items-center gap-1">
              <Button
                type="button"
                variant={activeTab === "notes" ? "secondary" : "ghost"}
                size="xs"
                className="tabular-nums"
                onClick={() => setActiveTab("notes")}
              >
                Ghi chú ({notes.length})
              </Button>
              <Button
                type="button"
                variant={activeTab === "reminders" ? "secondary" : "ghost"}
                size="xs"
                className="tabular-nums"
                onClick={() => setActiveTab("reminders")}
              >
                Nhắc hẹn ({reminders.length})
              </Button>
              <Button
                type="button"
                variant={activeTab === "pinned" ? "secondary" : "ghost"}
                size="xs"
                className="tabular-nums"
                onClick={() => setActiveTab("pinned")}
              >
                Ghim ({pinnedTopics.length})
              </Button>
            </div>
            <Button
              type="button"
              variant="ghost"
              size="icon-xs"
              aria-label="Làm mới bảng tin nhóm"
              disabled={loading}
              onClick={() => void fetchGroupBoardOnce(thread.id, { force: true })}
            >
              <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
            </Button>
          </div>

          {activeTab !== "pinned" ? (
            <Button
              type="button"
              variant="outline"
              size="sm"
              className="w-full justify-center gap-1.5 text-xs"
              disabled={pending}
              onClick={() => openCreateDialog(activeTab === "reminders" ? "reminder" : "note")}
            >
              <Plus className="h-3.5 w-3.5" aria-hidden="true" />
              {activeTab === "reminders" ? "Tạo nhắc hẹn" : "Tạo ghi chú"}
            </Button>
          ) : null}

          {lastError ? <p className="text-xs text-destructive">{lastError}</p> : null}

          {loading && !boardState?.loaded ? (
            <p className="py-3 text-center text-xs text-muted-foreground">Đang tải bảng tin...</p>
          ) : null}

          {activeTab === "notes" ? (
            notes.length === 0 ? (
              <p className="py-3 text-center text-xs text-muted-foreground">Chưa có ghi chú nào</p>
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
            )
          ) : null}

          {activeTab === "reminders" ? (
            reminders.length === 0 ? (
              <p className="py-3 text-center text-xs text-muted-foreground">Chưa có nhắc hẹn nào</p>
            ) : (
              <div className="flex flex-col gap-2">
                {reminders.map((rem) => {
                  const canEdit = canManageGroupBoardItem(rem, permCtx);
                  const canRsvp = canRsvpGroupReminder(rem);
                  const rsvp = rsvpMap[rem.topic_id];
                  return (
                    <div
                      key={rem.topic_id}
                      className="flex flex-col gap-1.5 rounded-md border border-border bg-muted/20 p-2.5"
                    >
                      <div className="flex items-start justify-between gap-2">
                        <div className="flex min-w-0 items-start gap-2">
                          <Bell
                            className="mt-0.5 h-3.5 w-3.5 shrink-0 text-muted-foreground"
                            aria-hidden="true"
                          />
                          <div className="min-w-0">
                            <p className="text-xs font-medium wrap-break-word text-foreground">
                              {rem.title}
                            </p>
                            <p className="text-[11px] text-muted-foreground tabular-nums">
                              {formatBoardTimestamp(rem.start_time)} •{" "}
                              {formatRepeatLabel(rem.repeat)}
                            </p>
                            {rem.only_me ? (
                              <span className="text-[11px] text-muted-foreground">
                                Chỉ mình tôi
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
                              aria-label="Sửa nhắc hẹn"
                              disabled={pending}
                              onClick={() => openEditDialog(rem)}
                            >
                              <Pencil className="h-3 w-3" aria-hidden="true" />
                            </Button>
                            <Button
                              type="button"
                              variant="ghost"
                              size="icon-xs"
                              aria-label="Xóa nhắc hẹn"
                              disabled={pending}
                              onClick={() => void handleRemoveTopic(rem.topic_id)}
                            >
                              <Trash2 className="h-3 w-3" aria-hidden="true" />
                            </Button>
                          </div>
                        ) : null}
                      </div>

                      {canRsvp ? (
                        <div className="flex flex-col gap-1">
                          <Button
                            type="button"
                            variant="ghost"
                            size="xs"
                            className="h-auto w-fit justify-start gap-1.5 px-1 py-0.5 text-[11px] font-normal text-muted-foreground hover:text-foreground"
                            onClick={() => handleToggleRsvpList(rem.topic_id)}
                          >
                            <Users className="h-3 w-3" aria-hidden="true" />
                            <span className="tabular-nums">
                              Tham gia: {rem.accept_count} • Từ chối: {rem.reject_count}
                            </span>
                          </Button>
                          {expandedRsvpId === rem.topic_id && rsvp ? (
                            <div className="rounded bg-muted/40 px-2 py-1 text-[11px] text-muted-foreground tabular-nums">
                              <div>
                                Đồng ý ({rsvp.accept_members.length}):{" "}
                                {rsvp.accept_members.length > 0
                                  ? rsvp.accept_members.map(resolveMemberLabel).join(", ")
                                  : "Chưa có"}
                              </div>
                              <div>
                                Từ chối ({rsvp.reject_members.length}):{" "}
                                {rsvp.reject_members.length > 0
                                  ? rsvp.reject_members.map(resolveMemberLabel).join(", ")
                                  : "Chưa có"}
                              </div>
                            </div>
                          ) : null}
                        </div>
                      ) : null}
                    </div>
                  );
                })}
              </div>
            )
          ) : null}

          {activeTab === "pinned" ? (
            pinnedTopics.length === 0 ? (
              <p className="py-3 text-center text-xs text-muted-foreground">Chưa có mục ghim nào</p>
            ) : (
              <div className="flex flex-col gap-2">
                {pinnedTopics.map((entry) => (
                  <div
                    key={entry.topic_id}
                    className="flex items-start justify-between gap-2 rounded-md border border-border bg-muted/20 p-2.5"
                  >
                    <div className="flex min-w-0 items-start gap-2">
                      <Pin
                        className="mt-0.5 h-3.5 w-3.5 shrink-0 text-muted-foreground"
                        aria-hidden="true"
                      />
                      <p className="text-xs wrap-break-word text-foreground">{entry.title}</p>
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
                ))}
              </div>
            )
          ) : null}
        </div>
      ) : null}

      <BoardItemDialog
        open={dialogOpen}
        onOpenChange={setDialogOpen}
        groupId={thread.id}
        initialKind={dialogKind}
        editingTopic={editingTopic}
        pending={pending}
        onSubmit={saveGroupTopic}
      />
    </div>
  );
}
