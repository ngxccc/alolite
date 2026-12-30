import { useMemo, useState } from "react";
import { History, Trash2 } from "lucide-react";
import { useChatStore, useUIStore } from "@/stores";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/shared/ui/dialog";
import { ScrollArea } from "@/shared/ui/scroll-area";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/shared/ui/tabs";
import {
  collectRecalledMessages,
  loadDismissedRecalledKeys,
  mergeClearedKeys,
  saveDismissedRecalledKeys,
} from "@/features/chat/utils/recalled-log";

interface RecalledMessagesDrawerProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  threadId: string;
}

function formatTs(ts: number): string {
  if (!Number.isFinite(ts) || ts <= 0) return "";
  try {
    return new Date(ts).toLocaleString("vi-VN", {
      hour: "2-digit",
      minute: "2-digit",
      day: "2-digit",
      month: "2-digit",
    });
  } catch {
    return "";
  }
}

export function RecalledMessagesDrawer({
  open,
  onOpenChange,
  threadId,
}: RecalledMessagesDrawerProps) {
  const threads = useChatStore((s) => s.threads);
  const showToast = useUIStore((s) => s.showToast);
  const [activeTab, setActiveTab] = useState<"thread" | "all">("thread");
  const [dismissedKeys, setDismissedKeys] = useState<Set<string>>(() =>
    loadDismissedRecalledKeys(),
  );

  const threadEntries = useMemo(
    () => collectRecalledMessages(threads, { threadId, dismissedKeys }),
    [threads, threadId, dismissedKeys],
  );
  const allEntries = useMemo(
    () => collectRecalledMessages(threads, { dismissedKeys }),
    [threads, dismissedKeys],
  );

  const clearEntries = (keys: readonly string[], scopeLabel: string) => {
    if (keys.length === 0) return;
    const next = mergeClearedKeys(dismissedKeys, keys);
    if (!saveDismissedRecalledKeys(next)) {
      showToast("Không thể lưu trạng thái xóa (có thể vượt dung lượng bộ nhớ cục bộ).", "error");
      return;
    }
    setDismissedKeys(next);
    showToast(`Đã xóa ${keys.length} mục khỏi nhật ký thu hồi (${scopeLabel}).`, "success");
  };

  const renderList = (
    entries: ReturnType<typeof collectRecalledMessages>,
    showThreadName: boolean,
  ) => {
    if (entries.length === 0) {
      return (
        <div className="flex flex-col items-center justify-center gap-2 py-12 text-center text-sm text-muted-foreground">
          <History className="h-6 w-6 opacity-50" aria-hidden="true" />
          <span>Chưa có tin nhắn đã thu hồi nào trong mục này.</span>
        </div>
      );
    }

    return (
      <div className="divide-y divide-border">
        {entries.map((entry) => (
          <div key={entry.key} className="flex flex-col gap-1.5 px-1 py-3">
            <div className="flex items-center justify-between gap-2 text-xs">
              <div className="flex min-w-0 items-center gap-1.5">
                <span className="truncate font-medium text-foreground">
                  {entry.msg.is_outgoing ? "Bạn" : entry.msg.sender || "Không rõ"}
                </span>
                {showThreadName ? (
                  <Badge variant="secondary" className="max-w-36 truncate">
                    {entry.threadName}
                  </Badge>
                ) : null}
              </div>
              <span className="shrink-0 text-muted-foreground tabular-nums">
                {formatTs(entry.msg.ts)}
              </span>
            </div>
            {entry.msg.text ? (
              <p className="text-sm leading-relaxed wrap-break-word text-foreground">
                {entry.msg.text}
              </p>
            ) : (
              <p className="text-xs text-muted-foreground italic">
                Tin nhắn không có nội dung văn bản
              </p>
            )}
            {entry.mediaUrl ? (
              <img
                src={entry.mediaUrl}
                alt="Ảnh đã thu hồi"
                loading="lazy"
                className="mt-1 max-h-36 w-fit rounded-md border border-border object-cover"
              />
            ) : null}
          </div>
        ))}
      </div>
    );
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-lg">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            <History className="h-4.5 w-4.5 text-muted-foreground" aria-hidden="true" />
            Nhật ký tin nhắn đã thu hồi
          </DialogTitle>
          <DialogDescription>
            Hiển thị các tin nhắn đã thu hồi được lưu khi bật chế độ giữ lại tin nhắn.
          </DialogDescription>
        </DialogHeader>

        <Tabs
          value={activeTab}
          onValueChange={(val: unknown) => {
            if (val === "thread" || val === "all") setActiveTab(val);
          }}
        >
          <div className="flex items-center justify-between gap-2">
            <TabsList>
              <TabsTrigger value="thread" className="tabular-nums">
                Hội thoại này ({threadEntries.length})
              </TabsTrigger>
              <TabsTrigger value="all" className="tabular-nums">
                Tất cả ({allEntries.length})
              </TabsTrigger>
            </TabsList>

            <Button
              type="button"
              variant="ghost"
              size="sm"
              disabled={(activeTab === "thread" ? threadEntries : allEntries).length === 0}
              onClick={() =>
                activeTab === "thread"
                  ? clearEntries(
                      threadEntries.map((e) => e.key),
                      "hội thoại này",
                    )
                  : clearEntries(
                      allEntries.map((e) => e.key),
                      "tất cả",
                    )
              }
            >
              <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
              {activeTab === "thread" ? "Xóa mục này" : "Xóa tất cả"}
            </Button>
          </div>

          <ScrollArea className="mt-2 h-80 pr-3">
            <TabsContent value="thread">{renderList(threadEntries, false)}</TabsContent>
            <TabsContent value="all">{renderList(allEntries, true)}</TabsContent>
          </ScrollArea>
        </Tabs>
      </DialogContent>
    </Dialog>
  );
}
