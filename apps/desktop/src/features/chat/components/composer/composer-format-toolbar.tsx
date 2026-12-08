import { useState } from "react";
import { useEditorState, type Editor } from "@tiptap/react";
import {
  ALargeSmall,
  Baseline,
  Bold,
  Eraser,
  IndentDecrease,
  IndentIncrease,
  Italic,
  List,
  ListOrdered,
  Maximize2,
  Minimize2,
  Redo2,
  Strikethrough,
  Underline,
  Undo2,
} from "lucide-react";
import type { ComposerFormatStyle } from "@/features/chat/utils/composer-formatting";
import { Button } from "@/shared/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "@/shared/ui/popover";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/shared/ui/tooltip";

const FONT_SIZE_OPTIONS = [
  { label: "Nhỏ", value: "13px" },
  { label: "Mặc định", value: "" },
  { label: "Lớn", value: "18px" },
  { label: "Rất lớn", value: "22px" },
] as const;

const TEXT_COLOR_SWATCHES = [
  { label: "Đỏ", hex: "#db342e" },
  { label: "Cam", hex: "#f27806" },
  { label: "Vàng", hex: "#f7b503" },
  { label: "Xanh lá", hex: "#15a85f" },
  { label: "Xanh dương", hex: "#0068ff" },
  { label: "Tím", hex: "#9b51e0" },
] as const;

interface ComposerFormatToolbarProps {
  editor: Editor;
  expanded: boolean;
  onToggleExpanded: () => void;
  onApplyFormat: (style: ComposerFormatStyle | "clear") => void;
}

export function ComposerFormatToolbar({
  editor,
  expanded,
  onToggleExpanded,
  onApplyFormat,
}: ComposerFormatToolbarProps) {
  const [sizePopoverOpen, setSizePopoverOpen] = useState(false);
  const [colorPopoverOpen, setColorPopoverOpen] = useState(false);

  const editorState = useEditorState({
    editor,
    selector: ({ editor: ed }) => {
      const textStyle = ed.getAttributes("textStyle");
      return {
        bold: ed.isActive("bold"),
        italic: ed.isActive("italic"),
        underline: ed.isActive("underline"),
        strike: ed.isActive("strike"),
        bulletList: ed.isActive("bulletList"),
        orderedList: ed.isActive("orderedList"),
        fontSize: typeof textStyle.fontSize === "string" ? textStyle.fontSize : "",
        color: typeof textStyle.color === "string" ? textStyle.color : "",
        canUndo: ed.can().undo(),
        canRedo: ed.can().redo(),
      };
    },
  });

  const adjustIndent = (delta: 1 | -1) => {
    const chain = editor.chain().focus();
    const { from, to } = editor.state.selection;
    editor.state.doc.nodesBetween(from, to, (node, pos) => {
      if (node.type.name === "paragraph") {
        const current = typeof node.attrs.indent === "number" ? node.attrs.indent : 0;
        const next = Math.max(0, Math.min(5, current + delta));
        if (next !== current) {
          chain.command(({ tr }) => {
            tr.setNodeMarkup(pos, undefined, { ...node.attrs, indent: next });
            return true;
          });
        }
      }
    });
    chain.run();
  };

  return (
    <div
      role="toolbar"
      aria-label="Thanh công cụ định dạng"
      className="flex flex-wrap items-center gap-0.5 border-t border-border/60 px-1 pt-1.5 text-muted-foreground"
    >
      {(
        [
          { style: "bold", label: "In đậm (Ctrl/Cmd+B)", Icon: Bold },
          { style: "italic", label: "In nghiêng (Ctrl/Cmd+I)", Icon: Italic },
          { style: "underline", label: "Gạch chân (Ctrl/Cmd+U)", Icon: Underline },
          { style: "strike", label: "Gạch ngang (Ctrl/Cmd+Shift+X)", Icon: Strikethrough },
        ] as const
      ).map(({ style, label, Icon }) => {
        const active = editorState[style];
        return (
          <Tooltip key={style}>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  aria-label={label}
                  aria-pressed={active}
                  className={`flex h-8 w-8 cursor-pointer items-center justify-center rounded-md transition ${
                    active
                      ? "bg-primary/15 text-primary hover:bg-primary/20 hover:text-primary"
                      : "text-muted-foreground hover:bg-accent hover:text-foreground"
                  }`}
                  onMouseDown={(e) => e.preventDefault()}
                  onClick={() => onApplyFormat(style)}
                >
                  <Icon className="size-4" strokeWidth={1.75} aria-hidden="true" />
                </Button>
              }
            />
            <TooltipContent>{label}</TooltipContent>
          </Tooltip>
        );
      })}

      <Popover open={sizePopoverOpen} onOpenChange={setSizePopoverOpen}>
        <Tooltip>
          <TooltipTrigger
            render={
              <PopoverTrigger
                render={
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    aria-label="Cỡ chữ"
                    onMouseDown={(e) => e.preventDefault()}
                    className={`flex h-8 w-8 cursor-pointer items-center justify-center rounded-md transition ${
                      editorState.fontSize
                        ? "bg-primary/15 text-primary hover:bg-primary/20 hover:text-primary"
                        : "text-muted-foreground hover:bg-accent hover:text-foreground"
                    }`}
                  >
                    <ALargeSmall className="size-4" strokeWidth={1.75} aria-hidden="true" />
                  </Button>
                }
              />
            }
          />
          <TooltipContent>Cỡ chữ</TooltipContent>
        </Tooltip>
        <PopoverContent className="w-36 p-1" align="start" side="top">
          <div className="flex flex-col gap-0.5">
            {FONT_SIZE_OPTIONS.map((opt) => {
              const selected = editorState.fontSize === opt.value;
              return (
                <Button
                  key={opt.label}
                  type="button"
                  variant={selected ? "secondary" : "ghost"}
                  size="xs"
                  className="w-full justify-start text-xs"
                  onMouseDown={(e) => e.preventDefault()}
                  onClick={() => {
                    if (opt.value) {
                      editor.chain().focus().setFontSize(opt.value).run();
                    } else {
                      editor.chain().focus().unsetFontSize().run();
                    }
                    setSizePopoverOpen(false);
                  }}
                >
                  {opt.label}
                </Button>
              );
            })}
          </div>
        </PopoverContent>
      </Popover>

      <Popover open={colorPopoverOpen} onOpenChange={setColorPopoverOpen}>
        <Tooltip>
          <TooltipTrigger
            render={
              <PopoverTrigger
                render={
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    aria-label="Màu chữ"
                    onMouseDown={(e) => e.preventDefault()}
                    className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition hover:bg-accent hover:text-foreground"
                  >
                    <Baseline
                      className="size-4"
                      strokeWidth={1.75}
                      style={{
                        color: editorState.color || undefined,
                      }}
                      aria-hidden="true"
                    />
                  </Button>
                }
              />
            }
          />
          <TooltipContent>Màu chữ</TooltipContent>
        </Tooltip>
        <PopoverContent className="w-auto p-2" align="start" side="top">
          <div className="flex items-center gap-1.5">
            <Button
              type="button"
              variant="outline"
              size="xs"
              aria-label="Màu mặc định"
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => {
                editor.chain().focus().unsetColor().run();
                setColorPopoverOpen(false);
              }}
            >
              Mặc định
            </Button>
            {TEXT_COLOR_SWATCHES.map((swatch) => (
              <Button
                key={swatch.hex}
                type="button"
                variant="ghost"
                size="icon-xs"
                aria-label={swatch.label}
                style={{ backgroundColor: swatch.hex }}
                className="h-5 w-5 rounded-full border border-border/60 p-0 hover:scale-110"
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => {
                  editor.chain().focus().setColor(swatch.hex).run();
                  setColorPopoverOpen(false);
                }}
              />
            ))}
          </div>
        </PopoverContent>
      </Popover>

      <Tooltip>
        <TooltipTrigger
          render={
            <Button
              type="button"
              variant="ghost"
              size="icon-sm"
              aria-label="Xóa định dạng"
              className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition hover:bg-accent hover:text-foreground"
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => onApplyFormat("clear")}
            >
              <Eraser className="size-4" strokeWidth={1.75} aria-hidden="true" />
            </Button>
          }
        />
        <TooltipContent>Xóa định dạng</TooltipContent>
      </Tooltip>

      <Tooltip>
        <TooltipTrigger
          render={
            <Button
              type="button"
              variant="ghost"
              size="icon-sm"
              aria-label="Danh sách dấu đầu dòng"
              aria-pressed={editorState.bulletList}
              className={`flex h-8 w-8 cursor-pointer items-center justify-center rounded-md transition ${
                editorState.bulletList
                  ? "bg-primary/15 text-primary hover:bg-primary/20 hover:text-primary"
                  : "text-muted-foreground hover:bg-accent hover:text-foreground"
              }`}
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => editor.chain().focus().toggleBulletList().run()}
            >
              <List className="size-4" strokeWidth={1.75} aria-hidden="true" />
            </Button>
          }
        />
        <TooltipContent>Danh sách dấu đầu dòng</TooltipContent>
      </Tooltip>

      <Tooltip>
        <TooltipTrigger
          render={
            <Button
              type="button"
              variant="ghost"
              size="icon-sm"
              aria-label="Danh sách đánh số"
              aria-pressed={editorState.orderedList}
              className={`flex h-8 w-8 cursor-pointer items-center justify-center rounded-md transition ${
                editorState.orderedList
                  ? "bg-primary/15 text-primary hover:bg-primary/20 hover:text-primary"
                  : "text-muted-foreground hover:bg-accent hover:text-foreground"
              }`}
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => editor.chain().focus().toggleOrderedList().run()}
            >
              <ListOrdered className="size-4" strokeWidth={1.75} aria-hidden="true" />
            </Button>
          }
        />
        <TooltipContent>Danh sách đánh số</TooltipContent>
      </Tooltip>

      <Tooltip>
        <TooltipTrigger
          render={
            <Button
              type="button"
              variant="ghost"
              size="icon-sm"
              aria-label="Tăng thụt lề"
              className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition hover:bg-accent hover:text-foreground"
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => adjustIndent(1)}
            >
              <IndentIncrease className="size-4" strokeWidth={1.75} aria-hidden="true" />
            </Button>
          }
        />
        <TooltipContent>Tăng thụt lề</TooltipContent>
      </Tooltip>

      <Tooltip>
        <TooltipTrigger
          render={
            <Button
              type="button"
              variant="ghost"
              size="icon-sm"
              aria-label="Giảm thụt lề"
              className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition hover:bg-accent hover:text-foreground"
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => adjustIndent(-1)}
            >
              <IndentDecrease className="size-4" strokeWidth={1.75} aria-hidden="true" />
            </Button>
          }
        />
        <TooltipContent>Giảm thụt lề</TooltipContent>
      </Tooltip>

      <Tooltip>
        <TooltipTrigger
          render={
            <Button
              type="button"
              variant="ghost"
              size="icon-sm"
              aria-label="Hoàn tác"
              disabled={!editorState.canUndo}
              className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition hover:bg-accent hover:text-foreground"
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => editor.chain().focus().undo().run()}
            >
              <Undo2 className="size-4" strokeWidth={1.75} aria-hidden="true" />
            </Button>
          }
        />
        <TooltipContent>Hoàn tác</TooltipContent>
      </Tooltip>

      <Tooltip>
        <TooltipTrigger
          render={
            <Button
              type="button"
              variant="ghost"
              size="icon-sm"
              aria-label="Làm lại"
              disabled={!editorState.canRedo}
              className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition hover:bg-accent hover:text-foreground"
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => editor.chain().focus().redo().run()}
            >
              <Redo2 className="size-4" strokeWidth={1.75} aria-hidden="true" />
            </Button>
          }
        />
        <TooltipContent>Làm lại</TooltipContent>
      </Tooltip>

      <div className="mx-1 h-4 w-px bg-border" aria-hidden="true" />

      <Tooltip>
        <TooltipTrigger
          render={
            <Button
              type="button"
              variant="ghost"
              size="icon-sm"
              aria-label={expanded ? "Thu gọn khung soạn thảo" : "Mở rộng khung soạn thảo"}
              aria-pressed={expanded}
              className={`flex h-8 w-8 cursor-pointer items-center justify-center rounded-md transition ${
                expanded
                  ? "bg-primary/15 text-primary hover:bg-primary/20 hover:text-primary"
                  : "text-muted-foreground hover:bg-accent hover:text-foreground"
              }`}
              onMouseDown={(e) => e.preventDefault()}
              onClick={onToggleExpanded}
            >
              {expanded ? (
                <Minimize2 className="size-4" strokeWidth={1.75} aria-hidden="true" />
              ) : (
                <Maximize2 className="size-4" strokeWidth={1.75} aria-hidden="true" />
              )}
            </Button>
          }
        />
        <TooltipContent>
          {expanded ? "Thu gọn khung soạn thảo" : "Mở rộng khung soạn thảo"}
        </TooltipContent>
      </Tooltip>
    </div>
  );
}
