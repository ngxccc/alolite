import { useEffect, useState } from "react";
import { CalendarIcon } from "lucide-react";
import { Button } from "@/shared/ui/button";
import { Calendar } from "@/shared/ui/calendar";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/shared/ui/dialog";
import { Label } from "@/shared/ui/label";
import { Popover, PopoverContent, PopoverTrigger } from "@/shared/ui/popover";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/shared/ui/select";
import { Switch } from "@/shared/ui/switch";
import { Textarea } from "@/shared/ui/textarea";
import {
  formatBoardTimestamp,
  formatReminderRelativeTime,
  formatRepeatLabel,
} from "@/shared/domain/board";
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
  { value: "weekly_custom", label: "Chọn ngày trong tuần" },
  { value: "monthly", label: "Hằng tháng" },
  { value: "yearly", label: "Hằng năm" },
] as const;

type QuickTimePreset = "15m" | "30m" | "tomorrow_9" | "custom";

function computeQuickPresetDate(preset: Exclude<QuickTimePreset, "custom">): Date {
  const now = new Date();
  if (preset === "15m") {
    return new Date(now.getTime() + 15 * 60_000);
  }
  if (preset === "30m") {
    return new Date(now.getTime() + 30 * 60_000);
  }
  const tomorrow = new Date(now);
  tomorrow.setDate(tomorrow.getDate() + 1);
  tomorrow.setHours(9, 0, 0, 0);
  return tomorrow;
}

const WEEKDAY_CHOICES = [
  { code: "MO", label: "T2" },
  { code: "TU", label: "T3" },
  { code: "WE", label: "T4" },
  { code: "TH", label: "T5" },
  { code: "FR", label: "T6" },
  { code: "SA", label: "T7" },
  { code: "SU", label: "CN" },
] as const;

const HOURS = Array.from({ length: 24 }, (_, i) => String(i).padStart(2, "0"));
const MINUTES = Array.from({ length: 60 }, (_, i) => String(i).padStart(2, "0"));

function resolveInitialSchedule(ms: number): Date {
  return new Date(ms > 0 ? ms : Date.now() + 3_600_000);
}

function weekdayCodeForDate(date: Date): string {
  const map = ["SU", "MO", "TU", "WE", "TH", "FR", "SA"] as const;
  return map[date.getDay()] ?? "MO";
}

function repeatToSelectValue(mode: ReminderRepeatMode, repeatDays: string[]): string {
  if (mode === "weekly" && repeatDays.length > 0) {
    return "weekly_custom";
  }
  return typeof mode === "string" ? mode : `unknown:${mode.unknown}`;
}

function parseSelectRepeatValue(value: string): ReminderRepeatMode {
  if (value === "weekly_custom") {
    return "weekly";
  }
  if (
    value === "none" ||
    value === "daily" ||
    value === "weekly" ||
    value === "monthly" ||
    value === "yearly"
  ) {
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
  const [scheduleDate, setScheduleDate] = useState<Date>(() => resolveInitialSchedule(-1));
  const [timePreset, setTimePreset] = useState<QuickTimePreset>("custom");
  const [datePopoverOpen, setDatePopoverOpen] = useState(false);
  const [repeat, setRepeat] = useState<ReminderRepeatMode>("none");
  const [repeatDays, setRepeatDays] = useState<string[]>([]);
  const [pinToBoard, setPinToBoard] = useState(false);
  const [onlyMe, setOnlyMe] = useState(false);
  const [validationError, setValidationError] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    const resolvedKind =
      editingTopic?.kind === "reminder" ? "reminder" : editingTopic ? "note" : initialKind;
    setKind(resolvedKind);
    setTitle(editingTopic?.title ?? "");
    setScheduleDate(resolveInitialSchedule(editingTopic?.start_time ?? -1));
    setTimePreset("custom");
    setDatePopoverOpen(false);
    setRepeat(editingTopic?.repeat ?? "none");
    setRepeatDays(editingTopic?.repeat_days ?? []);
    setPinToBoard(editingTopic?.is_pinned ?? false);
    setOnlyMe(editingTopic?.only_me ?? false);
    setValidationError(null);
  }, [open, editingTopic, initialKind]);

  const handleSelectDate = (day: Date | undefined) => {
    if (!day) return;
    setTimePreset("custom");
    setScheduleDate((prev) => {
      const next = new Date(day);
      next.setHours(prev.getHours(), prev.getMinutes(), 0, 0);
      return next;
    });
  };

  const handleSelectQuickPreset = (preset: QuickTimePreset) => {
    setTimePreset(preset);
    if (preset === "custom") {
      setDatePopoverOpen(true);
      return;
    }
    setScheduleDate(computeQuickPresetDate(preset));
    setDatePopoverOpen(false);
  };

  const handleChangeHour = (hourStr: string | null) => {
    if (hourStr === null) return;
    const hour = Number(hourStr);
    if (!Number.isInteger(hour)) return;
    setScheduleDate((prev) => {
      const next = new Date(prev);
      next.setHours(hour, prev.getMinutes(), 0, 0);
      return next;
    });
  };

  const handleChangeMinute = (minuteStr: string | null) => {
    if (minuteStr === null) return;
    const minute = Number(minuteStr);
    if (!Number.isInteger(minute)) return;
    setScheduleDate((prev) => {
      const next = new Date(prev);
      next.setHours(prev.getHours(), minute, 0, 0);
      return next;
    });
  };

  const toggleWeekday = (code: string) => {
    setRepeatDays((prev) =>
      prev.includes(code) ? prev.filter((item) => item !== code) : [...prev, code],
    );
  };

  const handleSubmit = async () => {
    const trimmed = title.trim();
    if (!trimmed) {
      setValidationError("Vui lòng nhập nội dung.");
      return;
    }

    let startTime: number | null = null;
    if (kind === "reminder") {
      const parsed = scheduleDate.getTime();
      if (!Number.isFinite(parsed) || parsed <= 0) {
        setValidationError("Thời gian nhắc hẹn không hợp lệ.");
        return;
      }
      if (repeatSelectValue === "weekly_custom" && repeatDays.length === 0) {
        setValidationError("Vui lòng chọn ít nhất một ngày lặp lại.");
        return;
      }
      startTime = parsed;
    }

    setValidationError(null);
    const topicKind: BoardItemKind = kind === "reminder" ? "reminder" : "note";
    const isCustomWeek = kind === "reminder" && repeatSelectValue === "weekly_custom";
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
        repeat_days: isCustomWeek ? repeatDays : [],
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

  const repeatSelectValue = repeatToSelectValue(repeat, repeatDays);
  const unknownRepeatCode =
    typeof repeat === "object" && "unknown" in repeat ? repeat.unknown : null;
  const selectedRepeatLabel =
    REPEAT_OPTIONS.find((opt) => opt.value === repeatSelectValue)?.label ??
    formatRepeatLabel(repeat, repeatDays);
  const hourValue = String(scheduleDate.getHours()).padStart(2, "0");
  const minuteValue = String(scheduleDate.getMinutes()).padStart(2, "0");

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
                <span className="text-xs text-muted-foreground">Chọn nhanh thời gian</span>
                <div className="flex flex-wrap gap-1.5">
                  {(
                    [
                      { id: "15m", label: "15 phút" },
                      { id: "30m", label: "30 phút" },
                      { id: "tomorrow_9", label: "9:00 ngày mai" },
                      { id: "custom", label: "Khác" },
                    ] as const
                  ).map((preset) => (
                    <Button
                      key={preset.id}
                      type="button"
                      size="xs"
                      variant={timePreset === preset.id ? "default" : "outline"}
                      onClick={() => handleSelectQuickPreset(preset.id)}
                      className="rounded-full"
                    >
                      {preset.label}
                    </Button>
                  ))}
                </div>
              </div>

              <div className="flex flex-col gap-1.5">
                <Label className="text-xs text-muted-foreground" htmlFor="board-item-time">
                  Thời gian
                </Label>
                <Popover open={datePopoverOpen} onOpenChange={setDatePopoverOpen}>
                  <PopoverTrigger
                    render={
                      <Button
                        id="board-item-time"
                        type="button"
                        variant="outline"
                        className="w-full justify-between gap-2 text-xs font-normal tabular-nums"
                      />
                    }
                  >
                    <span>
                      {formatReminderRelativeTime(scheduleDate.getTime())} (
                      {formatBoardTimestamp(scheduleDate.getTime())})
                    </span>
                    <CalendarIcon
                      className="h-3.5 w-3.5 text-muted-foreground"
                      aria-hidden="true"
                    />
                  </PopoverTrigger>
                  <PopoverContent className="w-auto p-0" align="start">
                    <Calendar mode="single" selected={scheduleDate} onSelect={handleSelectDate} />
                    <div className="flex items-center justify-between gap-2 border-t border-border p-3">
                      <span className="text-xs text-muted-foreground">Giờ nhắc</span>
                      <div className="flex items-center gap-1.5">
                        <Select value={hourValue} onValueChange={handleChangeHour}>
                          <SelectTrigger
                            aria-label="Chọn giờ"
                            size="sm"
                            className="w-16 text-xs tabular-nums"
                          >
                            <SelectValue>{hourValue}</SelectValue>
                          </SelectTrigger>
                          <SelectContent>
                            {HOURS.map((h) => (
                              <SelectItem key={h} value={h}>
                                {h}
                              </SelectItem>
                            ))}
                          </SelectContent>
                        </Select>
                        <span className="text-xs text-muted-foreground">:</span>
                        <Select value={minuteValue} onValueChange={handleChangeMinute}>
                          <SelectTrigger
                            aria-label="Chọn phút"
                            size="sm"
                            className="w-16 text-xs tabular-nums"
                          >
                            <SelectValue>{minuteValue}</SelectValue>
                          </SelectTrigger>
                          <SelectContent>
                            {MINUTES.map((m) => (
                              <SelectItem key={m} value={m}>
                                {m}
                              </SelectItem>
                            ))}
                          </SelectContent>
                        </Select>
                      </div>
                    </div>
                  </PopoverContent>
                </Popover>
              </div>

              <div className="flex flex-col gap-1.5">
                <Label className="text-xs text-muted-foreground" htmlFor="board-item-repeat">
                  Lặp lại
                </Label>
                <Select
                  value={repeatSelectValue}
                  onValueChange={(value) => {
                    if (value === null) return;
                    setRepeat(parseSelectRepeatValue(value));
                    if (value === "weekly_custom") {
                      setRepeatDays((prev) =>
                        prev.length > 0 ? prev : [weekdayCodeForDate(scheduleDate)],
                      );
                    } else {
                      setRepeatDays([]);
                    }
                  }}
                >
                  <SelectTrigger id="board-item-repeat" className="w-full text-xs">
                    <SelectValue>{selectedRepeatLabel}</SelectValue>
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

                {repeatSelectValue === "weekly_custom" ? (
                  <div className="flex flex-wrap gap-1 pt-1">
                    {WEEKDAY_CHOICES.map((day) => {
                      const active = repeatDays.includes(day.code);
                      return (
                        <Button
                          key={day.code}
                          type="button"
                          size="xs"
                          variant={active ? "default" : "outline"}
                          aria-pressed={active}
                          onClick={() => toggleWeekday(day.code)}
                          className="min-w-9 flex-1"
                        >
                          {day.label}
                        </Button>
                      );
                    })}
                  </div>
                ) : null}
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
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => onOpenChange(false)}
            disabled={pending}
          >
            Hủy
          </Button>
          <Button type="button" size="sm" onClick={() => void handleSubmit()} disabled={pending}>
            {pending ? "Đang lưu..." : "Lưu"}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
