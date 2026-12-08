const TRAILING_PUNCTUATION = new Set([".", ",", ";", ":", "!", "?", ")", "]", "}"]);

function trimTrailingPunctuation(raw: string): { url: string; trailing: string } {
  let end = raw.length;
  while (end > 0) {
    const ch = raw[end - 1];
    if (!ch || !TRAILING_PUNCTUATION.has(ch)) {
      break;
    }
    if (ch === ")") {
      const slice = raw.slice(0, end);
      const opens = (slice.match(/\(/g) ?? []).length;
      const closes = (slice.match(/\)/g) ?? []).length;
      if (closes <= opens) {
        break;
      }
    }
    end -= 1;
  }
  return { url: raw.slice(0, end), trailing: raw.slice(end) };
}

export type RichTextNode =
  | { kind: "text"; text: string }
  | { kind: "link"; text: string; url: string }
  | { kind: "code"; text: string }
  | { kind: "strong"; children: RichTextNode[] }
  | { kind: "em"; children: RichTextNode[] }
  | { kind: "underline"; children: RichTextNode[] }
  | { kind: "strike"; children: RichTextNode[] }
  | { kind: "size"; sizePx: number; children: RichTextNode[] }
  | { kind: "color"; color: string; children: RichTextNode[] };

const MAX_RICH_TEXT_DEPTH = 4;
const INLINE_URL_RE = /^https?:\/\/[^\s<>"']+/i;

function pushText(nodes: RichTextNode[], text: string) {
  if (!text) return;
  const last = nodes[nodes.length - 1];
  if (last?.kind === "text") {
    last.text += text;
  } else {
    nodes.push({ kind: "text", text });
  }
}

function findClosingDelimiter(text: string, from: number, delim: string): number {
  let pos = from;
  while (pos < text.length) {
    const idx = text.indexOf(delim, pos);
    if (idx === -1) return -1;
    const newlineIdx = text.indexOf("\n", from);
    if (newlineIdx !== -1 && newlineIdx < idx) {
      return -1;
    }
    if (delim === "*") {
      // Avoid matching `**` as single `*` closing delimiter.
      if (text[idx + 1] === "*") {
        pos = idx + 2;
        continue;
      }
    }
    if (idx > from) {
      return idx;
    }
    pos = idx + delim.length;
  }
  return -1;
}

function parseRichTextNodesInner(text: string, depth: number): RichTextNode[] {
  if (!text) return [];
  const nodes: RichTextNode[] = [];
  let i = 0;

  while (i < text.length) {
    // 1. Protect URLs so underscores/asterisks inside URLs are never formatted.
    if (
      (text.startsWith("http://", i) || text.startsWith("https://", i)) &&
      (i === 0 || !/[a-zA-Z0-9]/.test(text[i - 1] ?? ""))
    ) {
      const urlMatch = INLINE_URL_RE.exec(text.slice(i));
      if (urlMatch) {
        const rawToken = urlMatch[0];
        const { url, trailing } = trimTrailingPunctuation(rawToken);
        if (url.length >= 10) {
          nodes.push({ kind: "link", text: url, url });
          if (trailing) {
            pushText(nodes, trailing);
          }
          i += rawToken.length;
          continue;
        }
      }
    }

    // 2. Inline code (`...`) - literal content, no nested formatting or links.
    if (text[i] === "`") {
      const close = findClosingDelimiter(text, i + 1, "`");
      if (close !== -1) {
        const inner = text.slice(i + 1, close);
        if (inner.length > 0) {
          nodes.push({ kind: "code", text: inner });
          i = close + 1;
          continue;
        }
      }
    }

    // 3. Inline size/color tags (`[size=NN]...[/size]`, `[color=XXXXXX]...[/color]`) and markers.
    if (depth < MAX_RICH_TEXT_DEPTH) {
      const sizeMatch = text.slice(i).match(/^\[size=(\d{2})\]/);
      if (sizeMatch) {
        const px = Number(sizeMatch[1]);
        const openLen = sizeMatch[0].length;
        const closeIdx = text.indexOf("[/size]", i + openLen);
        if (px >= 10 && px <= 36 && closeIdx > i + openLen) {
          const inner = text.slice(i + openLen, closeIdx);
          if (!inner.includes("\n")) {
            nodes.push({
              kind: "size",
              sizePx: px,
              children: parseRichTextNodesInner(inner, depth + 1),
            });
            i = closeIdx + "[/size]".length;
            continue;
          }
        }
      }
      const colorMatch = text.slice(i).match(/^\[color=([0-9a-fA-F]{6})\]/);
      if (colorMatch?.[1]) {
        const hex = colorMatch[1].toLowerCase();
        const openLen = colorMatch[0].length;
        const closeIdx = text.indexOf("[/color]", i + openLen);
        if (closeIdx > i + openLen) {
          const inner = text.slice(i + openLen, closeIdx);
          if (!inner.includes("\n")) {
            nodes.push({
              kind: "color",
              color: `#${hex}`,
              children: parseRichTextNodesInner(inner, depth + 1),
            });
            i = closeIdx + "[/color]".length;
            continue;
          }
        }
      }
      if (text.startsWith("***", i)) {
        const close = findClosingDelimiter(text, i + 3, "***");
        if (close !== -1) {
          const inner = text.slice(i + 3, close);
          if (inner && !/^\s|\s$/.test(inner)) {
            nodes.push({
              kind: "strong",
              children: [{ kind: "em", children: parseRichTextNodesInner(inner, depth + 2) }],
            });
            i = close + 3;
            continue;
          }
        }
      }
      let matched = false;
      for (const [delim, kind] of [
        ["**", "strong"],
        ["__", "underline"],
        ["~~", "strike"],
        ["*", "em"],
      ] as const) {
        if (!text.startsWith(delim, i)) continue;
        // For single `*`, require non-whitespace inner boundaries so `2 * 3 * 4` stays literal.
        if (delim === "*" && text[i + 1] === "*") continue;

        const close = findClosingDelimiter(text, i + delim.length, delim);
        if (close === -1) continue;

        const inner = text.slice(i + delim.length, close);
        if (!inner) continue;
        if (delim === "*" && (/^\s/.test(inner) || /\s$/.test(inner))) {
          continue;
        }
        nodes.push({
          kind,
          children: parseRichTextNodesInner(inner, depth + 1),
        });
        i = close + delim.length;
        matched = true;
        break;
      }
      if (matched) continue;
    }

    pushText(nodes, text[i] ?? "");
    i += 1;
  }

  return nodes;
}

export function parseRichTextNodes(text: string): RichTextNode[] {
  if (!text) return [];
  // Fast-path when there are no formatting markers or URLs.
  if (
    !text.includes("*") &&
    !text.includes("_") &&
    !text.includes("~") &&
    !text.includes("`") &&
    !text.includes("http://") &&
    !text.includes("https://")
  ) {
    return [{ kind: "text", text }];
  }
  return parseRichTextNodesInner(text, 0);
}
