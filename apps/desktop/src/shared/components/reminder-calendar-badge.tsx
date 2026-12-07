import { formatCalendarBadge } from "@/shared/domain/board";
import { cn } from "cn";

interface ReminderCalendarBadgeProps {
  ms: number;
  size?: "sm" | "md";
}

export function ReminderCalendarBadge({ ms, size = "md" }: ReminderCalendarBadgeProps) {
  const badge = formatCalendarBadge(ms);
  const weekday = badge?.weekday ?? "NHẮC HẸN";
  const day = badge?.day ?? "--";
  const month = badge?.month ?? "";

  return (
    <div
      className={cn(
        "flex shrink-0 flex-col overflow-hidden rounded-lg border border-border bg-card shadow-xs select-none",
        size === "sm" ? "w-14" : "w-16",
      )}
    >
      <div className="bg-primary px-1 py-0.5 text-center text-[9px] font-bold tracking-wider text-primary-foreground uppercase">
        {weekday}
      </div>
      <div className="flex flex-col items-center justify-center px-1.5 py-1.5">
        <span
          className={cn(
            "leading-none font-bold text-foreground tabular-nums",
            size === "sm" ? "text-lg" : "text-2xl",
          )}
        >
          {day}
        </span>
        {month ? (
          <span className="mt-1 text-[9px] font-semibold tracking-wide text-muted-foreground uppercase">
            {month}
          </span>
        ) : null}
      </div>
    </div>
  );
}
