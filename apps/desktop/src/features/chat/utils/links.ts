export type TextLinkSegment =
  | { kind: "text"; text: string }
  | { kind: "link"; text: string; url: string };

const URL_TOKEN_RE = /https?:\/\/[^\s<>"']+/gi;
const TRAILING_PUNCTUATION = new Set([".", ",", ";", ":", "!", "?", ")", "]", "}"]);

export function trimTrailingPunctuation(raw: string): { url: string; trailing: string } {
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

export function splitTextWithUrls(text: string): TextLinkSegment[] {
  if (!text) return [];
  if (!text.includes("http://") && !text.includes("https://") && !text.includes("HTTP")) {
    return [{ kind: "text", text }];
  }

  const segments: TextLinkSegment[] = [];
  let cursor = 0;

  URL_TOKEN_RE.lastIndex = 0;
  let match = URL_TOKEN_RE.exec(text);
  while (match !== null) {
    const start = match.index;
    const rawToken = match[0];
    if (start > cursor) {
      segments.push({ kind: "text", text: text.slice(cursor, start) });
    }

    const { url, trailing } = trimTrailingPunctuation(rawToken);
    if (url.length >= 10) {
      segments.push({ kind: "link", text: url, url });
      if (trailing) {
        segments.push({ kind: "text", text: trailing });
      }
    } else {
      segments.push({ kind: "text", text: rawToken });
    }

    cursor = start + rawToken.length;
    match = URL_TOKEN_RE.exec(text);
  }

  if (cursor < text.length) {
    segments.push({ kind: "text", text: text.slice(cursor) });
  }

  return segments;
}
