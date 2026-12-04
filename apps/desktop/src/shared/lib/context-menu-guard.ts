const NON_TEXT_INPUT_TYPES = new Set([
  "button",
  "checkbox",
  "color",
  "file",
  "hidden",
  "image",
  "radio",
  "range",
  "reset",
  "submit",
]);

type TargetLike = {
  tagName?: string;
  type?: string;
  disabled?: boolean;
  readOnly?: boolean;
  isContentEditable?: boolean;
  parentElement?: TargetLike | null;
  closest?: (selector: string) => TargetLike | null;
};

type RectLike = {
  left: number;
  right: number;
  top: number;
  bottom: number;
};

type SelectionRangeLike = {
  getClientRects?: () => ArrayLike<RectLike>;
};

export type SelectionLike = {
  isCollapsed?: boolean;
  rangeCount?: number;
  toString: () => string;
  getRangeAt?: (index: number) => SelectionRangeLike;
  containsNode?: (node: Node, allowPartialContainment?: boolean) => boolean;
};

export type ContextMenuEventLike = Pick<MouseEvent, "defaultPrevented" | "target"> &
  Partial<Pick<MouseEvent, "clientX" | "clientY">>;

function resolveElement(target: EventTarget | null): TargetLike | null {
  if (!target || typeof target !== "object") {
    return null;
  }
  const candidate = target as TargetLike;
  if (typeof candidate.tagName === "string") {
    return candidate;
  }
  // Right-clicks on text nodes report the Text node as target in WebView2.
  return candidate.parentElement ?? null;
}

function isEditableElement(el: TargetLike): boolean {
  const tag = el.tagName?.toUpperCase();
  if (tag === "TEXTAREA") {
    return !el.disabled && !el.readOnly;
  }
  if (tag === "INPUT") {
    if (el.disabled || el.readOnly) {
      return false;
    }
    const inputType = (el.type ?? "text").toLowerCase();
    return !NON_TEXT_INPUT_TYPES.has(inputType);
  }
  if (typeof el.isContentEditable === "boolean") {
    return el.isContentEditable;
  }
  return Boolean(
    el.closest?.(
      '[contenteditable="true"], [contenteditable=""], [contenteditable="plaintext-only"]',
    ),
  );
}

function hasSelectionAtEvent(
  event: ContextMenuEventLike,
  selection?: SelectionLike | string | null,
): boolean {
  if (!selection) {
    return false;
  }
  if (typeof selection === "string") {
    return selection.trim().length > 0;
  }
  if (selection.isCollapsed || selection.toString().trim().length === 0) {
    return false;
  }
  if (
    typeof selection.rangeCount === "number" &&
    selection.rangeCount > 0 &&
    typeof selection.getRangeAt === "function" &&
    typeof event.clientX === "number" &&
    typeof event.clientY === "number"
  ) {
    for (let i = 0; i < selection.rangeCount; i++) {
      const rects = selection.getRangeAt(i).getClientRects?.();
      if (!rects) {
        continue;
      }
      for (const rect of Array.from(rects)) {
        if (
          event.clientX >= rect.left &&
          event.clientX <= rect.right &&
          event.clientY >= rect.top &&
          event.clientY <= rect.bottom
        ) {
          return true;
        }
      }
    }
    return false;
  }
  if (typeof selection.containsNode === "function" && event.target) {
    return selection.containsNode(event.target as Node, true);
  }
  return true;
}

export function shouldAllowNativeContextMenu(
  event: ContextMenuEventLike,
  selection?: SelectionLike | string | null,
): boolean {
  if (event.defaultPrevented) {
    return true;
  }
  if (hasSelectionAtEvent(event, selection)) {
    return true;
  }
  const element = resolveElement(event.target);
  if (!element) {
    return false;
  }
  return isEditableElement(element);
}

export function attachContextMenuGuard(
  targetWindow: Pick<Window, "addEventListener" | "removeEventListener" | "getSelection">,
  isDev: boolean,
): (() => void) | undefined {
  if (isDev) {
    return undefined;
  }
  const onContextMenu = (e: MouseEvent) => {
    const selection = targetWindow.getSelection();
    if (!shouldAllowNativeContextMenu(e, selection)) {
      e.preventDefault();
    }
  };
  targetWindow.addEventListener("contextmenu", onContextMenu);
  return () => targetWindow.removeEventListener("contextmenu", onContextMenu);
}
