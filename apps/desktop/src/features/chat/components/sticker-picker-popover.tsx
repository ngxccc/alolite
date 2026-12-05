import { lazy, Suspense, useState } from "react";
import { ChevronLeft, Maximize2, Minimize2, Smile } from "lucide-react";
import { cn } from "cn";
import type { GifItem, StickerItem } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "@/shared/ui/popover";
import { Tabs, TabsList, TabsTrigger } from "@/shared/ui/tabs";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/shared/ui/tooltip";
import type { PickerMode, SubView } from "./sticker-picker/picker-shared";

export { StickerThumb } from "./sticker-picker/picker-shared";

const StickerTab = lazy(() =>
  import("./sticker-picker/sticker-tab").then((m) => ({ default: m.StickerTab })),
);
const EmojiTab = lazy(() =>
  import("./sticker-picker/emoji-tab").then((m) => ({ default: m.EmojiTab })),
);
const GifTab = lazy(() => import("./sticker-picker/gif-tab").then((m) => ({ default: m.GifTab })));

interface StickerPickerPopoverProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onPickSticker: (item: StickerItem) => void;
  onPickEmoji: (emoji: string) => void;
  onPickGif: (gif: GifItem) => void;
  onPickGifFile?: () => void;
}

export function StickerPickerPopover({
  open,
  onOpenChange,
  onPickSticker,
  onPickEmoji,
  onPickGif,
  onPickGifFile,
}: StickerPickerPopoverProps) {
  const [mode, setMode] = useState<PickerMode>("sticker");
  const [subView, setSubView] = useState<SubView>(null);
  const [isExpanded, setIsExpanded] = useState(false);
  const [activeSectionKey, setActiveSectionKey] = useState<string>("recent");

  const handleSelectSticker = (item: StickerItem) => {
    onPickSticker(item);
    onOpenChange(false);
  };

  const handleSelectGif = (gif: GifItem) => {
    onPickGif(gif);
    onOpenChange(false);
  };

  return (
    <Popover
      open={open}
      onOpenChange={(nextOpen) => {
        onOpenChange(nextOpen);
        if (!nextOpen) {
          setSubView(null);
        }
      }}
    >
      <PopoverTrigger
        render={
          <Button
            type="button"
            variant="ghost"
            size="icon-lg"
            aria-label="Gửi nhãn dán và biểu tượng cảm xúc"
            title="Nhãn dán, Emoji & GIF"
            className={cn(
              "flex h-10 w-10 cursor-pointer items-center justify-center rounded-md transition-colors duration-150 hover:bg-black/5 hover:text-foreground dark:hover:bg-white/5",
              open ? "text-primary" : "text-muted-foreground",
            )}
          />
        }
      >
        <Smile className="size-5.5" strokeWidth={1.65} aria-hidden="true" />
      </PopoverTrigger>

      <PopoverContent
        side="top"
        align="start"
        className={cn(
          "flex flex-col overflow-hidden p-0 transition-[width,height] duration-150",
          isExpanded ? "h-130 w-105" : "h-105 w-89",
        )}
      >
        {subView ? (
          <div className="flex h-10 shrink-0 items-center border-b border-border px-1.5">
            <Button
              type="button"
              variant="ghost"
              size="icon-sm"
              aria-label="Quay lại"
              onClick={() => setSubView(null)}
              className="mr-1 shrink-0 text-muted-foreground hover:text-foreground"
            >
              <ChevronLeft className="size-4.5" aria-hidden="true" />
            </Button>
            <Tabs
              value={subView}
              onValueChange={(val: unknown) => {
                if (val === "store" || val === "manage") {
                  setSubView(val);
                }
              }}
              className="flex-1 gap-0"
            >
              <TabsList variant="line" className="h-10 w-full justify-start gap-2 rounded-none p-0">
                <TabsTrigger
                  value="store"
                  className="h-10 flex-1 rounded-none text-xs font-semibold tracking-wide uppercase after:bottom-0 after:bg-primary data-active:text-primary"
                >
                  Kho nhãn dán
                </TabsTrigger>
                <TabsTrigger
                  value="manage"
                  className="h-10 flex-1 rounded-none text-xs font-semibold tracking-wide uppercase after:bottom-0 after:bg-primary data-active:text-primary"
                >
                  Quản lý
                </TabsTrigger>
              </TabsList>
            </Tabs>
          </div>
        ) : (
          <div className="flex h-10 shrink-0 items-center border-b border-border">
            <Tabs
              value={mode}
              onValueChange={(val: unknown) => {
                if (val === "sticker" || val === "emoji" || val === "gif") {
                  setMode(val);
                }
              }}
              className="flex-1 gap-0"
            >
              <TabsList variant="line" className="h-10 w-full justify-start rounded-none p-0">
                <TabsTrigger
                  value="sticker"
                  className="h-10 flex-1 rounded-none text-xs font-semibold tracking-wide uppercase after:bottom-0 after:bg-primary data-active:text-primary"
                >
                  Nhãn dán
                </TabsTrigger>
                <TabsTrigger
                  value="emoji"
                  className="h-10 flex-1 rounded-none text-xs font-semibold tracking-wide uppercase after:bottom-0 after:bg-primary data-active:text-primary"
                >
                  Emoji
                </TabsTrigger>
                <TabsTrigger
                  value="gif"
                  className="h-10 flex-1 rounded-none text-xs font-semibold tracking-wide uppercase after:bottom-0 after:bg-primary data-active:text-primary"
                >
                  GIF
                </TabsTrigger>
              </TabsList>
            </Tabs>
            <div className="flex h-6 items-center border-l border-border px-1.5">
              <Tooltip>
                <TooltipTrigger
                  render={
                    <Button
                      type="button"
                      variant="ghost"
                      size="icon-sm"
                      aria-label={isExpanded ? "Thu gọn khung chọn" : "Mở rộng khung chọn"}
                      onClick={() => setIsExpanded((v) => !v)}
                      className="h-7 w-7 text-muted-foreground hover:text-foreground"
                    />
                  }
                >
                  {isExpanded ? (
                    <Minimize2 className="size-3.5" aria-hidden="true" />
                  ) : (
                    <Maximize2 className="size-3.5" aria-hidden="true" />
                  )}
                </TooltipTrigger>
                <TooltipContent side="top">{isExpanded ? "Thu gọn" : "Mở rộng"}</TooltipContent>
              </Tooltip>
            </div>
          </div>
        )}

        {open ? (
          <Suspense fallback={null}>
            {subView !== null || mode === "sticker" ? (
              <StickerTab
                subView={subView}
                onSubViewChange={setSubView}
                activeSectionKey={activeSectionKey}
                onActiveSectionKeyChange={setActiveSectionKey}
                onPickSticker={handleSelectSticker}
              />
            ) : mode === "emoji" ? (
              <EmojiTab onPickEmoji={onPickEmoji} />
            ) : (
              <GifTab onPickGif={handleSelectGif} onPickGifFile={onPickGifFile} />
            )}
          </Suspense>
        ) : null}
      </PopoverContent>
    </Popover>
  );
}
