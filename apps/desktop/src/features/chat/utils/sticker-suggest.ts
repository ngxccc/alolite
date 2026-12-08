import { foldVnSearch } from "@/shared/utils/text";

export function normalizeStickerKeyword(input: string): string {
  return input
    .replace(/\u00a0/g, " ")
    .trim()
    .split(/\s+/)
    .filter(Boolean)
    .join(" ")
    .toLowerCase();
}

export function matchStickerSuggestKeyword(
  input: string,
  keywordSet: ReadonlySet<string>,
  maxWords: number,
): string | null {
  if (keywordSet.size === 0 || !input || input.startsWith("#") || input.includes("\n")) {
    return null;
  }
  const normalized = normalizeStickerKeyword(input);
  if (!normalized || normalized.includes("http")) {
    return null;
  }
  const wordCount = normalized.split(" ").length;
  if (maxWords > 0 && wordCount > maxWords) {
    return null;
  }
  if (keywordSet.has(normalized)) {
    return normalized;
  }
  const stripped = foldVnSearch(normalized);
  if (stripped && keywordSet.has(stripped)) {
    return stripped;
  }
  return null;
}
