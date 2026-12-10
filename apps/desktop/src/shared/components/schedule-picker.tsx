import { lazy, Suspense, useState } from "react";
import { CalendarIcon, X } from "lucide-react";
import { Button } from "@/shared/ui/button";

const Calendar = lazy(() => import("@/shared/ui/calendar").then((m) => ({ default: m.Calendar })));
import { Popover, PopoverContent, PopoverTrigger } from "@/shared/ui/popover";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/shared/ui/select";
import { formatBoardTimestamp, formatReminderRelativeTime } from "@/shared/domain/board";

const HOURS = Array.from({ length: 24 }, (_, i) => String(i).padStart(2, "0"));
const MINUTES = Array.from({ length: 60 }, (_, i) => String(i).padStart(2, "0"));

function defaultScheduleDate(): Date {
  return new Date(Date.now() + 3_600_000);
}

interface SchedulePickerProps {
  id?: string;
  value: Date | null;
  onChange: (next: Date | null) => void;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  clearable?: boolean;
  timeLabel?: string;
  placeholder?: string;
}

export function SchedulePicker({
  id,
  value,
  onChange,
  open: controlledOpen,
  onOpenChange: controlledOnOpenChange,
  clearable = false,
  timeLabel = "Giờ nhắc",
  placeholder = "Không đặt hạn",
}: SchedulePickerProps) {
  const [internalOpen, setInternalOpen] = useState(false);
  const open = controlledOpen ?? internalOpen;
  const setOpen = controlledOnOpenChange ?? setInternalOpen;

  const activeDate = value ?? defaultScheduleDate();
  const hourValue = String(activeDate.getHours()).padStart(2, "0");
  const minuteValue = String(activeDate.getMinutes()).padStart(2, "0");

  const handleSelectDate = (day: Date | undefined) => {
    if (!day) return;
    const base = value ?? defaultScheduleDate();
    const next = new Date(day);
    next.setHours(base.getHours(), base.getMinutes(), 0, 0);
    onChange(next);
  };

  const handleChangeHour = (hourStr: string | null) => {
    if (hourStr === null) return;
    const hour = Number(hourStr);
    if (!Number.isInteger(hour)) return;
    const base = value ?? defaultScheduleDate();
    const next = new Date(base);
    next.setHours(hour, base.getMinutes(), 0, 0);
    onChange(next);
  };

  const handleChangeMinute = (minuteStr: string | null) => {
    if (minuteStr === null) return;
    const minute = Number(minuteStr);
    if (!Number.isInteger(minute)) return;
    const base = value ?? defaultScheduleDate();
    const next = new Date(base);
    next.setHours(base.getHours(), minute, 0, 0);
    onChange(next);
  };

  return (
    <div className="flex items-center gap-1.5">
      <Popover open={open} onOpenChange={setOpen}>
        <PopoverTrigger
          render={
            <Button
              id={id}
              type="button"
              variant="outline"
              className="min-w-0 flex-1 justify-between gap-2 text-xs font-normal tabular-nums"
            />
          }
        >
          <span className={value ? "truncate text-foreground" : "truncate text-muted-foreground"}>
            {value
              ? `${formatReminderRelativeTime(value.getTime())} (${formatBoardTimestamp(value.getTime())})`
              : placeholder}
          </span>
          <CalendarIcon className="h-3.5 w-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
        </PopoverTrigger>
        <PopoverContent className="w-auto p-0" align="start">
          {open ? (
            <Suspense fallback={<div className="h-74 w-63" />}>
              <Calendar mode="single" selected={value ?? undefined} onSelect={handleSelectDate} />
            </Suspense>
          ) : null}
          <div className="flex items-center justify-between gap-2 border-t border-border p-3">
            <span className="text-xs text-muted-foreground">{timeLabel}</span>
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
      {clearable && value ? (
        <Button
          type="button"
          variant="ghost"
          size="icon-sm"
          aria-label="Xóa hạn hoàn thành"
          onClick={() => onChange(null)}
          className="shrink-0 text-muted-foreground hover:text-foreground"
        >
          <X className="h-3.5 w-3.5" aria-hidden="true" />
        </Button>
      ) : null}
    </div>
  );
}
