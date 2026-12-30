import {
  Check,
  Copy,
  Download,
  Loader2,
  RotateCcw,
  ScanText,
  X,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import { ZOOM_STEP } from "@/features/chat/constants/annotation-palette";
import type { NormalizedRect } from "@/features/chat/utils/annotation-model";
import { Button } from "@/shared/ui/button";
import { DialogTitle } from "@/shared/ui/dialog";
import { Input } from "@/shared/ui/input";
import { Separator } from "@/shared/ui/separator";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/shared/ui/tooltip";

interface AnnotationEditorTopbarProps {
  fileNameDraft: string;
  resolvedFileName: string;
  onFileNameDraftChange: (value: string) => void;
  imageSize: { width: number; height: number } | null;
  appliedCrop: NormalizedRect | null;
  onClearCrop: () => void;
  zoom: number;
  pan: { x: number; y: number };
  onZoomChange: (nextZoom: number) => void;
  onResetView: () => void;
  ocrLoading: boolean;
  exporting: boolean;
  canAttachToChat: boolean;
  onRunOcr: () => void;
  onCopyPng: () => void;
  onDownloadPng: () => void;
  onConfirm: () => void;
  onClose: () => void;
}

export function AnnotationEditorTopbar({
  fileNameDraft,
  resolvedFileName,
  onFileNameDraftChange,
  imageSize,
  appliedCrop,
  onClearCrop,
  zoom,
  pan,
  onZoomChange,
  onResetView,
  ocrLoading,
  exporting,
  canAttachToChat,
  onRunOcr,
  onCopyPng,
  onDownloadPng,
  onConfirm,
  onClose,
}: AnnotationEditorTopbarProps) {
  return (
    <div className="fixed inset-x-0 top-0 z-20 flex h-14 items-center justify-between gap-3 bg-linear-to-b from-canvas/90 via-canvas/70 to-transparent px-4">
      <div className="flex min-w-0 items-center gap-2.5">
        <DialogTitle className="sr-only">Chỉnh sửa ảnh chụp màn hình</DialogTitle>
        <Input
          value={fileNameDraft}
          onChange={(e) => onFileNameDraftChange(e.target.value)}
          onBlur={() => onFileNameDraftChange(resolvedFileName)}
          aria-label="Đổi tên tệp ảnh"
          className="h-8 w-52 border-border/60 bg-background/50 px-2.5 text-xs font-medium text-foreground backdrop-blur-sm focus-visible:ring-1"
        />
        {imageSize ? (
          <span className="hidden text-xs text-muted-foreground tabular-nums sm:inline">
            {imageSize.width} × {imageSize.height}
          </span>
        ) : null}
        {appliedCrop ? (
          <Button
            type="button"
            variant="secondary"
            size="xs"
            title="Khôi phục ảnh gốc (Ctrl+A)"
            onClick={onClearCrop}
          >
            Bỏ cắt ({Math.round(appliedCrop.width)}×{Math.round(appliedCrop.height)})
          </Button>
        ) : null}
      </div>

      <div className="flex items-center gap-1">
        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                type="button"
                variant="ghost"
                size="icon-sm"
                aria-label="Thu nhỏ (Ctrl+-)"
                className="text-muted-foreground hover:bg-accent hover:text-foreground"
                onClick={() => onZoomChange(zoom - ZOOM_STEP)}
              >
                <ZoomOut className="size-4" aria-hidden="true" />
              </Button>
            }
          />
          <TooltipContent>Thu nhỏ (Ctrl + -)</TooltipContent>
        </Tooltip>

        <Button
          type="button"
          variant="ghost"
          size="xs"
          onClick={onResetView}
          title="Đặt lại 100% (Ctrl+0)"
          className="min-w-12 px-1.5 text-xs text-muted-foreground tabular-nums"
        >
          {Math.round(zoom * 100)}%
        </Button>

        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                type="button"
                variant="ghost"
                size="icon-sm"
                aria-label="Phóng to (Ctrl++)"
                className="text-muted-foreground hover:bg-accent hover:text-foreground"
                onClick={() => onZoomChange(zoom + ZOOM_STEP)}
              >
                <ZoomIn className="size-4" aria-hidden="true" />
              </Button>
            }
          />
          <TooltipContent>Phóng to (Ctrl + + / Ctrl + Cuộn)</TooltipContent>
        </Tooltip>

        {zoom !== 1 || pan.x !== 0 || pan.y !== 0 ? (
          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  aria-label="Đặt lại góc nhìn"
                  className="text-muted-foreground hover:bg-accent hover:text-foreground"
                  onClick={onResetView}
                >
                  <RotateCcw className="size-4" aria-hidden="true" />
                </Button>
              }
            />
            <TooltipContent>Đặt lại góc nhìn (Ctrl + 0)</TooltipContent>
          </Tooltip>
        ) : null}

        <Separator orientation="vertical" className="mx-1 h-5" />

        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                type="button"
                variant="secondary"
                size="sm"
                aria-label="Quét chữ (OCR)"
                disabled={ocrLoading || exporting}
                onClick={onRunOcr}
              >
                {ocrLoading ? (
                  <Loader2 className="mr-1.5 size-3.5 animate-spin" aria-hidden="true" />
                ) : (
                  <ScanText className="mr-1.5 size-3.5" aria-hidden="true" />
                )}
                OCR
              </Button>
            }
          />
          <TooltipContent>Trích xuất văn bản từ ảnh</TooltipContent>
        </Tooltip>

        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                type="button"
                variant="ghost"
                size="icon-sm"
                aria-label="Sao chép ảnh"
                disabled={exporting}
                className="text-muted-foreground hover:bg-accent hover:text-foreground"
                onClick={onCopyPng}
              >
                <Copy className="size-4" aria-hidden="true" />
              </Button>
            }
          />
          <TooltipContent>Sao chép ảnh</TooltipContent>
        </Tooltip>

        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                type="button"
                variant={canAttachToChat ? "ghost" : "default"}
                size={canAttachToChat ? "icon-sm" : "sm"}
                aria-label="Lưu ảnh PNG"
                disabled={exporting}
                className={
                  canAttachToChat
                    ? "text-muted-foreground hover:bg-accent hover:text-foreground"
                    : undefined
                }
                onClick={onDownloadPng}
              >
                <Download className="size-4" aria-hidden="true" />
                {!canAttachToChat ? <span className="ml-1.5">Lưu ảnh</span> : null}
              </Button>
            }
          />
          <TooltipContent>Lưu ảnh PNG</TooltipContent>
        </Tooltip>

        {canAttachToChat ? (
          <>
            <Button type="button" variant="ghost" size="sm" onClick={onClose}>
              Hủy
            </Button>
            <Button
              type="button"
              variant="default"
              size="sm"
              disabled={exporting}
              onClick={onConfirm}
            >
              <Check className="mr-1 size-4" aria-hidden="true" />
              Xong
            </Button>
          </>
        ) : (
          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  aria-label="Đóng"
                  className="text-muted-foreground hover:bg-accent hover:text-foreground"
                  onClick={onClose}
                >
                  <X className="size-4" aria-hidden="true" />
                </Button>
              }
            />
            <TooltipContent>Đóng (Esc)</TooltipContent>
          </Tooltip>
        )}
      </div>
    </div>
  );
}
