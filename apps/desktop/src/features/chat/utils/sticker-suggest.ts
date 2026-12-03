export function normalizeStickerKeyword(input: string): string {
  return input
    .replace(/\u00a0/g, " ")
    .trim()
    .split(/\s+/)
    .filter(Boolean)
    .join(" ")
    .toLowerCase();
}

export function stripVietnameseDiacritics(input: string): string {
  return input
    .normalize("NFD")
    .replace(/[\u0300-\u036f]/g, "")
    .replace(/[đĐ]/g, (ch) => (ch === "Đ" ? "D" : "d"));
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
  const stripped = stripVietnameseDiacritics(normalized);
  if (stripped && keywordSet.has(stripped)) {
    return stripped;
  }
  return null;
}
