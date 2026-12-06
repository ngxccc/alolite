import { useEffect, useState } from "react";
import { Button } from "@/shared/ui/button";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/shared/ui/dialog";
import { Input } from "@/shared/ui/input";
import { Label } from "@/shared/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/shared/ui/select";
import { Switch } from "@/shared/ui/switch";
import { Textarea } from "@/shared/ui/textarea";
import { formatRepeatLabel } from "@/shared/domain/board";
import type {
  BoardItemKind,
  BoardTopic,
  ReminderRepeatMode,
  SaveGroupTopicRequest,
} from "@/shared/types/ipc.generated";

interface BoardItemDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  groupId: string;
  initialKind: "note" | "reminder";
  editingTopic: BoardTopic | null;
  pending: boolean;
  onSubmit: (request: SaveGroupTopicRequest) => Promise<void>;
}

const REPEAT_OPTIONS = [
  { value: "none", label: "Không lặp lại" },
  { value: "daily", label: "Hằng ngày" },
  { value: "weekly", label: "Hằng tuần" },
  { value: "monthly", label: "Hằng tháng" },
] as const;

function toDatetimeLocalValue(ms: number): string {
  const date = new Date(ms > 0 ? ms : Date.now() + 3_600_000);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}T${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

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

export function BoardItemDialog({
  open,
  onOpenChange,
  groupId,
  initialKind,
  editingTopic,
  pending,
  onSubmit,
}: BoardItemDialogProps) {
  const [kind, setKind] = useState<"note" | "reminder">(initialKind);
  const [title, setTitle] = useState("");
  const [scheduleInput, setScheduleInput] = useState("");
  const [repeat, setRepeat] = useState<ReminderRepeatMode>("none");
  const [pinToBoard, setPinToBoard] = useState(false);
  const [onlyMe, setOnlyMe] = useState(false);
  const [validationError, setValidationError] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    const resolvedKind =
      editingTopic?.kind === "reminder" ? "reminder" : editingTopic ? "note" : initialKind;
    setKind(resolvedKind);
    setTitle(editingTopic?.title ?? "");
    setScheduleInput(toDatetimeLocalValue(editingTopic?.start_time ?? -1));
    setRepeat(editingTopic?.repeat ?? "none");
    setPinToBoard(editingTopic?.is_pinned ?? false);
    setOnlyMe(editingTopic?.only_me ?? false);
    setValidationError(null);
  }, [open, editingTopic, initialKind]);

  const handleSubmit = async () => {
    const trimmed = title.trim();
    if (!trimmed) {
      setValidationError("Vui lòng nhập nội dung.");
      return;
    }

    let startTime: number | null = null;
    if (kind === "reminder") {
      const parsed = Date.parse(scheduleInput);
      if (!Number.isFinite(parsed) || parsed <= 0) {
        setValidationError("Thời gian nhắc hẹn không hợp lệ.");
        return;
      }
      startTime = parsed;
    }

    setValidationError(null);
    const topicKind: BoardItemKind = kind === "reminder" ? "reminder" : "note";
    try {
      await onSubmit({
        group_id: groupId,
        topic_id: editingTopic?.topic_id ?? null,
        kind: topicKind,
        title: trimmed,
        color: editingTopic?.color ?? null,
        emoji: editingTopic?.emoji ?? null,
        start_time: startTime,
        duration: editingTopic?.duration ?? null,
        repeat: kind === "reminder" ? repeat : "none",
        pin_to_board: pinToBoard,
        only_me: kind === "reminder" ? onlyMe : false,
        raw_params_json: editingTopic?.raw_params_json ?? null,
      });
      onOpenChange(false);
    } catch {
      setValidationError("Không thể lưu mục bảng tin. Vui lòng thử lại.");
    }
  };

  const heading = editingTopic
    ? kind === "reminder"
      ? "Chỉnh sửa nhắc hẹn"
      : "Chỉnh sửa ghi chú"
    : kind === "reminder"
      ? "Tạo nhắc hẹn nhóm"
      : "Tạo ghi chú nhóm";

  const repeatSelectValue = repeatToSelectValue(repeat);
  const unknownRepeatCode =
    typeof repeat === "object" && "unknown" in repeat ? repeat.unknown : null;

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>{heading}</DialogTitle>
        </DialogHeader>

        <div className="flex flex-col gap-3 py-1">
          {!editingTopic ? (
            <div className="flex gap-2">
              <Button
                type="button"
                size="sm"
                variant={kind === "note" ? "default" : "outline"}
                onClick={() => setKind("note")}
              >
                Ghi chú
              </Button>
              <Button
                type="button"
                size="sm"
                variant={kind === "reminder" ? "default" : "outline"}
                onClick={() => setKind("reminder")}
              >
                Nhắc hẹn
              </Button>
            </div>
          ) : null}

          <div className="flex flex-col gap-1.5">
            <Label className="text-xs text-muted-foreground" htmlFor="board-item-title">
              Nội dung
            </Label>
            <Textarea
              id="board-item-title"
              rows={3}
              value={title}
              onChange={(e) => setTitle(e.target.value)}
              placeholder={
                kind === "reminder" ? "Nhập nội dung nhắc hẹn..." : "Nhập nội dung ghi chú..."
              }
            />
          </div>

          {kind === "reminder" ? (
            <>
              <div className="flex flex-col gap-1.5">
                <Label className="text-xs text-muted-foreground" htmlFor="board-item-time">
                  Thời gian
                </Label>
                <Input
                  id="board-item-time"
                  type="datetime-local"
                  value={scheduleInput}
                  onChange={(e) => setScheduleInput(e.target.value)}
                />
              </div>

              <div className="flex flex-col gap-1.5">
                <Label className="text-xs text-muted-foreground" htmlFor="board-item-repeat">
                  Lặp lại
                </Label>
                <Select
                  value={repeatSelectValue}
                  onValueChange={(value) => {
                    if (value !== null) {
                      setRepeat(parseSelectRepeatValue(value));
                    }
                  }}
                >
                  <SelectTrigger id="board-item-repeat" className="w-full text-xs">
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
                        {formatRepeatLabel(repeat)}
                      </SelectItem>
                    ) : null}
                  </SelectContent>
                </Select>
              </div>

              <div className="flex items-center justify-between gap-2">
                <Label htmlFor="board-item-only-me" className="text-xs font-normal text-foreground">
                  Chỉ mình tôi thấy nhắc hẹn này
                </Label>
                <Switch
                  id="board-item-only-me"
                  size="sm"
                  checked={onlyMe}
                  onCheckedChange={setOnlyMe}
                />
              </div>
            </>
          ) : null}

          <div className="flex items-center justify-between gap-2">
            <Label htmlFor="board-item-pin" className="text-xs font-normal text-foreground">
              Ghim lên đầu cuộc trò chuyện
            </Label>
            <Switch
              id="board-item-pin"
              size="sm"
              checked={pinToBoard}
              onCheckedChange={setPinToBoard}
            />
          </div>

          {validationError ? <p className="text-xs text-destructive">{validationError}</p> : null}
        </div>

        <DialogFooter>
          <Button type="button" variant="outline" size="sm" onClick={() => onOpenChange(false)}>
            Hủy
          </Button>
          <Button type="button" size="sm" disabled={pending} onClick={() => void handleSubmit()}>
            {pending ? "Đang lưu..." : "Lưu"}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
