const DIACRITIC_MAP: Record<string, string> = {
  à: "a",
  á: "a",
  ạ: "a",
  ả: "a",
  ã: "a",
  â: "a",
  ầ: "a",
  ấ: "a",
  ậ: "a",
  ẩ: "a",
  ẫ: "a",
  ă: "a",
  ằ: "a",
  ắ: "a",
  ặ: "a",
  ẳ: "a",
  ẵ: "a",
  è: "e",
  é: "e",
  ẹ: "e",
  ẻ: "e",
  ẽ: "e",
  ê: "e",
  ề: "e",
  ế: "e",
  ệ: "e",
  ể: "e",
  ễ: "e",
  ì: "i",
  í: "i",
  ị: "i",
  ỉ: "i",
  ĩ: "i",
  ò: "o",
  ó: "o",
  ọ: "o",
  ỏ: "o",
  õ: "o",
  ô: "o",
  ồ: "o",
  ố: "o",
  ộ: "o",
  ổ: "o",
  ỗ: "o",
  ơ: "o",
  ờ: "o",
  ớ: "o",
  ợ: "o",
  ở: "o",
  ỡ: "o",
  ù: "u",
  ú: "u",
  ụ: "u",
  ủ: "u",
  ũ: "u",
  ư: "u",
  ừ: "u",
  ứ: "u",
  ự: "u",
  ử: "u",
  ữ: "u",
  ỳ: "y",
  ý: "y",
  ỵ: "y",
  ỷ: "y",
  ỹ: "y",
  đ: "d",
};

export function foldVnSearch(input: string): string {
  let out = "";
  for (const ch of input.toLowerCase()) {
    out += DIACRITIC_MAP[ch] ?? ch;
  }
  return out;
}

export function matchesVnQuery(haystack: string, query: string): boolean {
  const qLow = query.trim().toLowerCase();
  if (!qLow) return true;
  const hLow = haystack.toLowerCase();
  if (hLow.includes(qLow)) return true;
  return foldVnSearch(hLow).includes(foldVnSearch(qLow));
}

export function normalizeTsMs(ts: number): number {
  return ts > 0 && ts < 10_000_000_000 ? ts * 1000 : ts;
}

export function formatClockNow(): string {
  return new Date().toLocaleTimeString("vi-VN", {
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  });
}

export function formatDayDivider(ts: number): string {
  const ms = normalizeTsMs(ts);
  if (!ms) return "";
  const d = new Date(ms);
  const today = new Date();
  const isSameDay = (a: Date, b: Date) =>
    a.getFullYear() === b.getFullYear() &&
    a.getMonth() === b.getMonth() &&
    a.getDate() === b.getDate();
  if (isSameDay(d, today)) return "Hôm nay";
  const yesterday = new Date(today);
  yesterday.setDate(today.getDate() - 1);
  if (isSameDay(d, yesterday)) return "Hôm qua";
  return d.toLocaleDateString("vi-VN", {
    day: "2-digit",
    month: "2-digit",
    year: "numeric",
  });
}

export function dayKey(ts: number): string {
  const ms = normalizeTsMs(ts);
  if (!ms) return "";
  const d = new Date(ms);
  return `${d.getFullYear()}-${d.getMonth()}-${d.getDate()}`;
}

export function extractFirstUrl(text: string): string | null {
  const match = text.match(/https?:\/\/[^\s<>()]+/i);
  if (!match) return null;
  return match[0].replace(/[.,!?;:'")]+$/, "");
}

export function jxlToJpgUrl(url: string): string {
  return url.replace("/jxl/", "/jpg/").replace(/\.jxl(\?|$)/i, ".jpg$1");
}

export interface MultiAvatarSlot {
  name: string;
  url: string;
}

export interface MultiAvatarData {
  totalMembers: number;
  slots: MultiAvatarSlot[];
}

export function normalizeAvatarUrl(url: string): string {
  const trimmed = url.trim();
  if (!trimmed || trimmed.startsWith("multi:") || trimmed.endsWith("/default")) return "";
  if (/^(?:data:|blob:|asset:\/\/|https?:\/\/asset\.localhost\/)/i.test(trimmed)) return trimmed;
  return jxlToJpgUrl(trimmed.replace(/^http:\/\//i, "https://"));
}

export function parseMultiAvatar(raw?: string | null): MultiAvatarData | null {
  const trimmed = raw?.trim();
  if (!trimmed?.startsWith("multi:")) {
    return null;
  }
  const body = trimmed.slice("multi:".length);
  const parts = body.split(";");
  const totalRaw = Number.parseInt(parts[0] ?? "", 10);
  const slots: MultiAvatarSlot[] = [];
  for (const seg of parts.slice(1)) {
    if (!seg) continue;
    const pipeIdx = seg.indexOf("|");
    if (pipeIdx === -1) continue;
    const name = seg.slice(0, pipeIdx).trim();
    const rawUrl = seg.slice(pipeIdx + 1).trim();
    const url = rawUrl ? normalizeAvatarUrl(rawUrl) : "";
    if (name || url) {
      slots.push({ name: name || "Z", url });
    }
  }
  if (slots.length === 0) {
    return null;
  }
  const totalMembers = Number.isFinite(totalRaw) && totalRaw > 0 ? totalRaw : slots.length;
  return { totalMembers, slots: slots.slice(0, 4) };
}
export function avatarColor(name: string): string {
  const palette = ["#2563EB", "#059669", "#D97706", "#7C3AED", "#DB2777", "#0891B2", "#DC2626"];
  let hash = 0;
  for (let i = 0; i < name.length; i += 1) {
    hash = (hash * 31 + name.charCodeAt(i)) >>> 0;
  }
  return palette[hash % palette.length] ?? "#2563EB";
}

export function initialsOf(name: string): string {
  const parts = name.trim().split(/\s+/).filter(Boolean);
  if (parts.length === 0) return "Z";
  const first = parts[0] ?? "";
  if (parts.length === 1) return first.slice(0, 2).toUpperCase();
  const last = parts[parts.length - 1] ?? "";
  const fChar = first[0] ?? "";
  const lChar = last[0] ?? "";
  return (fChar + lChar).toUpperCase() || "Z";
}

export function formatCallDuration(totalSeconds: number): string {
  const safe = Math.max(0, Math.floor(totalSeconds));
  const mins = Math.floor(safe / 60);
  const secs = safe % 60;
  return `${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
}

export function findVnMatchRanges(text: string, query: string): [number, number][] {
  const foldedQuery = foldVnSearch(query.trim());
  if (!foldedQuery || !text) return [];

  const charStarts: number[] = [];
  let foldedText = "";
  let utf16Index = 0;
  for (const ch of text) {
    const foldedCh = DIACRITIC_MAP[ch.toLowerCase()] ?? ch.toLowerCase();
    for (const _part of foldedCh) {
      charStarts.push(utf16Index);
    }
    foldedText += foldedCh;
    utf16Index += ch.length;
  }
  charStarts.push(utf16Index);

  const ranges: [number, number][] = [];
  let pos = 0;
  while (pos <= foldedText.length - foldedQuery.length) {
    const found = foldedText.indexOf(foldedQuery, pos);
    if (found === -1) break;
    const start = charStarts[found] ?? 0;
    const end = charStarts[found + foldedQuery.length] ?? text.length;
    if (end > start) {
      ranges.push([start, end]);
    }
    pos = found + foldedQuery.length;
  }
  return ranges;
}

export function buildSearchSnippet(text: string, query: string, contextBefore = 24): string {
  const ranges = findVnMatchRanges(text, query);
  const first = ranges[0];
  if (!first || first[0] <= contextBefore + 10) return text;
  return `…${text.slice(first[0] - contextBefore)}`;
}

export function scoreVnMatch(haystack: string, query: string): number {
  const foldedQuery = foldVnSearch(query.trim());
  if (!foldedQuery) return 0;
  const foldedHaystack = foldVnSearch(haystack);
  const idx = foldedHaystack.indexOf(foldedQuery);
  if (idx === -1) return 0;
  if (idx === 0) return 3;
  const prev = foldedHaystack[idx - 1] ?? "";
  if (/[\s.,\-_/()[\]]/.test(prev)) return 2;
  return 1;
}
