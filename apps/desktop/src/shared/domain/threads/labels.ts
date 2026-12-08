import type { ConversationLabel, Thread } from "@/shared/types/ipc.generated";

export const DEFAULT_LABEL_COLOR = "#64748b";

function stripGroupLabelPrefix(id: string): string {
  return id.trim().replace(/^(?:group_|g_|g)/i, "");
}

export function resolveGroupThread(
  threadsById: Readonly<Record<string, Thread | undefined>>,
  rawGroupId: string,
): Thread | undefined {
  const trimmed = rawGroupId.trim();
  if (!trimmed) return undefined;
  const bare = stripGroupLabelPrefix(trimmed);
  return (
    threadsById[trimmed] ??
    threadsById[`g${bare}`] ??
    threadsById[`g_${bare}`] ??
    threadsById[`group_${bare}`] ??
    threadsById[bare]
  );
}

function isGroupLabelEntry(id: string): boolean {
  return /^(?:group_|g_|g)/i.test(id.trim());
}

export function getLabelBadgeForeground(hex: string): "#0f172a" | "#ffffff" {
  const clean = hex.trim().replace(/^#/, "");
  const full =
    clean.length === 3
      ? clean
          .split("")
          .map((c) => c + c)
          .join("")
      : clean;
  if (!/^[0-9a-fA-F]{6}$/.test(full)) return "#ffffff";
  const r = Number.parseInt(full.slice(0, 2), 16) / 255;
  const g = Number.parseInt(full.slice(2, 4), 16) / 255;
  const b = Number.parseInt(full.slice(4, 6), 16) / 255;
  const luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b;
  return luminance > 0.58 ? "#0f172a" : "#ffffff";
}

export function buildThreadLabelMap(
  labels: readonly ConversationLabel[],
): Map<string, ConversationLabel> {
  const map = new Map<string, ConversationLabel>();
  for (const label of labels) {
    for (const rawCid of label.conversations) {
      const cid = rawCid.trim();
      if (!cid) continue;
      if (!map.has(cid)) map.set(cid, label);
      if (isGroupLabelEntry(cid)) {
        const bare = stripGroupLabelPrefix(cid);
        if (bare) {
          for (const variant of [bare, `g_${bare}`, `g${bare}`, `group_${bare}`]) {
            if (!map.has(variant)) map.set(variant, label);
          }
        }
      }
    }
  }
  return map;
}

export function resolveLabelThreadIds(
  labels: readonly ConversationLabel[],
  selectedLabelId: number | null,
): Set<string> | null {
  if (selectedLabelId === null) return null;
  const label = labels.find((l) => l.id === selectedLabelId);
  if (!label) return new Set();
  const ids = new Set<string>();
  for (const rawCid of label.conversations) {
    const cid = rawCid.trim();
    if (!cid) continue;
    ids.add(cid);
    if (isGroupLabelEntry(cid)) {
      const bare = stripGroupLabelPrefix(cid);
      if (bare) {
        ids.add(bare);
        ids.add(`g_${bare}`);
        ids.add(`g${bare}`);
        ids.add(`group_${bare}`);
      }
    }
  }
  return ids;
}
