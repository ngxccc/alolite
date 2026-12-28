import type { ComponentProps, ReactNode } from "react";
import { Bell, BellOff, Pin, Settings, UserPlus } from "lucide-react";
import {
  MUTE_DURATION_PRESETS,
  type MuteDurationPresetId,
} from "@/features/threads/utils/mute-presets";
import { Button } from "@/shared/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/shared/ui/dropdown-menu";
import { cn } from "cn";

type ActionBtnProps = {
  icon: ReactNode;
  label: string;
  onClick?: () => void;
  active?: boolean;
} & Omit<ComponentProps<typeof Button>, "children" | "onClick" | "variant" | "type">;

function ActionBtn({ icon, label, onClick, active = false, ...rest }: ActionBtnProps) {
  return (
    <Button
      type="button"
      variant="ghost"
      onClick={onClick}
      className="group flex h-auto w-full min-w-0 cursor-pointer flex-col items-center gap-1.5 px-1 py-0 whitespace-normal hover:bg-transparent"
      {...rest}
    >
      <div
        className={cn(
          "flex h-10 w-10 shrink-0 items-center justify-center rounded-full transition-colors",
          active
            ? "bg-primary/20 text-primary"
            : "bg-secondary text-foreground/80 group-hover:bg-secondary/70",
        )}
      >
        {icon}
      </div>
      <span className="text-center text-[11px] leading-tight text-muted-foreground group-hover:text-foreground">
        {label}
      </span>
    </Button>
  );
}

interface InfoDrawerActionButtonsProps {
  isGroup: boolean;
  muted: boolean;
  pinned: boolean;
  onUnmute: () => void;
  onMuteForPreset: (presetId: MuteDurationPresetId) => void;
  onTogglePin: () => void;
  onAddMembers: () => void;
  onOpenManage: () => void;
}

export function InfoDrawerActionButtons({
  isGroup,
  muted,
  pinned,
  onUnmute,
  onMuteForPreset,
  onTogglePin,
  onAddMembers,
  onOpenManage,
}: InfoDrawerActionButtonsProps) {
  return (
    <div
      className={cn("grid items-start gap-1 px-2 py-4", isGroup ? "grid-cols-4" : "grid-cols-2")}
    >
      {muted ? (
        <ActionBtn
          icon={<BellOff className="h-5 w-5" aria-hidden="true" />}
          label="Bật TB"
          onClick={onUnmute}
          active
        />
      ) : (
        <DropdownMenu>
          <DropdownMenuTrigger
            render={
              <ActionBtn
                icon={<Bell className="h-5 w-5" aria-hidden="true" />}
                label="Tắt thông báo"
              />
            }
          />
          <DropdownMenuContent align="center">
            {MUTE_DURATION_PRESETS.map((opt) => (
              <DropdownMenuItem key={opt.id} onClick={() => onMuteForPreset(opt.id)}>
                {opt.label}
              </DropdownMenuItem>
            ))}
          </DropdownMenuContent>
        </DropdownMenu>
      )}
      <ActionBtn
        icon={<Pin className="h-5 w-5" aria-hidden="true" />}
        label={pinned ? "Bỏ ghim" : "Ghim"}
        onClick={onTogglePin}
        active={pinned}
      />
      {isGroup ? (
        <>
          <ActionBtn
            icon={<UserPlus className="h-5 w-5" aria-hidden="true" />}
            label="Thêm thành viên"
            onClick={onAddMembers}
          />
          <ActionBtn
            icon={<Settings className="h-5 w-5" aria-hidden="true" />}
            label="Quản lý nhóm"
            onClick={onOpenManage}
          />
        </>
      ) : null}
    </div>
  );
}
