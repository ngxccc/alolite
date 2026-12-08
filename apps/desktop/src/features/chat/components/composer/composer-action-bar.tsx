import { BarChart3, Baseline, Camera, IdCard, Image, Landmark, Paperclip } from "lucide-react";
import type { GifItem, StickerItem } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/shared/ui/tooltip";
import { StickerPickerPopover } from "../sticker-picker-popover";

interface ComposerActionBarProps {
  isGroup: boolean;
  stickerOpen: boolean;
  onStickerOpenChange: (open: boolean) => void;
  onPickSticker: (item: StickerItem) => void;
  onPickEmoji: (emoji: string) => void;
  onPickGif: (gif: GifItem) => void;
  onPickGifFile: () => void;
  onPickImage: () => void;
  onScreenshot: () => void;
  screenshotCapturing: boolean;
  onPickFile: () => void;
  onOpenContactCard: () => void;
  onOpenBankCard: () => void;
  onOpenCreatePoll: () => void;
  formatBarOpen: boolean;
  onToggleFormatBar: () => void;
}

export function ComposerActionBar({
  isGroup,
  stickerOpen,
  onStickerOpenChange,
  onPickSticker,
  onPickEmoji,
  onPickGif,
  onPickGifFile,
  onPickImage,
  onScreenshot,
  screenshotCapturing,
  onPickFile,
  onOpenContactCard,
  onOpenBankCard,
  onOpenCreatePoll,
  formatBarOpen,
  onToggleFormatBar,
}: ComposerActionBarProps) {
  return (
    <div className="flex items-center text-muted-foreground">
      <StickerPickerPopover
        open={stickerOpen}
        onOpenChange={onStickerOpenChange}
        onPickSticker={onPickSticker}
        onPickEmoji={onPickEmoji}
        onPickGif={onPickGif}
        onPickGifFile={onPickGifFile}
      />

      <Tooltip>
        <TooltipTrigger
          render={
            <Button
              type="button"
              variant="ghost"
              size="icon-lg"
              aria-label="Gửi hình ảnh"
              className="flex h-10 w-10 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition hover:bg-accent hover:text-foreground"
              onClick={onPickImage}
            >
              <Image className="size-5.5" strokeWidth={1.65} aria-hidden="true" />
            </Button>
          }
        />
        <TooltipContent>Gửi hình ảnh</TooltipContent>
      </Tooltip>

      <Tooltip>
        <TooltipTrigger
          render={
            <Button
              type="button"
              variant="ghost"
              size="icon-lg"
              aria-label="Chụp màn hình (Ctrl+Alt+S)"
              disabled={screenshotCapturing}
              className="flex h-10 w-10 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition hover:bg-accent hover:text-foreground disabled:opacity-50"
              onClick={onScreenshot}
            >
              <Camera className="size-5.5" strokeWidth={1.65} aria-hidden="true" />
            </Button>
          }
        />
        <TooltipContent>Chụp màn hình (Ctrl+Alt+S)</TooltipContent>
      </Tooltip>

      <Tooltip>
        <TooltipTrigger
          render={
            <Button
              type="button"
              variant="ghost"
              size="icon-lg"
              aria-label="Đính kèm tập tin"
              className="flex h-10 w-10 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition hover:bg-accent hover:text-foreground"
              onClick={onPickFile}
            >
              <Paperclip className="size-5.5" strokeWidth={1.65} aria-hidden="true" />
            </Button>
          }
        />
        <TooltipContent>Đính kèm tập tin</TooltipContent>
      </Tooltip>

      <Tooltip>
        <TooltipTrigger
          render={
            <Button
              type="button"
              variant="ghost"
              size="icon-lg"
              aria-label="Gửi danh thiếp"
              className="flex h-10 w-10 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition hover:bg-accent hover:text-foreground"
              onClick={onOpenContactCard}
            >
              <IdCard className="size-5.5" strokeWidth={1.65} aria-hidden="true" />
            </Button>
          }
        />
        <TooltipContent>Gửi danh thiếp</TooltipContent>
      </Tooltip>

      <Tooltip>
        <TooltipTrigger
          render={
            <Button
              type="button"
              variant="ghost"
              size="icon-lg"
              aria-label="Gửi thẻ ngân hàng"
              className="flex h-10 w-10 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition hover:bg-accent hover:text-foreground"
              onClick={onOpenBankCard}
            >
              <Landmark className="size-5.5" strokeWidth={1.65} aria-hidden="true" />
            </Button>
          }
        />
        <TooltipContent>Gửi thẻ ngân hàng</TooltipContent>
      </Tooltip>

      {isGroup ? (
        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                type="button"
                variant="ghost"
                size="icon-lg"
                aria-label="Tạo bình chọn"
                className="flex h-10 w-10 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition hover:bg-accent hover:text-foreground"
                onClick={onOpenCreatePoll}
              >
                <BarChart3 className="size-5.5" strokeWidth={1.65} aria-hidden="true" />
              </Button>
            }
          />
          <TooltipContent>Tạo bình chọn</TooltipContent>
        </Tooltip>
      ) : null}

      <Tooltip>
        <TooltipTrigger
          render={
            <Button
              type="button"
              variant="ghost"
              size="icon-lg"
              aria-label="Định dạng văn bản"
              aria-pressed={formatBarOpen}
              onMouseDown={(e) => e.preventDefault()}
              onClick={onToggleFormatBar}
              className={`flex h-10 w-10 cursor-pointer items-center justify-center rounded-md transition ${
                formatBarOpen
                  ? "bg-primary/15 text-primary hover:bg-primary/20 hover:text-primary"
                  : "text-muted-foreground hover:bg-accent hover:text-foreground"
              }`}
            >
              <Baseline className="size-5.5" strokeWidth={1.65} aria-hidden="true" />
            </Button>
          }
        />
        <TooltipContent>Định dạng văn bản</TooltipContent>
      </Tooltip>
    </div>
  );
}
