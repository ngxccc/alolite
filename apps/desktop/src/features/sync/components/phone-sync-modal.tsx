import { FolderOpen, RefreshCw, Square } from "lucide-react";
import { getIpcClient } from "@/shared/api/ipc";
import { Button } from "@/shared/ui/button";
import { Dialog, DialogContent, DialogTitle } from "@/shared/ui/dialog";
import { Progress } from "@/shared/ui/progress";
import { useChatStore, useUIStore } from "@/stores";

export function PhoneSyncModal() {
  const phoneSyncOpen = useUIStore((s) => s.phoneSyncOpen);
  const setPhoneSyncOpen = useUIStore((s) => s.setPhoneSyncOpen);
  const setSettingsOpen = useUIStore((s) => s.setSettingsOpen);
  const phoneSyncRunning = useChatStore((s) => s.phoneSyncRunning);
  const phoneSyncProgress = useChatStore((s) => s.phoneSyncProgress);
  const setPhoneSyncRunning = useChatStore((s) => s.setPhoneSyncRunning);
  const setPhoneSyncProgress = useChatStore((s) => s.setPhoneSyncProgress);

  if (!phoneSyncOpen) return null;

  const progressRatio = phoneSyncProgress?.current ?? 0;
  const progressStatus = phoneSyncProgress?.stage ?? "";

  return (
    <Dialog open={phoneSyncOpen} onOpenChange={(open) => !open && setPhoneSyncOpen(false)}>
      <DialogContent className="w-full max-w-[min(calc(100%-2rem),30rem)] rounded-lg p-0">
        <div className="border-b border-border px-5 py-4">
          <DialogTitle className="text-base font-medium text-foreground">
            Đồng bộ tin nhắn từ điện thoại
          </DialogTitle>
        </div>

        <div className="flex flex-col gap-3 px-5 py-4">
          <div className="rounded-lg bg-card px-4 py-3 text-sm">
            <div className="mb-2 font-medium text-foreground">
              Các bước thực hiện trên điện thoại:
            </div>
            <div className="text-muted-foreground">1. Mở ứng dụng Zalo trên điện thoại.</div>
            <div
              className={
                (phoneSyncProgress?.current ?? 0) >= 0.4 ||
                /đã xác nhận|đang nén|đang tải|đang giải mã|hoàn tất/i.test(progressStatus)
                  ? "mt-1 text-muted-foreground"
                  : "mt-1 font-medium text-primary"
              }
            >
              2. Khi màn hình hiện "Đồng bộ tin nhắn?", bấm "Đồng bộ ngay".
            </div>
            <div
              className={
                (phoneSyncProgress?.current ?? 0) >= 0.4 ||
                /đã xác nhận|đang nén|đang tải|đang giải mã|hoàn tất/i.test(progressStatus)
                  ? "mt-1 text-muted-foreground"
                  : "mt-1 font-medium text-online"
              }
            >
              3. Xác thực bằng FaceID / Vân tay / Mã PIN trên điện thoại.
            </div>
          </div>

          {phoneSyncRunning ? (
            <div className="flex flex-col gap-2">
              <Progress
                value={Math.round(Math.max(0.05, Math.min(1, progressRatio)) * 100)}
                aria-label="Tiến trình đồng bộ tin nhắn"
                className="**:data-[slot=progress-track]:h-2"
              />
              <div className="text-xs text-muted-foreground">{progressStatus}</div>
            </div>
          ) : progressStatus ? (
            <div className="text-xs text-muted-foreground">{progressStatus}</div>
          ) : null}
        </div>

        <div className="flex items-center justify-between border-t border-border px-5 py-3">
          <Button
            variant="secondary"
            className="h-8 rounded-md px-4 text-sm"
            onClick={() => {
              setPhoneSyncOpen(false);
              setSettingsOpen(true, "sync");
            }}
          >
            <FolderOpen className="h-3.5 w-3.5" /> Nhập từ file cục bộ
          </Button>

          {phoneSyncRunning ? (
            <Button
              variant="destructive"
              className="h-8 rounded-md px-4 text-sm"
              onClick={() => void getIpcClient().cancelPhoneSync()}
            >
              <Square className="h-3.5 w-3.5" /> Dừng đồng bộ
            </Button>
          ) : (
            <Button
              variant="default"
              className="h-8 rounded-md px-4 text-sm"
              onClick={() => {
                setPhoneSyncRunning(true);
                setPhoneSyncProgress({
                  current: 0.05,
                  total: 100,
                  stage: "Đang gửi yêu cầu đồng bộ tin nhắn tới điện thoại…",
                });
                void getIpcClient().syncPhoneMessages(true);
              }}
            >
              <RefreshCw className="h-3.5 w-3.5" /> Bắt đầu đồng bộ ngay
            </Button>
          )}
        </div>
      </DialogContent>
    </Dialog>
  );
}
