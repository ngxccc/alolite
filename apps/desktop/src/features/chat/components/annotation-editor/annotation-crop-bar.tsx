import { Button } from "@/shared/ui/button";
import type { AnnotationTool, NormalizedRect } from "@/features/chat/utils/annotation-model";

interface AnnotationCropBarProps {
  tool: AnnotationTool;
  cropDraft: NormalizedRect | null;
  appliedCrop: NormalizedRect | null;
  onApplyCrop: (crop: NormalizedRect) => void;
  onCancelDraft: () => void;
  onClearCrop: () => void;
}

export function AnnotationCropBar({
  tool,
  cropDraft,
  appliedCrop,
  onApplyCrop,
  onCancelDraft,
  onClearCrop,
}: AnnotationCropBarProps) {
  if (tool === "crop" && cropDraft && cropDraft.width >= 8 && cropDraft.height >= 8) {
    return (
      <div className="fixed top-16 left-1/2 z-30 flex -translate-x-1/2 items-center gap-2 rounded-lg border border-border bg-popover/95 px-3 py-1.5 shadow-xl backdrop-blur-md">
        <span className="text-xs text-muted-foreground tabular-nums">
          {Math.round(cropDraft.width)} × {Math.round(cropDraft.height)} px
        </span>
        <Button type="button" size="xs" variant="default" onClick={() => onApplyCrop(cropDraft)}>
          Áp dụng cắt (Enter)
        </Button>
        <Button type="button" size="xs" variant="ghost" onClick={onCancelDraft}>
          Hủy
        </Button>
      </div>
    );
  }

  if (tool === "crop" && appliedCrop) {
    return (
      <div className="fixed top-16 left-1/2 z-30 flex -translate-x-1/2 items-center gap-2 rounded-lg border border-border bg-popover/95 px-3 py-1.5 shadow-xl backdrop-blur-md">
        <span className="text-xs text-muted-foreground tabular-nums">
          Đang cắt: {Math.round(appliedCrop.width)} × {Math.round(appliedCrop.height)} px
        </span>
        <Button type="button" size="xs" variant="secondary" onClick={onClearCrop}>
          Bỏ cắt (Ctrl+A)
        </Button>
      </div>
    );
  }

  return null;
}
