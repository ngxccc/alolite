import type { AppSettings } from "@/shared/types/ipc.generated";

export type InboxTab = "priority" | "other";

export type ThreadPresentationSettings = Pick<
  AppSettings,
  "pinned_threads" | "hidden_threads" | "archived_threads" | "muted_threads"
> &
  Partial<Pick<AppSettings, "preserve_recalled_messages">>;

export interface ThreadProjectionContext {
  readonly pinnedSet: ReadonlySet<string>;
  readonly hiddenSet: ReadonlySet<string>;
  readonly archivedSet: ReadonlySet<string>;
  readonly settings: Pick<AppSettings, "muted_threads">;
  readonly preserveRecalledMessages: boolean;
  readonly nowUnix: number;
}

export const DIGITS_ONLY_REGEX = /^\d+$/;

export function compareNumericIds(a: string, b: string): number | null {
  if (!DIGITS_ONLY_REGEX.test(a) || !DIGITS_ONLY_REGEX.test(b)) return null;
  const na = a.replace(/^0+/, "") || "0";
  const nb = b.replace(/^0+/, "") || "0";
  if (na.length !== nb.length) return na.length < nb.length ? -1 : 1;
  return na === nb ? 0 : na < nb ? -1 : 1;
}

export type GroupMemberRole = "owner" | "admin" | "member";
