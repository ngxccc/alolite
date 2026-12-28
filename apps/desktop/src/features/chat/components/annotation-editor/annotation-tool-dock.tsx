import { Redo2, RotateCcw, Trash2, Undo2 } from "lucide-react";
import { Button } from "@/shared/ui/button";
import { Input } from "@/shared/ui/input";
import { Separator } from "@/shared/ui/separator";
import { Slider } from "@/shared/ui/slider";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/shared/ui/tooltip";
import { ANNOTATION_INK_SWATCHES } from "@/features/chat/constants/annotation-palette";
import {
  canRedo,
  canUndo,
  type AnnotationHistory,
  type AnnotationTool,
} from "@/features/chat/utils/annotation-model";
import { TOOL_ITEMS, type SizeControlConfig } from "./types";

interface AnnotationToolDockProps {
  tool: AnnotationTool;
  inkColor: string;
  activeSizeControl: SizeControlConfig;
  selectedOpIndex: number | null;
  history: AnnotationHistory;
  onToolChange: (tool: AnnotationTool) => void;
  onInkColorChange: (color: string) => void;
  onDeleteSelected: () => void;
  onUndo: () => void;
  onRedo: () => void;
  onReset: () => void;
}

export function AnnotationToolDock({
  tool,
  inkColor,
  activeSizeControl,
  selectedOpIndex,
  history,
  onToolChange,
  onInkColorChange,
  onDeleteSelected,
  onUndo,
  onRedo,
  onReset,
}: AnnotationToolDockProps) {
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
                  onClick={() => onToolChange(id)}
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
                  onClick={() => onInkColorChange(swatch.hex)}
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
          onChange={(e) => onInkColorChange(e.target.value)}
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
