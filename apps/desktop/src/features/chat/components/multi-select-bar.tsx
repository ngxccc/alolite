import { CheckSquare, Download, Forward, Trash2, X } from "lucide-react";
import { getIpcClient } from "@/shared/api/ipc";
import type { Thread } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { useAuthStore, useChatStore, useSettingsStore, useUIStore } from "@/stores";
import { runSequentialBatch, type SelectionSummary } from "../utils/multi-select";

interface MultiSelectBarProps {
  thread: Thread;
  selectableKeys: readonly string[];
  selectedSet: ReadonlySet<string>;
  selectionSummary: SelectionSummary;
}

export function MultiSelectBar({
  thread,
  selectableKeys,
  selectedSet,
  selectionSummary,
}: MultiSelectBarProps) {
  const selectAllMsgKeys = useChatStore((s) => s.selectAllMsgKeys);
  const clearSelectionMode = useChatStore((s) => s.clearSelectionMode);
  const setForwardBatch = useChatStore((s) => s.setForwardBatch);
  const downloadDir = useSettingsStore((s) => s.settings?.download_dir ?? "");
  const showToast = useUIStore((s) => s.showToast);

  const allSelected =
    selectableKeys.length > 0 && selectableKeys.every((key) => selectedSet.has(key));

  return (
    <div className="flex flex-wrap items-center justify-between gap-2 border-t border-border bg-card px-4 py-3">
      <div className="flex items-center gap-2">
        <span className="text-sm font-medium text-foreground tabular-nums">
          Đã chọn {selectionSummary.total} tin
        </span>
        <Button
          type="button"
          size="sm"
          variant="ghost"
          disabled={selectableKeys.length === 0}
          onClick={() => selectAllMsgKeys(allSelected ? [] : [...selectableKeys])}
          className="h-8 gap-1.5 text-xs"
        >
          <CheckSquare className="h-3.5 w-3.5" aria-hidden="true" />
          {allSelected ? "Bỏ chọn tất cả" : "Chọn tất cả"}
        </Button>
        {selectionSummary.total > 0 && !allSelected ? (
          <Button
            type="button"
            size="sm"
            variant="ghost"
            onClick={() => selectAllMsgKeys([])}
            className="h-8 text-xs"
          >
            Bỏ chọn
          </Button>
        ) : null}
      </div>
      <div className="flex items-center gap-1.5">
        <Button
          type="button"
          size="sm"
          variant="outline"
          disabled={selectionSummary.forwardable.length === 0}
          onClick={() => setForwardBatch(selectionSummary.forwardable)}
          className="h-8 gap-1.5 text-xs"
        >
          <Forward className="h-3.5 w-3.5" aria-hidden="true" />
          Chuyển tiếp
        </Button>
        <Button
          type="button"
          size="sm"
          variant="outline"
          disabled={selectionSummary.downloadable.length === 0}
          onClick={() => {
            const items = selectionSummary.downloadable;
            clearSelectionMode();
            void runSequentialBatch(
              items,
              (item) => getIpcClient().downloadFile(item.url, item.fileName, downloadDir),
              { getSessionKey: () => useAuthStore.getState().uin },
            ).then(({ failed, aborted, lastError }) => {
              if (aborted) return;
              if (failed > 0) {
                const detail = lastError ? `: ${lastError}` : "";
                showToast(`Không thể tải ${failed}/${items.length} tệp${detail}`, "error");
              } else {
                showToast(`Đã tải ${items.length} tệp`);
              }
            });
          }}
          className="h-8 gap-1.5 text-xs"
        >
          <Download className="h-3.5 w-3.5" aria-hidden="true" />
          Tải xuống
        </Button>
        <Button
          type="button"
          size="sm"
          variant="destructive"
          disabled={selectionSummary.deletable.length === 0}
          onClick={() => {
            const items = selectionSummary.deletable;
            const threadId = thread.id;
            const isGroup = thread.is_group;
            clearSelectionMode();
            void runSequentialBatch(
              items,
              (item) => getIpcClient().deleteForMe(threadId, isGroup, item),
              {
                getSessionKey: () => useAuthStore.getState().uin,
              },
            ).then(({ failed, aborted, lastError }) => {
              if (aborted) return;
              if (failed > 0) {
                const detail = lastError ? `: ${lastError}` : "";
                showToast(`Không thể xóa ${failed}/${items.length} tin nhắn${detail}`, "error");
              } else {
                showToast(`Đã xóa ${items.length} tin nhắn`);
              }
            });
          }}
          className="h-8 gap-1.5 text-xs"
        >
          <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
          Xóa phía tôi
        </Button>
        <Button
          type="button"
          size="sm"
          variant="ghost"
          onClick={clearSelectionMode}
          className="h-8 gap-1 text-xs"
        >
          <X className="h-3.5 w-3.5" aria-hidden="true" />
          Hủy
        </Button>
      </div>
    </div>
  );
}
