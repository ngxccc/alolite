import { Maximize2, RefreshCw, Square } from "lucide-react";
import { cancelPhoneSync } from "@/shared/commands";
import { Button } from "@/shared/ui/button";
import { Progress } from "@/shared/ui/progress";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/shared/ui/tooltip";
import { useAuthStore, useChatStore, useUIStore } from "@/stores";

export function formatPhoneSyncPercent(ratio: number | undefined): number {
  const value = ratio ?? 0;
  return Math.round(Math.max(0.05, Math.min(1, value)) * 100);
}

export function shouldShowPhoneSyncBar(state: {
  loggedIn: boolean;
  phoneSyncRunning: boolean;
  phoneSyncOpen: boolean;
}): boolean {
  return state.loggedIn && state.phoneSyncRunning && !state.phoneSyncOpen;
}

export function PhoneSyncBar() {
  const loggedIn = useAuthStore((s) => s.loggedIn);
  const phoneSyncRunning = useChatStore((s) => s.phoneSyncRunning);
  const phoneSyncProgress = useChatStore((s) => s.phoneSyncProgress);
  const phoneSyncOpen = useUIStore((s) => s.phoneSyncOpen);
  const setPhoneSyncOpen = useUIStore((s) => s.setPhoneSyncOpen);

  if (!shouldShowPhoneSyncBar({ loggedIn, phoneSyncRunning, phoneSyncOpen })) {
    return null;
  }

  const percent = formatPhoneSyncPercent(phoneSyncProgress?.current);
  const stage = phoneSyncProgress?.stage || "Đang đồng bộ tin nhắn từ điện thoại…";

  return (
    <div
      role="status"
      aria-live="polite"
      aria-label="Tiến trình đồng bộ tin nhắn từ điện thoại"
      className="fixed bottom-3 left-18 z-40 w-70 rounded-lg border border-border bg-card px-3 py-2.5 shadow-lg"
    >
      <div className="flex items-center justify-between gap-2">
        <div className="flex min-w-0 items-center gap-1.5 text-xs font-medium text-foreground">
          <RefreshCw
            className="h-3.5 w-3.5 shrink-0 animate-spin text-primary"
            aria-hidden="true"
          />
          <span className="truncate">Đồng bộ điện thoại</span>
          <span className="shrink-0 text-muted-foreground tabular-nums">{percent}%</span>
        </div>

        <div className="flex shrink-0 items-center gap-1">
          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-xs"
                  aria-label="Xem chi tiết đồng bộ"
                  onClick={() => setPhoneSyncOpen(true)}
                  className="text-muted-foreground hover:text-foreground"
                >
                  <Maximize2 className="h-3 w-3" aria-hidden="true" />
                </Button>
              }
            />
            <TooltipContent>Xem chi tiết đồng bộ</TooltipContent>
          </Tooltip>

          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-xs"
                  aria-label="Dừng đồng bộ"
                  onClick={() => void cancelPhoneSync()}
                  className="text-muted-foreground hover:text-destructive"
                >
                  <Square className="h-3 w-3" aria-hidden="true" />
                </Button>
              }
            />
            <TooltipContent>Dừng đồng bộ</TooltipContent>
          </Tooltip>
        </div>
      </div>

      <Progress
        value={percent}
        aria-label="Tiến trình đồng bộ tin nhắn"
        className="mt-2 **:data-[slot=progress-track]:h-1.5"
      />

      <div className="mt-1.5 truncate text-[11px] text-muted-foreground" title={stage}>
        {stage}
      </div>
    </div>
  );
}
