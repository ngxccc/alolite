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
  isContentEditable?: boolean;
  parentElement?: TargetLike | null;
  closest?: (selector: string) => TargetLike | null;
};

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
    return true;
  }
  if (tag === "INPUT") {
    const inputType = (el.type ?? "text").toLowerCase();
    return !NON_TEXT_INPUT_TYPES.has(inputType);
  }
  if (el.isContentEditable) {
    return true;
  }
  return Boolean(el.closest?.('[contenteditable="true"], [contenteditable=""]'));
}

export function shouldAllowNativeContextMenu(
  event: Pick<MouseEvent, "defaultPrevented" | "target">,
  selectionText = "",
): boolean {
  if (event.defaultPrevented) {
    return true;
  }
  if (selectionText.trim().length > 0) {
    return true;
  }
  const element = resolveElement(event.target);
  if (!element) {
    return false;
  }
  return isEditableElement(element);
}
