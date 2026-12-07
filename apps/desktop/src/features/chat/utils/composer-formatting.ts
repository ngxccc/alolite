import type { JSONContent } from "@tiptap/core";
import type { Node as ProseMirrorNode } from "@tiptap/pm/model";
import { parseRichTextNodes, type RichTextNode } from "@/features/chat/utils/rich-text";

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

export function clearComposerFormat(
  text: string,
  selectionStart: number,
  selectionEnd: number,
): FormatEditResult {
  const start = Math.max(0, Math.min(selectionStart, text.length));
  const end = Math.max(start, Math.min(selectionEnd, text.length));
  const stripMarkers = (value: string) => value.replace(/\*\*|__|~~|\*/g, "");

  if (start === end) {
    const nextText = stripMarkers(text);
    const caret = Math.min(start, nextText.length);
    return { text: nextText, selectionStart: caret, selectionEnd: caret };
  }

  const inner = stripMarkers(text.slice(start, end));
  const nextText = text.slice(0, start) + inner + text.slice(end);
  return {
    text: nextText,
    selectionStart: start,
    selectionEnd: start + inner.length,
  };
}

const MARK_ORDER: readonly ComposerFormatStyle[] = ["strike", "underline", "italic", "bold"];

interface TextRunStyle {
  marks: ComposerFormatStyle[];
  sizePx?: number;
  colorHex?: string;
}

function parseColorHex(raw: unknown): string | undefined {
  if (typeof raw !== "string") return undefined;
  const cleaned = raw.trim().replace(/^#/, "").toLowerCase();
  return /^[0-9a-f]{6}$/.test(cleaned) ? cleaned : undefined;
}

function parseSizePx(raw: unknown): number | undefined {
  if (typeof raw !== "string" && typeof raw !== "number") return undefined;
  const n = typeof raw === "number" ? raw : Number.parseInt(raw.replace(/px$/i, ""), 10);
  return Number.isFinite(n) && n >= 10 && n <= 36 ? Math.round(n) : undefined;
}

function extractRunStyle(
  marks?: readonly { type: string; attrs?: Record<string, unknown> }[],
): TextRunStyle {
  if (!marks || marks.length === 0) return { marks: [] };
  const set = new Set(marks.map((m) => m.type));
  const textStyle = marks.find((m) => m.type === "textStyle")?.attrs;
  return {
    marks: MARK_ORDER.filter((m) => set.has(m)),
    sizePx: parseSizePx(textStyle?.fontSize),
    colorHex: parseColorHex(textStyle?.color),
  };
}

function sameRunStyle(a: TextRunStyle, b: TextRunStyle): boolean {
  return (
    a.sizePx === b.sizePx &&
    a.colorHex === b.colorHex &&
    a.marks.length === b.marks.length &&
    a.marks.every((m, idx) => m === b.marks[idx])
  );
}

function wrapWithRunStyle(text: string, style: TextRunStyle): string {
  if ((style.marks.length === 0 && !style.sizePx && !style.colorHex) || text.length === 0) {
    return text;
  }
  const leadingMatch = text.match(/^\s*/)?.[0] ?? "";
  const trailingMatch = text.slice(leadingMatch.length).match(/\s*$/)?.[0] ?? "";
  const core = text.slice(leadingMatch.length, text.length - trailingMatch.length);
  if (!core) return text;
  let wrapped = core;
  for (const mark of style.marks) {
    const delim = FORMAT_DELIMITERS[mark];
    wrapped = `${delim}${wrapped}${delim}`;
  }
  if (style.colorHex) {
    wrapped = `[color=${style.colorHex}]${wrapped}[/color]`;
  }
  if (style.sizePx) {
    wrapped = `[size=${style.sizePx}]${wrapped}[/size]`;
  }
  return `${leadingMatch}${wrapped}${trailingMatch}`;
}

function serializeInlineContent(children: readonly JSONContent[]): string {
  const runs: { text: string; style: TextRunStyle }[] = [];
  for (const child of children) {
    if (child.type === "hardBreak") {
      runs.push({ text: "\n", style: { marks: [] } });
      continue;
    }
    if (child.type !== "text" || !child.text) continue;
    const style = extractRunStyle(child.marks);
    const prev = runs[runs.length - 1];
    if (prev && sameRunStyle(prev.style, style)) {
      prev.text += child.text;
    } else {
      runs.push({ text: child.text, style });
    }
  }
  return runs.map((run) => wrapWithRunStyle(run.text, run.style)).join("");
}

function serializeParagraph(block: JSONContent): string {
  const indentRaw = typeof block.attrs?.indent === "number" ? block.attrs.indent : 0;
  const indentPrefix = indentRaw > 0 ? `[ind=${Math.min(5, Math.round(indentRaw)) * 10}]` : "";
  return `${indentPrefix}${serializeInlineContent(block.content ?? [])}`;
}

export function serializeTiptapJson(doc: JSONContent | null | undefined): string {
  const blocks = doc?.content ?? [];
  const lines: string[] = [];
  for (const block of blocks) {
    if (block.type === "hardBreak") {
      lines.push("");
    } else if (block.type === "bulletList") {
      for (const item of block.content ?? []) {
        const text = (item.content ?? []).map(serializeParagraph).join("\n");
        lines.push(`- ${text}`);
      }
    } else if (block.type === "orderedList") {
      for (const item of block.content ?? []) {
        const text = (item.content ?? []).map(serializeParagraph).join("\n");
        lines.push(`1. ${text}`);
      }
    } else {
      lines.push(serializeParagraph(block));
    }
  }
  return lines.join("\n");
}

function buildTextMarks(
  activeMarks: readonly ComposerFormatStyle[],
  sizePx?: number,
  colorHex?: string,
): JSONContent["marks"] | undefined {
  const marks: NonNullable<JSONContent["marks"]> = activeMarks.map((type) => ({ type }));
  if (sizePx || colorHex) {
    marks.push({
      type: "textStyle",
      attrs: {
        ...(sizePx ? { fontSize: `${sizePx}px` } : {}),
        ...(colorHex ? { color: `#${colorHex}` } : {}),
      },
    });
  }
  return marks.length > 0 ? marks : undefined;
}

function flattenRichTextNodes(
  nodes: readonly RichTextNode[],
  activeMarks: readonly ComposerFormatStyle[],
  out: JSONContent[],
  sizePx?: number,
  colorHex?: string,
): void {
  for (const node of nodes) {
    switch (node.kind) {
      case "text":
        if (node.text) {
          const marks = buildTextMarks(activeMarks, sizePx, colorHex);
          out.push({ type: "text", text: node.text, ...(marks ? { marks } : {}) });
        }
        break;
      case "link": {
        const marks = buildTextMarks(activeMarks, sizePx, colorHex);
        out.push({ type: "text", text: node.text, ...(marks ? { marks } : {}) });
        break;
      }
      case "code": {
        const marks = buildTextMarks(activeMarks, sizePx, colorHex);
        out.push({ type: "text", text: `\`${node.text}\``, ...(marks ? { marks } : {}) });
        break;
      }
      case "strong":
        flattenRichTextNodes(node.children, [...activeMarks, "bold"], out, sizePx, colorHex);
        break;
      case "em":
        flattenRichTextNodes(node.children, [...activeMarks, "italic"], out, sizePx, colorHex);
        break;
      case "underline":
        flattenRichTextNodes(node.children, [...activeMarks, "underline"], out, sizePx, colorHex);
        break;
      case "strike":
        flattenRichTextNodes(node.children, [...activeMarks, "strike"], out, sizePx, colorHex);
        break;
      case "size":
        flattenRichTextNodes(node.children, activeMarks, out, node.sizePx, colorHex);
        break;
      case "color":
        flattenRichTextNodes(node.children, activeMarks, out, sizePx, node.color.replace(/^#/, ""));
        break;
    }
  }
}

export function richTextToTiptapJson(text: string): JSONContent {
  if (!text) {
    return { type: "doc", content: [{ type: "paragraph" }] };
  }
  const lines = text.split("\n");
  return {
    type: "doc",
    content: lines.map((line) => {
      if (!line) return { type: "paragraph" };
      const content: JSONContent[] = [];
      flattenRichTextNodes(parseRichTextNodes(line), [], content);
      return content.length > 0 ? { type: "paragraph", content } : { type: "paragraph" };
    }),
  };
}

export function plainRangeToPmRange(
  doc: ProseMirrorNode,
  plainStart: number,
  plainEnd: number,
): { from: number; to: number } {
  let offset = 0;
  const state: { from: number | null; to: number | null } = { from: null, to: null };
  let blockIndex = 0;

  doc.descendants((node, pos) => {
    if (state.from !== null && state.to !== null) return false;
    if (node.isTextblock) {
      if (blockIndex > 0) {
        if (state.from === null && offset >= plainStart) {
          state.from = pos + 1;
        }
        if (state.to === null && offset >= plainEnd) {
          state.to = pos + 1;
        }
        offset += 1; // newline separator between paragraphs
      }
      blockIndex += 1;
      return true;
    }
    if (node.isText && node.text) {
      const len = node.text.length;
      if (state.from === null && plainStart <= offset + len) {
        state.from = pos + Math.max(0, plainStart - offset);
      }
      if (state.to === null && plainEnd <= offset + len) {
        state.to = pos + Math.max(0, plainEnd - offset);
      }
      offset += len;
    }
    return true;
  });

  const endPos = Math.max(1, doc.content.size - 1);
  return {
    from: state.from ?? endPos,
    to: state.to ?? endPos,
  };
}
