import type React from "react";
import { Card } from "@/shared/ui/card";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/shared/ui/select";
import { Separator } from "@/shared/ui/separator";
import { Switch } from "@/shared/ui/switch";
import { cn } from "cn";

export function SwitchRow({
  label,
  desc,
  checked,
  disabled = false,
  onChange,
}: {
  label: string;
  desc?: string;
  checked: boolean;
  disabled?: boolean;
  onChange: (v: boolean) => void;
}) {
  return (
    <div
      className={cn(
        "flex min-h-11 items-center justify-between gap-4 px-4 py-2",
        disabled && "opacity-50",
      )}
    >
      <div className="min-w-0 flex-1">
        <div className="text-sm text-foreground">{label}</div>
        {desc ? <div className="mt-0.5 text-xs text-muted-foreground">{desc}</div> : null}
      </div>
      <Switch size="lg" checked={checked} disabled={disabled} onCheckedChange={onChange} />
    </div>
  );
}

export function SelectRow({
  label,
  value,
  onChange,
  options,
}: {
  label: string;
  value: string;
  onChange: (v: string) => void;
  options: { value: string; label: string }[];
}) {
  return (
    <div className="flex min-h-11 items-center justify-between gap-4 px-4 py-2">
      <span className="text-sm text-foreground">{label}</span>
      <Select value={value} items={options} onValueChange={(v) => v && onChange(v)}>
        <SelectTrigger className="h-9.5 min-w-40 border-border bg-canvas text-sm">
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          {options.map((o) => (
            <SelectItem key={o.value} value={o.value}>
              {o.label}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    </div>
  );
}

export function SectionHeading({
  children,
  description,
  action,
}: {
  children: React.ReactNode;
  description?: string;
  action?: React.ReactNode;
}) {
  return (
    <div className="mt-5 mb-2 flex items-end justify-between gap-3 first:mt-0">
      <div className="min-w-0">
        <div className="text-sm font-semibold tracking-tight text-foreground">{children}</div>
        {description ? <p className="mt-0.5 text-xs text-muted-foreground">{description}</p> : null}
      </div>
      {action ? <div className="shrink-0">{action}</div> : null}
    </div>
  );
}

export function SettingCard({
  children,
  className,
}: {
  children: React.ReactNode;
  className?: string;
}) {
  return <Card className={cn("gap-0 overflow-hidden py-0", className)}>{children}</Card>;
}

export function RowDivider() {
  return <Separator className="mx-4 w-auto" />;
}

export function ThemeThumbnail({ mode }: { mode: "light" | "dark" | "system" }) {
  if (mode === "light") {
    return (
      <div className="relative h-18 w-full overflow-hidden rounded border border-[#e4e4e7] bg-[#fafafa]">
        <div className="absolute inset-y-0 left-0 w-[30%] border-r border-[#e4e4e7] bg-white" />
        <div className="absolute right-3 bottom-3 h-3 w-[45%] rounded-sm bg-[#18181b]" />
        <div className="absolute bottom-7 left-[32%] h-3 w-[40%] rounded-sm border border-[#e4e4e7] bg-white" />
        <div className="absolute inset-x-0 top-0 h-3.5 border-b border-[#e4e4e7] bg-white" />
      </div>
    );
  }
  if (mode === "dark") {
    return (
      <div className="relative h-18 w-full overflow-hidden rounded border border-[#27272a] bg-[#09090b]">
        <div className="absolute inset-y-0 left-0 w-[30%] border-r border-[#27272a] bg-[#09090b]" />
        <div className="absolute right-3 bottom-3 h-3 w-[45%] rounded-sm bg-[#27272a]" />
        <div className="absolute bottom-7 left-[32%] h-3 w-[40%] rounded-sm bg-[#18181b]" />
        <div className="absolute inset-x-0 top-0 h-3.5 border-b border-[#27272a] bg-[#09090b]" />
      </div>
    );
  }
  return (
    <div className="relative h-18 w-full overflow-hidden rounded border border-border">
      <div className="absolute inset-y-0 left-0 w-1/2 bg-[#09090b]">
        <div className="absolute inset-y-0 left-0 w-[35%] border-r border-[#27272a] bg-[#09090b]" />
        <div className="absolute inset-x-0 top-0 h-3.5 border-b border-[#27272a] bg-[#09090b]" />
      </div>
      <div className="absolute inset-y-0 right-0 w-1/2 bg-[#fafafa]">
        <div className="absolute inset-x-0 top-0 h-3.5 border-b border-[#e4e4e7] bg-white" />
        <div className="absolute right-2 bottom-3 h-2.5 w-[55%] rounded-sm bg-[#18181b]" />
      </div>
    </div>
  );
}

export function NotifThumbnail({ active }: { active: boolean }) {
  return (
    <div
      className={cn(
        "relative mx-auto flex h-15 w-20 flex-col items-center justify-center rounded border-2",
        active ? "border-primary" : "border-border",
      )}
    >
      <div
        className={cn(
          "h-8 w-14 rounded-t border-2",
          active ? "border-primary" : "border-muted-foreground",
        )}
      >
        {active && <div className="mt-1 ml-1 h-2 w-6 rounded-sm bg-primary/40" />}
      </div>
      <div
        className={cn(
          "h-1.5 w-16 rounded-b border-x-2 border-b-2",
          active ? "border-primary" : "border-muted-foreground",
        )}
      />
    </div>
  );
}
