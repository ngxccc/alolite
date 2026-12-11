import { isCloudThread } from "@/shared/domain/threads";
import { ChevronUp } from "lucide-react";
import { getIpcClient } from "@/shared/api/ipc";
import type { Thread } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { useChatStore } from "@/stores";

interface LocalHistoryPageState {
  hasMore: boolean;
  beforeTs: number | null;
  beforeMsgId: string | null;
}

interface ChatHistoryBannersProps {
  thread: Thread;
  canShowMoreLocal: boolean;
  localHistoryPage?: LocalHistoryPageState;
  reachedStart: boolean;
}

export function ChatHistoryBanners({
  thread,
  canShowMoreLocal,
  localHistoryPage,
  reachedStart,
}: ChatHistoryBannersProps) {
  const expandRenderLimit = useChatStore((s) => s.expandRenderLimit);
  const hasMoreInStore = Boolean(localHistoryPage?.hasMore && localHistoryPage.beforeTs !== null);
  const showLocalButton = canShowMoreLocal || hasMoreInStore;
  if (!showLocalButton && reachedStart) return null;

  const handleLoadMoreLocal = () => {
    expandRenderLimit(thread.id, 150);
    if (
      !canShowMoreLocal &&
      hasMoreInStore &&
      localHistoryPage &&
      localHistoryPage.beforeTs !== null
    ) {
      void (getIpcClient().isTauriRuntime()
        ? getIpcClient().loadGroupHistory(
            thread.id,
            thread.is_group,
            thread.messages.length,
            false,
            {
              beforeTs: localHistoryPage.beforeTs,
              beforeMsgId: localHistoryPage.beforeMsgId,
              limit: 150,
            },
          )
        : Promise.resolve());
    }
  };

  return (
    <div className="mb-3 flex flex-col items-center gap-2">
      {showLocalButton ? (
        <Button
          type="button"
          variant="ghost"
          className="flex h-auto cursor-pointer items-center gap-1.5 self-center rounded-full bg-[rgba(255,255,255,0.05)] px-4 py-1 text-xs text-muted-foreground transition hover:bg-[rgba(255,255,255,0.09)] active:scale-95"
          onClick={handleLoadMoreLocal}
        >
          <ChevronUp className="h-3 w-3" />
          Xem thêm tin cũ trong máy
        </Button>
      ) : null}
      {!reachedStart && (thread.is_group || isCloudThread(thread)) ? (
        <Button
          type="button"
          variant="ghost"
          className="flex h-auto cursor-pointer items-center gap-1.5 self-center rounded-full bg-[rgba(255,255,255,0.05)] px-4 py-1 text-xs text-muted-foreground transition hover:bg-[rgba(255,255,255,0.09)] active:scale-95"
          onClick={() =>
            void (getIpcClient().isTauriRuntime()
              ? getIpcClient().loadGroupHistory(
                  thread.id,
                  thread.is_group,
                  thread.messages.length,
                  true,
                )
              : Promise.resolve())
          }
        >
          <ChevronUp className="h-3 w-3" />
          Tải lịch sử cũ từ máy chủ
        </Button>
      ) : null}
    </div>
  );
}
