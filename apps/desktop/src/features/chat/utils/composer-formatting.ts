export type ComposerFormatStyle = "bold" | "italic" | "underline" | "strike";

const FORMAT_DELIMITERS: Record<ComposerFormatStyle, string> = {
  bold: "**",
  italic: "*",
  underline: "__",
  strike: "~~",
};

export interface FormatEditResult {
  text: string;
  selectionStart: number;
  selectionEnd: number;
}

export function applyComposerFormat(
  text: string,
  selectionStart: number,
  selectionEnd: number,
  style: ComposerFormatStyle,
): FormatEditResult {
  const delim = FORMAT_DELIMITERS[style];
  const start = Math.max(0, Math.min(selectionStart, text.length));
  const end = Math.max(start, Math.min(selectionEnd, text.length));
  const selected = text.slice(start, end);

  // Toggle off if selection is already wrapped by the exact delimiter.
  if (
    selected.length >= delim.length * 2 &&
    selected.startsWith(delim) &&
    selected.endsWith(delim)
  ) {
    const inner = selected.slice(delim.length, selected.length - delim.length);
    const nextText = text.slice(0, start) + inner + text.slice(end);
    return {
      text: nextText,
      selectionStart: start,
      selectionEnd: start + inner.length,
    };
  }

  // Toggle off if delimiter sits immediately outside the selection.
  if (
    start >= delim.length &&
    text.slice(start - delim.length, start) === delim &&
    text.slice(end, end + delim.length) === delim
  ) {
    const nextText =
      text.slice(0, start - delim.length) + selected + text.slice(end + delim.length);
    return {
      text: nextText,
      selectionStart: start - delim.length,
      selectionEnd: end - delim.length,
    };
  }

  // Wrap selection (or insert empty delimiter pair and place caret inside).
  const nextText = text.slice(0, start) + delim + selected + delim + text.slice(end);
  if (start === end) {
    const caret = start + delim.length;
    return { text: nextText, selectionStart: caret, selectionEnd: caret };
  }
  return {
    text: nextText,
    selectionStart: start + delim.length,
    selectionEnd: end + delim.length,
  };
}
