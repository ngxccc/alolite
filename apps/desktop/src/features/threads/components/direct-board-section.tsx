import { useState, useEffect } from "react";
import {
  CheckCircle2,
  ChevronLeft,
  Circle,
  Clock,
  Lock,
  Pencil,
  Plus,
  RefreshCw,
  Trash2,
} from "lucide-react";
import {
  PERSONAL_TODOS_SCOPE,
  deletePersonalTodo,
  fetchOneOnOneRemindersOnce,
  fetchPersonalTodosOnce,
  removeOneOnOneReminder,
  saveOneOnOneReminder,
  savePersonalTodo,
  updatePersonalTodoStatus,
} from "@/shared/commands/board";
import { BoardItemDialog } from "@/shared/components/board-item-dialog";
import { ReminderCalendarBadge } from "@/shared/components/reminder-calendar-badge";
import { SchedulePicker } from "@/shared/components/schedule-picker";
import {
  formatBoardTimestamp,
  formatReminderRelativeTime,
  formatRepeatLabel,
} from "@/shared/domain/board";
import type {
  BoardTopic,
  OneOnOneReminder,
  PersonalTodo,
  SaveGroupTopicRequest,
  Thread,
} from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/shared/ui/dialog";
import { Input } from "@/shared/ui/input";
import { Label } from "@/shared/ui/label";
import { Tabs, TabsList, TabsTrigger } from "@/shared/ui/tabs";
import { Textarea } from "@/shared/ui/textarea";
import { cn } from "cn";
import { useBoardStore } from "@/stores/use-board-store";

interface DirectBoardSectionProps {
  thread: Thread;
  onBack: () => void;
}

type DirectBoardTab = "reminders" | "todos";
type TodoFilterMode = "thread" | "all";

function oneOnOneToBoardTopic(rem: OneOnOneReminder): BoardTopic {
  return {
    topic_id: rem.reminder_id,
    group_id: rem.thread_id,
    creator_id: rem.creator_id,
    editor_id: "",
    kind: "reminder",
    title: rem.title,
    color: rem.color,
    emoji: rem.emoji,
    start_time: rem.start_time,
    duration: -1,
    repeat: rem.repeat,
    repeat_days: [],
    is_pinned: false,
    only_me: false,
    created_at: rem.created_at,
    updated_at: rem.updated_at,
    my_response: 0,
    accept_count: 0,
    reject_count: 0,
    raw_params_json: rem.raw_object_data_json,
  };
}

export function DirectBoardSection({ thread, onBack }: DirectBoardSectionProps) {
  const [activeTab, setActiveTab] = useState<DirectBoardTab>("reminders");
  const [todoFilter, setTodoFilter] = useState<TodoFilterMode>("thread");

  const [reminderDialogOpen, setReminderDialogOpen] = useState(false);
  const [editingReminder, setEditingReminder] = useState<OneOnOneReminder | null>(null);

  const [todoDialogOpen, setTodoDialogOpen] = useState(false);
  const [editingTodo, setEditingTodo] = useState<PersonalTodo | null>(null);
  const [todoContent, setTodoContent] = useState("");
  const [todoDescription, setTodoDescription] = useState("");
  const [todoDueDate, setTodoDueDate] = useState<Date | null>(null);
  const [todoError, setTodoError] = useState<string | null>(null);

  const reminderState = useBoardStore((s) => s.oneOnOneRemindersByThread[thread.id]);
  const personalTodos = useBoardStore((s) => s.personalTodos);
  const personalTodosLoaded = useBoardStore((s) => s.personalTodosLoaded);
  const personalTodosDisabled = useBoardStore((s) => s.personalTodosDisabled);
  const remindersLoading = useBoardStore((s) => Boolean(s.loadingByScope[thread.id]));
  const todosLoading = useBoardStore((s) => Boolean(s.loadingByScope[PERSONAL_TODOS_SCOPE]));
  const remindersPending = useBoardStore((s) => Boolean(s.pendingByScope[thread.id]));
  const todosPending = useBoardStore((s) => Boolean(s.pendingByScope[PERSONAL_TODOS_SCOPE]));
  const reminderScopeError = useBoardStore((s) => s.lastErrorByScope[thread.id] ?? null);
  const todoScopeError = useBoardStore((s) => s.lastErrorByScope[PERSONAL_TODOS_SCOPE] ?? null);

  useEffect(() => {
    if (!reminderState?.loaded) {
      void fetchOneOnOneRemindersOnce(thread.id);
    }
    if (!personalTodosLoaded) {
      void fetchPersonalTodosOnce();
    }
  }, [reminderState?.loaded, personalTodosLoaded, thread.id]);

  const reminders = reminderState?.reminders ?? [];
  const filteredTodos =
    todoFilter === "thread"
      ? personalTodos.filter((item) => item.to_uid === thread.id)
      : personalTodos;

  const openCreateReminder = () => {
    setEditingReminder(null);
    setReminderDialogOpen(true);
  };

  const openEditReminder = (rem: OneOnOneReminder) => {
    setEditingReminder(rem);
    setReminderDialogOpen(true);
  };

  const handleSubmitReminder = async (request: SaveGroupTopicRequest) => {
    await saveOneOnOneReminder({
      thread_id: thread.id,
      reminder_id: editingReminder?.reminder_id ?? null,
      title: request.title,
      start_time: request.start_time ?? Date.now() + 3_600_000,
      repeat: request.repeat,
      color: editingReminder?.color ?? null,
      emoji: editingReminder?.emoji ?? null,
      raw_object_data_json: editingReminder?.raw_object_data_json ?? null,
    });
  };

  const handleRemoveReminder = async (reminderId: string) => {
    try {
      await removeOneOnOneReminder(thread.id, reminderId);
    } catch {
      // Backend emits BoardActionFailed which surfaces via toast and scope error.
      return;
    }
  };

  const openCreateTodo = () => {
    setEditingTodo(null);
    setTodoContent("");
    setTodoDescription("");
    setTodoDueDate(null);
    setTodoError(null);
    setTodoDialogOpen(true);
  };

  const openEditTodo = (todo: PersonalTodo) => {
    setEditingTodo(todo);
    setTodoContent(todo.content);
    setTodoDescription(todo.description);
    setTodoDueDate(todo.due_date > 0 ? new Date(todo.due_date) : null);
    setTodoError(null);
    setTodoDialogOpen(true);
  };

  const handleSubmitTodo = async () => {
    const trimmed = todoContent.trim();
    if (!trimmed) {
      setTodoError("Vui lòng nhập nội dung việc cần làm.");
      return;
    }
    let dueDate: number | null = -1;
    if (todoDueDate) {
      const parsed = todoDueDate.getTime();
      if (!Number.isFinite(parsed) || parsed <= 0) {
        setTodoError("Hạn hoàn thành không hợp lệ.");
        return;
      }
      dueDate = parsed;
    }
    setTodoError(null);
    try {
      await savePersonalTodo({
        todo_id: editingTodo?.todo_id ?? null,
        content: trimmed,
        description: todoDescription.trim(),
        due_date: dueDate,
        status: editingTodo?.status ?? 0,
        assignees: editingTodo?.assignees ?? [],
        watchers: editingTodo?.watchers ?? [],
        to_uid: editingTodo ? editingTodo.to_uid : thread.id,
        raw_extra_json: editingTodo?.raw_extra_json ?? null,
      });
      setTodoDialogOpen(false);
    } catch {
      setTodoError("Không thể lưu việc cần làm. Vui lòng thử lại.");
    }
  };

  const handleToggleTodoStatus = async (todo: PersonalTodo) => {
    const nextStatus = todo.status === 1 ? 0 : 1;
    try {
      await updatePersonalTodoStatus(todo.todo_id, nextStatus);
    } catch {
      // Backend emits BoardActionFailed which surfaces via toast and scope error.
      return;
    }
  };

  const handleDeleteTodo = async (taskId: string) => {
    try {
      await deletePersonalTodo(taskId);
    } catch {
      // Backend emits BoardActionFailed which surfaces via toast and scope error.
      return;
    }
  };

  const isLoading = activeTab === "reminders" ? remindersLoading : todosLoading;
  const activeError = activeTab === "reminders" ? reminderScopeError : todoScopeError;

  return (
    <aside
      aria-label="Nhắc hẹn và việc cần làm"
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
        <span className="text-sm font-semibold text-foreground">Nhắc hẹn &amp; Việc cần làm</span>
        <Button
          type="button"
          variant="ghost"
          size="icon-sm"
          aria-label="Làm mới danh sách"
          disabled={isLoading}
          onClick={() => {
            if (activeTab === "reminders") {
              void fetchOneOnOneRemindersOnce(thread.id, { force: true });
            } else {
              void fetchPersonalTodosOnce({ force: true });
            }
          }}
          className="absolute right-3 h-7 w-7 text-muted-foreground hover:bg-accent hover:text-foreground"
        >
          <RefreshCw className={cn("h-4 w-4", isLoading && "animate-spin")} aria-hidden="true" />
        </Button>
      </div>

      <Tabs
        value={activeTab}
        onValueChange={(v) => setActiveTab(v as DirectBoardTab)}
        className="flex min-h-0 flex-1 flex-col"
      >
        <div className="border-b border-border px-2">
          <TabsList
            variant="line"
            className="flex h-auto w-full items-center justify-around gap-0 p-0"
          >
            <TabsTrigger
              value="reminders"
              className="flex-none gap-1 rounded-none px-2 py-2 text-xs font-medium whitespace-nowrap tabular-nums after:bg-primary group-data-[orientation=horizontal]/tabs:after:bottom-0"
            >
              <span>Nhắc hẹn</span>
              <span className="text-[10px] text-muted-foreground">{reminders.length}</span>
            </TabsTrigger>
            <TabsTrigger
              value="todos"
              className="flex-none gap-1 rounded-none px-2 py-2 text-xs font-medium whitespace-nowrap tabular-nums after:bg-primary group-data-[orientation=horizontal]/tabs:after:bottom-0"
            >
              <span>Việc cần làm</span>
              <span className="text-[10px] text-muted-foreground">{filteredTodos.length}</span>
            </TabsTrigger>
          </TabsList>
        </div>

        <div className="flex flex-1 flex-col gap-2.5 overflow-y-auto p-3">
          {activeTab === "reminders" ? (
            <Button
              type="button"
              variant="outline"
              size="sm"
              className="w-full shrink-0 justify-center gap-1.5 text-xs"
              disabled={remindersPending}
              onClick={openCreateReminder}
            >
              <Plus className="h-3.5 w-3.5" aria-hidden="true" />
              Tạo nhắc hẹn 1:1
            </Button>
          ) : (
            <div className="flex flex-col gap-2">
              <div className="flex items-center gap-1">
                <Button
                  type="button"
                  variant={todoFilter === "thread" ? "secondary" : "ghost"}
                  size="xs"
                  onClick={() => setTodoFilter("thread")}
                >
                  Hội thoại này
                </Button>
                <Button
                  type="button"
                  variant={todoFilter === "all" ? "secondary" : "ghost"}
                  size="xs"
                  className="gap-1 tabular-nums"
                  onClick={() => setTodoFilter("all")}
                >
                  <span>Tất cả</span>
                  <span className="text-[10px] text-muted-foreground">{personalTodos.length}</span>
                </Button>
              </div>
              <Button
                type="button"
                variant="outline"
                size="sm"
                className="w-full justify-center gap-1.5 text-xs"
                disabled={todosPending || personalTodosDisabled}
                onClick={openCreateTodo}
              >
                <Plus className="h-3.5 w-3.5" aria-hidden="true" />
                Tạo việc cần làm
              </Button>
            </div>
          )}

          {activeError ? <p className="text-xs text-destructive">{activeError}</p> : null}

          {activeTab === "reminders" ? (
            remindersLoading && !reminderState?.loaded ? (
              <p className="py-3 text-center text-xs text-muted-foreground">Đang tải nhắc hẹn...</p>
            ) : reminders.length === 0 ? (
              <p className="py-3 text-center text-xs text-muted-foreground">Chưa có nhắc hẹn nào</p>
            ) : (
              <div className="flex flex-col gap-2">
                {reminders.map((rem) => (
                  <div
                    key={rem.reminder_id}
                    className="flex items-start justify-between gap-2 rounded-lg border border-border bg-card p-2.5 shadow-xs"
                  >
                    <div className="flex min-w-0 items-start gap-2.5">
                      <ReminderCalendarBadge ms={rem.start_time} size="sm" />
                      <div className="flex min-w-0 flex-1 flex-col gap-1">
                        <p className="text-xs font-semibold wrap-break-word text-foreground">
                          {rem.title}
                        </p>
                        <div className="flex items-center gap-1 text-[11px] text-muted-foreground tabular-nums">
                          <Clock className="h-3 w-3 shrink-0" aria-hidden="true" />
                          <span className="truncate">
                            {formatReminderRelativeTime(rem.start_time)}
                            {rem.repeat !== "none" ? ` • ${formatRepeatLabel(rem.repeat)}` : ""}
                          </span>
                        </div>
                      </div>
                    </div>
                    <div className="flex shrink-0 items-center gap-0.5">
                      <Button
                        type="button"
                        variant="ghost"
                        size="icon-xs"
                        aria-label="Sửa nhắc hẹn"
                        disabled={remindersPending}
                        onClick={() => openEditReminder(rem)}
                      >
                        <Pencil className="h-3 w-3" aria-hidden="true" />
                      </Button>
                      <Button
                        type="button"
                        variant="ghost"
                        size="icon-xs"
                        aria-label="Xóa nhắc hẹn"
                        disabled={remindersPending}
                        onClick={() => void handleRemoveReminder(rem.reminder_id)}
                      >
                        <Trash2 className="h-3 w-3" aria-hidden="true" />
                      </Button>
                    </div>
                  </div>
                ))}
              </div>
            )
          ) : todosLoading && !personalTodosLoaded ? (
            <p className="py-3 text-center text-xs text-muted-foreground">
              Đang tải việc cần làm...
            </p>
          ) : personalTodosDisabled ? (
            <div className="flex flex-col items-center gap-2 rounded-lg border border-border bg-muted/20 px-3 py-5 text-center">
              <Lock className="h-4 w-4 text-muted-foreground" aria-hidden="true" />
              <p className="text-xs text-muted-foreground">
                Tính năng Việc cần làm chưa được Zalo bật cho tài khoản này.
              </p>
            </div>
          ) : filteredTodos.length === 0 ? (
            <p className="py-3 text-center text-xs text-muted-foreground">
              Chưa có việc cần làm nào
            </p>
          ) : (
            <div className="flex flex-col gap-2">
              {filteredTodos.map((todo) => {
                const isDone = todo.status === 1;
                return (
                  <div
                    key={todo.todo_id}
                    className="flex items-start justify-between gap-2 rounded-lg border border-border bg-card p-2.5 shadow-xs"
                  >
                    <div className="flex min-w-0 items-start gap-2">
                      <Button
                        type="button"
                        variant="ghost"
                        size="icon-xs"
                        aria-label={isDone ? "Đánh dấu chưa xong" : "Đánh dấu hoàn thành"}
                        disabled={todosPending}
                        onClick={() => void handleToggleTodoStatus(todo)}
                        className="mt-0.5 h-4 w-4 shrink-0 p-0"
                      >
                        {isDone ? (
                          <CheckCircle2 className="h-3.5 w-3.5 text-primary" aria-hidden="true" />
                        ) : (
                          <Circle
                            className="h-3.5 w-3.5 text-muted-foreground"
                            aria-hidden="true"
                          />
                        )}
                      </Button>
                      <div className="min-w-0">
                        <p
                          className={`text-xs font-medium wrap-break-word ${
                            isDone ? "text-muted-foreground line-through" : "text-foreground"
                          }`}
                        >
                          {todo.content}
                        </p>
                        {todo.description ? (
                          <p className="text-[11px] wrap-break-word text-muted-foreground">
                            {todo.description}
                          </p>
                        ) : null}
                        {todo.due_date > 0 ? (
                          <p className="text-[11px] text-muted-foreground tabular-nums">
                            Hạn: {formatBoardTimestamp(todo.due_date)}
                          </p>
                        ) : null}
                      </div>
                    </div>
                    <div className="flex shrink-0 items-center gap-0.5">
                      <Button
                        type="button"
                        variant="ghost"
                        size="icon-xs"
                        aria-label="Sửa việc cần làm"
                        disabled={todosPending}
                        onClick={() => openEditTodo(todo)}
                      >
                        <Pencil className="h-3 w-3" aria-hidden="true" />
                      </Button>
                      <Button
                        type="button"
                        variant="ghost"
                        size="icon-xs"
                        aria-label="Xóa việc cần làm"
                        disabled={todosPending}
                        onClick={() => void handleDeleteTodo(todo.todo_id)}
                      >
                        <Trash2 className="h-3 w-3" aria-hidden="true" />
                      </Button>
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      </Tabs>

      <BoardItemDialog
        open={reminderDialogOpen}
        onOpenChange={setReminderDialogOpen}
        groupId={thread.id}
        initialKind="reminder"
        editingTopic={editingReminder ? oneOnOneToBoardTopic(editingReminder) : null}
        pending={remindersPending}
        mode="direct"
        onSubmit={handleSubmitReminder}
      />

      <Dialog open={todoDialogOpen} onOpenChange={setTodoDialogOpen}>
        <DialogContent className="sm:max-w-md">
          <DialogHeader>
            <DialogTitle>{editingTodo ? "Chỉnh sửa việc cần làm" : "Tạo việc cần làm"}</DialogTitle>
          </DialogHeader>
          <div className="flex flex-col gap-3 py-1">
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="todo-content" className="text-xs text-muted-foreground">
                Tiêu đề
              </Label>
              <Input
                id="todo-content"
                value={todoContent}
                onChange={(e) => setTodoContent(e.target.value)}
                placeholder="Nhập việc cần làm..."
              />
            </div>
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="todo-description" className="text-xs text-muted-foreground">
                Mô tả (tùy chọn)
              </Label>
              <Textarea
                id="todo-description"
                rows={2}
                value={todoDescription}
                onChange={(e) => setTodoDescription(e.target.value)}
                placeholder="Thêm ghi chú chi tiết..."
              />
            </div>
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="todo-due" className="text-xs text-muted-foreground">
                Hạn hoàn thành (tùy chọn)
              </Label>
              <SchedulePicker
                id="todo-due"
                value={todoDueDate}
                onChange={setTodoDueDate}
                clearable
                timeLabel="Giờ hạn"
                placeholder="Không đặt hạn"
              />
            </div>
            {todoError ? <p className="text-xs text-destructive">{todoError}</p> : null}
          </div>
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => setTodoDialogOpen(false)}
            >
              Hủy
            </Button>
            <Button
              type="button"
              size="sm"
              disabled={todosPending}
              onClick={() => void handleSubmitTodo()}
            >
              {todosPending ? "Đang lưu..." : "Lưu"}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </aside>
  );
}
