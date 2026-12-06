export const TYPING_TTL_MS = 5000;

export interface TypingEntry {
  senderId: string;
  expiresAt: number;
}

export function pruneTypingEntries(entries: readonly TypingEntry[], nowMs: number): TypingEntry[] {
  return entries.filter((entry) => entry.expiresAt > nowMs);
}

export function formatTypingLabel(
  entries: readonly TypingEntry[],
  isGroup: boolean,
  resolveName: (senderId: string) => string,
): string | null {
  if (entries.length === 0) return null;
  if (!isGroup) {
    return "Đang soạn tin...";
  }

  const names: string[] = [];
  const seen = new Set<string>();
  for (const entry of entries) {
    if (seen.has(entry.senderId)) continue;
    seen.add(entry.senderId);
    const resolved = resolveName(entry.senderId).trim();
    names.push(resolved || "Ai đó");
  }

  if (names.length === 0) return null;
  if (names.length === 1) {
    return `${names[0]} đang soạn tin...`;
  }
  if (names.length === 2) {
    return `${names[0]}, ${names[1]} đang soạn tin...`;
  }
  return `${names[0]}, ${names[1]} và ${names.length - 2} người khác đang soạn tin...`;
}
