import { useEffect, type Dispatch, type SetStateAction } from "react";
import { ZOOM_STEP } from "@/features/chat/constants/annotation-palette";
import {
  redoOp,
  removeOpAt,
  undoOp,
  type AnnotationHistory,
  type AnnotationTool,
  type NormalizedRect,
} from "@/features/chat/utils/annotation-model";
import { useUIStore } from "@/stores";

interface UseAnnotationShortcutsOptions {
  open: boolean;
  appliedCrop: NormalizedRect | null;
  cropDraft: NormalizedRect | null;
  selectedOpIndex: number | null;
  tool: AnnotationTool;
  zoom: number;
  hasTextDraft: () => boolean;
  clearTextDraft: () => void;
  setSpacePressed: Dispatch<SetStateAction<boolean>>;
  setCropDraft: Dispatch<SetStateAction<NormalizedRect | null>>;
  setAppliedCrop: Dispatch<SetStateAction<NormalizedRect | null>>;
  setSelectedOpIndex: Dispatch<SetStateAction<number | null>>;
  setHistory: Dispatch<SetStateAction<AnnotationHistory>>;
  setTool: Dispatch<SetStateAction<AnnotationTool>>;
  applyButtonZoom: (nextZoom: number) => void;
  resetView: () => void;
}

const TOOL_SHORTCUT_MAP: Record<string, AnnotationTool> = {
  v: "select",
  p: "pen",
  h: "highlighter",
  r: "rect",
  o: "ellipse",
  a: "arrow",
  b: "blur",
  t: "text",
  n: "callout",
  c: "crop",
};

export function useAnnotationShortcuts({
  open,
  appliedCrop,
  cropDraft,
  selectedOpIndex,
  tool,
  zoom,
  hasTextDraft,
  clearTextDraft,
  setSpacePressed,
  setCropDraft,
  setAppliedCrop,
  setSelectedOpIndex,
  setHistory,
  setTool,
  applyButtonZoom,
  resetView,
}: UseAnnotationShortcutsOptions): void {
  useEffect(() => {
    if (!open) return;

    const onKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const inInput = target?.tagName === "INPUT" || target?.tagName === "TEXTAREA";

      if (e.code === "Space" && !inInput) {
        e.preventDefault();
        setSpacePressed(true);
        return;
      }

      if (e.key === "Escape") {
        if (hasTextDraft()) {
          e.preventDefault();
          e.stopPropagation();
          clearTextDraft();
          return;
        }
        if (cropDraft) {
          e.preventDefault();
          e.stopPropagation();
          setCropDraft(null);
          return;
        }
        if (selectedOpIndex !== null) {
          e.preventDefault();
          e.stopPropagation();
          setSelectedOpIndex(null);
          return;
        }
        return;
      }

      if (inInput) return;

      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "z") {
        e.preventDefault();
        setSelectedOpIndex(null);
        setHistory((prev) => (e.shiftKey ? redoOp(prev) : undoOp(prev)));
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "y") {
        e.preventDefault();
        setSelectedOpIndex(null);
        setHistory((prev) => redoOp(prev));
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "a") {
        e.preventDefault();
        if (appliedCrop || cropDraft) {
          setAppliedCrop(null);
          setCropDraft(null);
          useUIStore.getState().showToast("Đã khôi phục toàn bộ ảnh gốc.", "info");
        }
        return;
      }

      if ((e.ctrlKey || e.metaKey) && (e.key === "=" || e.key === "+")) {
        e.preventDefault();
        applyButtonZoom(zoom + ZOOM_STEP);
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key === "-") {
        e.preventDefault();
        applyButtonZoom(zoom - ZOOM_STEP);
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key === "0") {
        e.preventDefault();
        resetView();
        return;
      }

      if ((e.key === "Delete" || e.key === "Backspace") && selectedOpIndex !== null) {
        e.preventDefault();
        setHistory((prev) => removeOpAt(prev, selectedOpIndex));
        setSelectedOpIndex(null);
        return;
      }

      if (e.key === "Enter" && cropDraft && tool === "crop") {
        e.preventDefault();
        if (cropDraft.width >= 8 && cropDraft.height >= 8) {
          setAppliedCrop(cropDraft);
        }
        setCropDraft(null);
        setTool("select");
        return;
      }

      if (!e.ctrlKey && !e.metaKey && !e.altKey) {
        const matched = TOOL_SHORTCUT_MAP[e.key.toLowerCase()];
        if (matched) {
          e.preventDefault();
          setTool(matched);
        }
      }
    };

    const onKeyUp = (e: KeyboardEvent) => {
      if (e.code === "Space") {
        setSpacePressed(false);
      }
    };

    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
    };
  }, [
    open,
    appliedCrop,
    cropDraft,
    selectedOpIndex,
    tool,
    zoom,
    hasTextDraft,
    clearTextDraft,
    setSpacePressed,
    setCropDraft,
    setAppliedCrop,
    setSelectedOpIndex,
    setHistory,
    setTool,
    applyButtonZoom,
    resetView,
  ]);
}
