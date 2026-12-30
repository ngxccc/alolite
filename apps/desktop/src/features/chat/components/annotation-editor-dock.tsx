import {
  Circle,
  Crop,
  Grid2x2,
  Hash,
  Highlighter,
  MousePointer2,
  MoveUpRight,
  Pencil,
  Redo2,
  RotateCcw,
  Square,
  Trash2,
  Type,
  Undo2,
} from "lucide-react";
import {
  ANNOTATION_INK_SWATCHES,
  CALLOUT_SIZE_PRESETS,
  FONT_SIZE_PRESETS,
  HIGHLIGHTER_WIDTH_PRESETS,
  MAX_BLUR_BLOCK_SIZE,
  MAX_CALLOUT_SIZE,
  MAX_FONT_SIZE,
  MAX_HIGHLIGHTER_WIDTH,
  MAX_STROKE_WIDTH,
  MIN_BLUR_BLOCK_SIZE,
  MIN_CALLOUT_SIZE,
  MIN_FONT_SIZE,
  MIN_HIGHLIGHTER_WIDTH,
  MIN_STROKE_WIDTH,
  STROKE_WIDTH_PRESETS,
} from "@/features/chat/constants/annotation-palette";
import {
  canRedo,
  canUndo,
  type AnnotationHistory,
  type AnnotationTool,
} from "@/features/chat/utils/annotation-model";
import { Button } from "@/shared/ui/button";
import { Input } from "@/shared/ui/input";
import { Separator } from "@/shared/ui/separator";
import { Slider } from "@/shared/ui/slider";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/shared/ui/tooltip";

export const TOOL_ITEMS: readonly {
  id: AnnotationTool;
  label: string;
  shortcut: string;
  Icon: typeof Pencil;
}[] = [
  { id: "select", label: "Chọn / Di chuyển", shortcut: "V", Icon: MousePointer2 },
  { id: "pen", label: "Vẽ tự do", shortcut: "P", Icon: Pencil },
  { id: "highlighter", label: "Bút dạ quang", shortcut: "H", Icon: Highlighter },
  { id: "rect", label: "Khung chữ nhật", shortcut: "R", Icon: Square },
  { id: "ellipse", label: "Hình elip / tròn", shortcut: "O", Icon: Circle },
  { id: "arrow", label: "Mũi tên", shortcut: "A", Icon: MoveUpRight },
  { id: "blur", label: "Làm mờ vùng nhạy cảm", shortcut: "B", Icon: Grid2x2 },
  { id: "text", label: "Chèn chữ", shortcut: "T", Icon: Type },
  { id: "callout", label: "Đánh số thứ tự", shortcut: "N", Icon: Hash },
  { id: "crop", label: "Cắt ảnh", shortcut: "C", Icon: Crop },
];

interface AnnotationEditorDockProps {
  tool: AnnotationTool;
  onSelectTool: (tool: AnnotationTool) => void;
  inkColor: string;
  onSelectInkColor: (hex: string) => void;
  strokeWidth: number;
  onStrokeWidthChange: (v: number) => void;
  highlighterWidth: number;
  onHighlighterWidthChange: (v: number) => void;
  fontSize: number;
  onFontSizeChange: (v: number) => void;
  calloutSize: number;
  onCalloutSizeChange: (v: number) => void;
  blurBlockSize: number;
  onBlurBlockSizeChange: (v: number) => void;
  selectedOpIndex: number | null;
  history: AnnotationHistory;
  onDeleteSelected: () => void;
  onUndo: () => void;
  onRedo: () => void;
  onReset: () => void;
}

export function AnnotationEditorDock({
  tool,
  onSelectTool,
  inkColor,
  onSelectInkColor,
  strokeWidth,
  onStrokeWidthChange,
  highlighterWidth,
  onHighlighterWidthChange,
  fontSize,
  onFontSizeChange,
  calloutSize,
  onCalloutSizeChange,
  blurBlockSize,
  onBlurBlockSizeChange,
  selectedOpIndex,
  history,
  onDeleteSelected,
  onUndo,
  onRedo,
  onReset,
}: AnnotationEditorDockProps) {
  const activeSizeControl = (() => {
    switch (tool) {
      case "text":
        return {
          label: "Cỡ chữ",
          value: fontSize,
          min: MIN_FONT_SIZE,
          max: MAX_FONT_SIZE,
          presets: FONT_SIZE_PRESETS as readonly number[],
          onChange: onFontSizeChange,
        };
      case "highlighter":
        return {
          label: "Độ rộng",
          value: highlighterWidth,
          min: MIN_HIGHLIGHTER_WIDTH,
          max: MAX_HIGHLIGHTER_WIDTH,
          presets: HIGHLIGHTER_WIDTH_PRESETS as readonly number[],
          onChange: onHighlighterWidthChange,
        };
      case "callout":
        return {
          label: "Cỡ số",
          value: calloutSize,
          min: MIN_CALLOUT_SIZE,
          max: MAX_CALLOUT_SIZE,
          presets: CALLOUT_SIZE_PRESETS as readonly number[],
          onChange: onCalloutSizeChange,
        };
      case "blur":
        return {
          label: "Độ mờ",
          value: blurBlockSize,
          min: MIN_BLUR_BLOCK_SIZE,
          max: MAX_BLUR_BLOCK_SIZE,
          presets: [8, 12, 20] as readonly number[],
          onChange: onBlurBlockSizeChange,
        };
      default:
        return {
          label: "Độ dày",
          value: strokeWidth,
          min: MIN_STROKE_WIDTH,
          max: MAX_STROKE_WIDTH,
          presets: STROKE_WIDTH_PRESETS as readonly number[],
          onChange: onStrokeWidthChange,
        };
    }
  })();

  return (
    <div className="fixed bottom-4 left-1/2 z-20 flex max-w-[96vw] -translate-x-1/2 flex-wrap items-center gap-1.5 rounded-xl border border-border/80 bg-popover/90 px-3 py-1.5 shadow-2xl backdrop-blur-md">
      <div className="flex items-center gap-0.5">
        {TOOL_ITEMS.map(({ id, label, shortcut, Icon }) => (
          <Tooltip key={id}>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant={tool === id ? "default" : "ghost"}
                  size="icon-sm"
                  aria-label={`${label} (${shortcut})`}
                  onClick={() => onSelectTool(id)}
                >
                  <Icon className="size-4" aria-hidden="true" />
                </Button>
              }
            />
            <TooltipContent>
              {label} ({shortcut})
            </TooltipContent>
          </Tooltip>
        ))}
      </div>

      <Separator orientation="vertical" className="mx-0.5 h-5" />

      <div className="flex items-center gap-1">
        {ANNOTATION_INK_SWATCHES.map((swatch) => (
          <Tooltip key={swatch.id}>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-xs"
                  aria-label={`Màu ${swatch.label}`}
                  className={
                    inkColor === swatch.hex
                      ? "h-6 w-6 rounded-full p-0.5 ring-2 ring-primary ring-offset-1 ring-offset-background"
                      : "h-6 w-6 rounded-full p-0.5"
                  }
                  onClick={() => onSelectInkColor(swatch.hex)}
                >
                  <span
                    className="block h-4 w-4 rounded-full border border-border"
                    style={{ backgroundColor: swatch.hex }}
                    aria-hidden="true"
                  />
                </Button>
              }
            />
            <TooltipContent>{swatch.label}</TooltipContent>
          </Tooltip>
        ))}
        <Input
          type="color"
          title="Chọn màu tùy ý"
          aria-label="Chọn màu tùy ý"
          value={inkColor}
          onChange={(e) => onSelectInkColor(e.target.value)}
          className="h-6 w-7 cursor-pointer rounded-full border border-border bg-background/60 p-0.5"
        />
      </div>

      <Separator orientation="vertical" className="mx-0.5 h-5" />

      <div className="flex items-center gap-2">
        <span className="text-xs whitespace-nowrap text-muted-foreground">
          {activeSizeControl.label}
        </span>
        <Slider
          aria-label={activeSizeControl.label}
          min={activeSizeControl.min}
          max={activeSizeControl.max}
          value={[activeSizeControl.value]}
          onValueChange={(nextVal) => {
            const v: unknown = Array.isArray(nextVal) ? nextVal[0] : nextVal;
            if (typeof v === "number" && Number.isFinite(v)) {
              activeSizeControl.onChange(v);
            }
          }}
          className="w-24"
        />
        <div className="flex items-center gap-1">
          <Input
            type="number"
            aria-label={`${activeSizeControl.label} (px)`}
            min={activeSizeControl.min}
            max={activeSizeControl.max}
            value={activeSizeControl.value}
            onChange={(e) => {
              const n = Number(e.target.value);
              if (Number.isFinite(n)) {
                activeSizeControl.onChange(
                  Math.min(Math.max(Math.round(n), activeSizeControl.min), activeSizeControl.max),
                );
              }
            }}
            className="h-6 w-11 [appearance:textfield] border-border/60 bg-muted/60 px-1 text-center text-xs text-foreground tabular-nums [&::-webkit-inner-spin-button]:appearance-none [&::-webkit-outer-spin-button]:appearance-none"
          />
          <span className="text-[11px] text-muted-foreground">px</span>
        </div>
      </div>

      <Separator orientation="vertical" className="mx-0.5 h-5" />

      <div className="flex items-center gap-0.5">
        {selectedOpIndex !== null ? (
          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  aria-label="Xóa đối tượng đã chọn (Delete)"
                  className="text-destructive hover:bg-destructive/15"
                  onClick={onDeleteSelected}
                >
                  <Trash2 className="size-4" aria-hidden="true" />
                </Button>
              }
            />
            <TooltipContent>Xóa đối tượng đã chọn (Delete)</TooltipContent>
          </Tooltip>
        ) : null}

        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                type="button"
                variant="ghost"
                size="icon-sm"
                aria-label="Hoàn tác (Ctrl+Z)"
                disabled={!canUndo(history)}
                onClick={onUndo}
              >
                <Undo2 className="size-4" aria-hidden="true" />
              </Button>
            }
          />
          <TooltipContent>Hoàn tác (Ctrl+Z)</TooltipContent>
        </Tooltip>

        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                type="button"
                variant="ghost"
                size="icon-sm"
                aria-label="Làm lại (Ctrl+Y)"
                disabled={!canRedo(history)}
                onClick={onRedo}
              >
                <Redo2 className="size-4" aria-hidden="true" />
              </Button>
            }
          />
          <TooltipContent>Làm lại (Ctrl+Y)</TooltipContent>
        </Tooltip>

        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                type="button"
                variant="ghost"
                size="icon-sm"
                aria-label="Đặt lại nét vẽ"
                disabled={!canUndo(history) && !canRedo(history)}
                onClick={onReset}
              >
                <RotateCcw className="size-4" aria-hidden="true" />
              </Button>
            }
          />
          <TooltipContent>Đặt lại nét vẽ</TooltipContent>
        </Tooltip>
      </div>
    </div>
  );
}
