import { CornerUpLeft, Pencil, X } from "lucide-react";
import type { ChatMessage, LinkMetadata, StickerItem } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/shared/ui/tooltip";
import type { PendingAttachment } from "@/stores";
import { StickerThumb } from "../sticker-picker-popover";

interface ComposerContextBannersProps {
  stickerSuggestions: readonly StickerItem[];
  showStickerSuggestions: boolean;
  onPickSuggestedSticker: (item: StickerItem) => void;
  activeLinkUrl: string | null;
  linkPreview?: LinkMetadata;
  onDismissLinkPreview: (url: string) => void;
  replyingTo: ChatMessage | null;
  onCancelReply: () => void;
  pendingUpload: PendingAttachment | null;
  onEditPendingAttachment: () => void;
  onClearPendingAttachment: () => void;
}

export function ComposerContextBanners({
  stickerSuggestions,
  showStickerSuggestions,
  onPickSuggestedSticker,
  activeLinkUrl,
  linkPreview,
  onDismissLinkPreview,
  replyingTo,
  onCancelReply,
  pendingUpload,
  onEditPendingAttachment,
  onClearPendingAttachment,
}: ComposerContextBannersProps) {
  return (
    <>
      {showStickerSuggestions && stickerSuggestions.length > 0 ? (
        <div className="flex gap-1.5 overflow-x-auto pb-1">
          {stickerSuggestions.slice(0, 8).map((item) => (
            <div key={`sug_${item.cate_id}_${item.sticker_id}`} className="w-16 shrink-0">
              <StickerThumb item={item} onPick={() => onPickSuggestedSticker(item)} />
            </div>
          ))}
        </div>
      ) : null}

      {activeLinkUrl ? (
        <div className="mb-1 flex items-center justify-between rounded-lg border border-border bg-muted/60 px-2.5 py-1.5 text-xs">
          <div className="min-w-0">
            <div className="truncate font-bold text-foreground">
              {linkPreview?.title ?? "Đang tải xem trước liên kết…"}
            </div>
            <div className="truncate text-xs text-muted-foreground">
              {linkPreview?.desc ?? activeLinkUrl}
            </div>
          </div>
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            aria-label="Đóng xem trước liên kết"
            onClick={() => onDismissLinkPreview(activeLinkUrl)}
          >
            <X className="h-3.5 w-3.5" aria-hidden="true" />
          </Button>
        </div>
      ) : null}

      {replyingTo ? (
        <div className="mb-1 flex items-center justify-between gap-3 rounded-md border border-border bg-muted/40 px-3 py-2 text-xs">
          <div className="flex min-w-0 items-center gap-2">
            <CornerUpLeft className="h-3.5 w-3.5 shrink-0 text-foreground" aria-hidden="true" />
            <div className="h-7 w-0.5 shrink-0 rounded-full bg-primary" />
            <div className="min-w-0">
              <div className="font-semibold text-foreground">Đang trả lời {replyingTo.sender}</div>
              <div className="truncate text-muted-foreground">{replyingTo.text}</div>
            </div>
          </div>
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            aria-label="Hủy trả lời"
            onClick={onCancelReply}
          >
            <X className="h-3.5 w-3.5" aria-hidden="true" />
          </Button>
        </div>
      ) : null}

      {pendingUpload ? (
        <div className="mb-1 flex items-center justify-between rounded-lg border border-border bg-muted/60 px-2.5 py-1.5">
          <div className="flex items-center gap-2.5">
            {pendingUpload.previewUrl ? (
              <img
                src={pendingUpload.previewUrl}
                alt={pendingUpload.fileName}
                className="h-10 w-10 rounded-md object-cover"
              />
            ) : null}
            <span className="text-xs font-semibold text-foreground">{pendingUpload.fileName}</span>
          </div>
          <div className="flex items-center gap-1">
            {pendingUpload.previewUrl ? (
              <Tooltip>
                <TooltipTrigger
                  render={
                    <Button
                      type="button"
                      variant="ghost"
                      size="icon-sm"
                      aria-label="Chỉnh sửa ảnh"
                      onClick={onEditPendingAttachment}
                    >
                      <Pencil className="h-3.5 w-3.5" aria-hidden="true" />
                    </Button>
                  }
                />
                <TooltipContent>Chỉnh sửa ảnh</TooltipContent>
              </Tooltip>
            ) : null}
            <Button
              type="button"
              variant="ghost"
              size="icon-sm"
              aria-label="Xóa tệp đính kèm"
              onClick={onClearPendingAttachment}
            >
              <X className="h-3.5 w-3.5" aria-hidden="true" />
            </Button>
          </div>
        </div>
      ) : null}
    </>
  );
}
