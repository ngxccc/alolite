import { useState } from "react";
import { Forward, Search } from "lucide-react";
import { getIpcClient } from "@/shared/api/ipc";
import { stripFallbackMediaPrefix } from "@/shared/domain/messages";
import type { ChatMessage } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { UserAvatar } from "@/shared/ui/user-avatar";
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/shared/ui/dialog";
import { Input } from "@/shared/ui/input";
import { ScrollArea } from "@/shared/ui/scroll-area";
import { matchesVnQuery } from "@/shared/utils/text";
import { useAuthStore, useChatStore, useUIStore } from "@/stores";
import { runSequentialBatch } from "../utils/multi-select";

export function ForwardModal() {
  const forwardMsg = useChatStore((s) => s.forwardMsg);
  const forwardBatch = useChatStore((s) => s.forwardBatch);
  if (!forwardMsg && forwardBatch.length === 0) return null;
  const items = forwardBatch.length > 0 ? forwardBatch : forwardMsg ? [forwardMsg] : [];
  return <ForwardModalBody items={items} isBatch={forwardBatch.length > 0} />;
}

function ForwardModalBody({ items, isBatch }: { items: ChatMessage[]; isBatch: boolean }) {
  const setForwardMsg = useChatStore((s) => s.setForwardMsg);
  const setForwardBatch = useChatStore((s) => s.setForwardBatch);
  const clearSelectionMode = useChatStore((s) => s.clearSelectionMode);
  const threads = useChatStore((s) => s.threads);
  const showToast = useUIStore((s) => s.showToast);
  const [filter, setFilter] = useState("");

  const first = items[0];
  const preview =
    items.length > 1
      ? `${items.length} tin nhắn đã chọn`
      : first?.sticker_id
        ? "[Nhãn dán]"
        : stripFallbackMediaPrefix(first?.text ?? "").slice(0, 80);
  const candidates = threads.filter(
    (t) => !t.presentation.hidden && matchesVnQuery(t.name, filter),
  );

  const closeModal = () => {
    setForwardMsg(null);
    setForwardBatch([]);
  };

  return (
    <Dialog open onOpenChange={(open) => !open && closeModal()}>
      <DialogContent className="max-w-md overflow-hidden">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2 text-base font-semibold">
            <Forward className="h-4.5 w-4.5 text-primary" aria-hidden="true" />{" "}
            {items.length > 1 ? `Chuyển tiếp ${items.length} tin nhắn` : "Chuyển tiếp tin nhắn"}
          </DialogTitle>
        </DialogHeader>

        <div className="flex min-w-0 flex-col gap-3 p-4">
          <div className="truncate rounded-md bg-muted px-3 py-2 text-sm text-muted-foreground">
            Nội dung: {preview}
          </div>

          <div className="relative flex items-center">
            <Search
              className="pointer-events-none absolute left-3 h-4 w-4 text-muted-foreground"
              aria-hidden="true"
            />
            <Input
              aria-label="Tìm hội thoại để chuyển tiếp"
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
              placeholder="Tìm hội thoại…"
              className="h-9 pl-9 text-sm"
              autoFocus
            />
          </div>

          <ScrollArea className="max-h-72 **:data-[slot=scroll-area-viewport]:max-h-72">
            <div className="flex flex-col gap-0.5">
              {candidates.length === 0 ? (
                <div className="py-6 text-center text-sm text-muted-foreground">
                  Không tìm thấy hội thoại phù hợp
                </div>
              ) : null}
              {candidates.map((t) => (
                <Button
                  key={t.id}
                  type="button"
                  variant="ghost"
                  onClick={() => {
                    void runSequentialBatch(
                      items,
                      (item) => getIpcClient().forwardMessage(t.id, t.is_group, item),
                      { getSessionKey: () => useAuthStore.getState().uin },
                    ).then(({ failed, aborted, lastError }) => {
                      if (aborted) return;
                      if (failed > 0) {
                        const detail = lastError ? `: ${lastError}` : "";
                        showToast(
                          `Không thể chuyển tiếp ${failed}/${items.length} tin nhắn${detail}`,
                          "error",
                        );
                      }
                    });
                    closeModal();
                    if (isBatch) {
                      clearSelectionMode();
                    }
                    showToast(
                      items.length > 1
                        ? `Đang chuyển tiếp ${items.length} tin nhắn tới ${t.name}`
                        : `Đang chuyển tiếp tới ${t.name}`,
                    );
                  }}
                  className="flex h-auto cursor-pointer items-center justify-start gap-3 rounded-md px-2.5 py-2 text-left text-sm font-medium transition hover:bg-accent hover:text-accent-foreground"
                >
                  <UserAvatar
                    id={t.id}
                    name={t.name}
                    avatarUrl={t.avatar}
                    isGroup={t.is_group}
                    size={36}
                  />
                  <span className="truncate">{t.is_group ? `[Nhóm] ${t.name}` : t.name}</span>
                </Button>
              ))}
            </div>
          </ScrollArea>
        </div>
      </DialogContent>
    </Dialog>
  );
}
