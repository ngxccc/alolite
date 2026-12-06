import { useState, useEffect } from "react";
import {
  Bell,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Circle,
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
import {
  formatBoardTimestamp,
  formatRepeatLabel,
  toDatetimeLocalValue,
} from "@/shared/domain/board";
import type {
  OneOnOneReminder,
  PersonalTodo,
  ReminderRepeatMode,
  Thread,
} from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/shared/ui/dialog";
import { Input } from "@/shared/ui/input";
import { Label } from "@/shared/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/shared/ui/select";
import { Textarea } from "@/shared/ui/textarea";
import { useBoardStore } from "@/stores/use-board-store";

interface DirectBoardSectionProps {
  thread: Thread;
}

type DirectBoardTab = "reminders" | "todos";
type TodoFilterMode = "thread" | "all";

const REPEAT_OPTIONS = [
  { value: "none", label: "Không lặp lại" },
  { value: "daily", label: "Hằng ngày" },
  { value: "weekly", label: "Hằng tuần" },
  { value: "monthly", label: "Hằng tháng" },
] as const;

function repeatToSelectValue(mode: ReminderRepeatMode): string {
  return typeof mode === "string" ? mode : `unknown:${mode.unknown}`;
}

function parseSelectRepeatValue(value: string): ReminderRepeatMode {
  if (value === "none" || value === "daily" || value === "weekly" || value === "monthly") {
    return value;
  }
  if (value.startsWith("unknown:")) {
    const code = Number(value.slice("unknown:".length));
    if (Number.isInteger(code)) return { unknown: code };
  }
  return "none";
}

export function DirectBoardSection({ thread }: DirectBoardSectionProps) {
  const [expanded, setExpanded] = useState(false);
  const [activeTab, setActiveTab] = useState<DirectBoardTab>("reminders");
  const [todoFilter, setTodoFilter] = useState<TodoFilterMode>("thread");

  const [reminderDialogOpen, setReminderDialogOpen] = useState(false);
  const [editingReminder, setEditingReminder] = useState<OneOnOneReminder | null>(null);
  const [reminderTitle, setReminderTitle] = useState("");
  const [reminderTime, setReminderTime] = useState("");
  const [reminderRepeat, setReminderRepeat] = useState<ReminderRepeatMode>("none");
  const [reminderError, setReminderError] = useState<string | null>(null);

  const [todoDialogOpen, setTodoDialogOpen] = useState(false);
  const [editingTodo, setEditingTodo] = useState<PersonalTodo | null>(null);
  const [todoContent, setTodoContent] = useState("");
  const [todoDescription, setTodoDescription] = useState("");
  const [todoDueInput, setTodoDueInput] = useState("");
  const [todoError, setTodoError] = useState<string | null>(null);

  const reminderState = useBoardStore((s) => s.oneOnOneRemindersByThread[thread.id]);
  const personalTodos = useBoardStore((s) => s.personalTodos);
  const personalTodosLoaded = useBoardStore((s) => s.personalTodosLoaded);
  const remindersLoading = useBoardStore((s) => Boolean(s.loadingByScope[thread.id]));
  const todosLoading = useBoardStore((s) => Boolean(s.loadingByScope[PERSONAL_TODOS_SCOPE]));
  const remindersPending = useBoardStore((s) => Boolean(s.pendingByScope[thread.id]));
  const todosPending = useBoardStore((s) => Boolean(s.pendingByScope[PERSONAL_TODOS_SCOPE]));
  const reminderScopeError = useBoardStore((s) => s.lastErrorByScope[thread.id] ?? null);
  const todoScopeError = useBoardStore((s) => s.lastErrorByScope[PERSONAL_TODOS_SCOPE] ?? null);

  useEffect(() => {
    if (!expanded) return;
    if (!reminderState?.loaded) {
      void fetchOneOnOneRemindersOnce(thread.id);
    }
    if (!personalTodosLoaded) {
      void fetchPersonalTodosOnce();
    }
  }, [expanded, reminderState?.loaded, personalTodosLoaded, thread.id]);

  const reminders = reminderState?.reminders ?? [];
  const filteredTodos =
    todoFilter === "thread"
      ? personalTodos.filter((item) => item.to_uid === thread.id)
      : personalTodos;

  const openCreateReminder = () => {
    setEditingReminder(null);
    setReminderTitle("");
    setReminderTime(toDatetimeLocalValue(-1));
    setReminderRepeat("none");
    setReminderError(null);
    setReminderDialogOpen(true);
  };

  const openEditReminder = (rem: OneOnOneReminder) => {
    setEditingReminder(rem);
    setReminderTitle(rem.title);
    setReminderTime(toDatetimeLocalValue(rem.start_time));
    setReminderRepeat(rem.repeat);
    setReminderError(null);
    setReminderDialogOpen(true);
  };

  const handleSubmitReminder = async () => {
    const trimmed = reminderTitle.trim();
    if (!trimmed) {
      setReminderError("Vui lòng nhập nội dung nhắc hẹn.");
      return;
    }
    const parsedTime = Date.parse(reminderTime);
    if (!Number.isFinite(parsedTime) || parsedTime <= 0) {
      setReminderError("Thời gian nhắc hẹn không hợp lệ.");
      return;
    }
    setReminderError(null);
    try {
      await saveOneOnOneReminder({
        thread_id: thread.id,
        reminder_id: editingReminder?.reminder_id ?? null,
        title: trimmed,
        start_time: parsedTime,
        repeat: reminderRepeat,
        color: editingReminder?.color ?? null,
        emoji: editingReminder?.emoji ?? null,
        raw_object_data_json: editingReminder?.raw_object_data_json ?? null,
      });
      setReminderDialogOpen(false);
    } catch {
      setReminderError("Không thể lưu nhắc hẹn. Vui lòng thử lại.");
    }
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
    setTodoDueInput("");
    setTodoError(null);
    setTodoDialogOpen(true);
  };

  const openEditTodo = (todo: PersonalTodo) => {
    setEditingTodo(todo);
    setTodoContent(todo.content);
    setTodoDescription(todo.description);
    setTodoDueInput(todo.due_date > 0 ? toDatetimeLocalValue(todo.due_date) : "");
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
    if (todoDueInput.trim()) {
      const parsed = Date.parse(todoDueInput);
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
  const repeatSelectValue = repeatToSelectValue(reminderRepeat);
  const unknownRepeatCode =
    typeof reminderRepeat === "object" && "unknown" in reminderRepeat
      ? reminderRepeat.unknown
      : null;

  return (
    <div className="border-b border-border">
      <Button
        type="button"
        variant="ghost"
        aria-expanded={expanded}
        onClick={() => setExpanded((prev) => !prev)}
        className="flex h-auto w-full cursor-pointer items-center justify-between rounded-none px-4 py-3 text-left transition-colors hover:bg-muted/40"
      >
        <span className="text-xs font-semibold text-foreground">Nhắc hẹn &amp; Việc cần làm</span>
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
                variant={activeTab === "reminders" ? "secondary" : "ghost"}
                size="xs"
                className="tabular-nums"
                onClick={() => setActiveTab("reminders")}
              >
                Nhắc hẹn ({reminders.length})
              </Button>
              <Button
                type="button"
                variant={activeTab === "todos" ? "secondary" : "ghost"}
                size="xs"
                className="tabular-nums"
                onClick={() => setActiveTab("todos")}
              >
                Việc cần làm ({filteredTodos.length})
              </Button>
            </div>
            <Button
              type="button"
              variant="ghost"
              size="icon-xs"
              aria-label="Làm mới danh sách"
              disabled={isLoading}
              onClick={() => {
                if (activeTab === "reminders") {
                  void fetchOneOnOneRemindersOnce(thread.id, { force: true });
                } else {
                  void fetchPersonalTodosOnce({ force: true });
                }
              }}
            >
              <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
            </Button>
          </div>

          {activeTab === "reminders" ? (
            <Button
              type="button"
              variant="outline"
              size="sm"
              className="w-full justify-center gap-1.5 text-xs"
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
                  className="tabular-nums"
                  onClick={() => setTodoFilter("all")}
                >
                  Tất cả ({personalTodos.length})
                </Button>
              </div>
              <Button
                type="button"
                variant="outline"
                size="sm"
                className="w-full justify-center gap-1.5 text-xs"
                disabled={todosPending}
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
                    className="flex items-start justify-between gap-2 rounded-md border border-border bg-muted/20 p-2.5"
                  >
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
                          {formatBoardTimestamp(rem.start_time)} • {formatRepeatLabel(rem.repeat)}
                        </p>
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
                    className="flex items-start justify-between gap-2 rounded-md border border-border bg-muted/20 p-2.5"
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
      ) : null}

      <Dialog open={reminderDialogOpen} onOpenChange={setReminderDialogOpen}>
        <DialogContent className="sm:max-w-md">
          <DialogHeader>
            <DialogTitle>
              {editingReminder ? "Chỉnh sửa nhắc hẹn 1:1" : "Tạo nhắc hẹn 1:1"}
            </DialogTitle>
          </DialogHeader>
          <div className="flex flex-col gap-3 py-1">
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="direct-reminder-title" className="text-xs text-muted-foreground">
                Nội dung
              </Label>
              <Textarea
                id="direct-reminder-title"
                rows={3}
                value={reminderTitle}
                onChange={(e) => setReminderTitle(e.target.value)}
                placeholder="Nhập nội dung nhắc hẹn..."
              />
            </div>
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="direct-reminder-time" className="text-xs text-muted-foreground">
                Thời gian
              </Label>
              <Input
                id="direct-reminder-time"
                type="datetime-local"
                value={reminderTime}
                onChange={(e) => setReminderTime(e.target.value)}
              />
            </div>
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="direct-reminder-repeat" className="text-xs text-muted-foreground">
                Lặp lại
              </Label>
              <Select
                value={repeatSelectValue}
                onValueChange={(value) => {
                  if (value !== null) {
                    setReminderRepeat(parseSelectRepeatValue(value));
                  }
                }}
              >
                <SelectTrigger id="direct-reminder-repeat" className="w-full text-xs">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {REPEAT_OPTIONS.map((opt) => (
                    <SelectItem key={opt.value} value={opt.value}>
                      {opt.label}
                    </SelectItem>
                  ))}
                  {unknownRepeatCode !== null ? (
                    <SelectItem value={`unknown:${unknownRepeatCode}`}>
                      {formatRepeatLabel(reminderRepeat)}
                    </SelectItem>
                  ) : null}
                </SelectContent>
              </Select>
            </div>
            {reminderError ? <p className="text-xs text-destructive">{reminderError}</p> : null}
          </div>
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => setReminderDialogOpen(false)}
            >
              Hủy
            </Button>
            <Button
              type="button"
              size="sm"
              disabled={remindersPending}
              onClick={() => void handleSubmitReminder()}
            >
              {remindersPending ? "Đang lưu..." : "Lưu"}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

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
              <Input
                id="todo-due"
                type="datetime-local"
                value={todoDueInput}
                onChange={(e) => setTodoDueInput(e.target.value)}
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
    </div>
  );
}
