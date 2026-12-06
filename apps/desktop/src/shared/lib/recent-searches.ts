export interface RecentThreadSearch {
  id: string;
  name: string;
  avatar: string;
  is_group: boolean;
}

export interface RecentPhoneSearch {
  user_id: string;
  name: string;
  avatar: string;
  phone: string;
}

export function recentThreadSearchKey(uin: string | null | undefined): string {
  return `alolite.recent_thread_searches.${uin || "default"}`;
}

export function recentPhoneSearchKey(uin: string | null | undefined): string {
  return `alolite.recent_phone_searches.${uin || "default"}`;
}

export function loadRecentSearches<T>(storageKey: string): T[] {
  if (typeof localStorage === "undefined") return [];
  try {
    const raw = localStorage.getItem(storageKey);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    return Array.isArray(parsed) ? (parsed as T[]) : [];
  } catch {
    return [];
  }
}

function saveRecentSearches(storageKey: string, items: readonly unknown[]): void {
  if (typeof localStorage === "undefined") return;
  try {
    localStorage.setItem(storageKey, JSON.stringify(items));
  } catch {
    // Best-effort local persistence; ignore quota or storage access errors.
  }
}

export function recordRecentSearch<T>(
  storageKey: string,
  item: T,
  getKey: (entry: T) => string,
  limit = 10,
): T[] {
  const targetKey = getKey(item);
  const current = loadRecentSearches<T>(storageKey);
  const next = [item, ...current.filter((entry) => getKey(entry) !== targetKey)].slice(0, limit);
  saveRecentSearches(storageKey, next);
  return next;
}

export function removeRecentSearch<T>(
  storageKey: string,
  targetKey: string,
  getKey: (entry: T) => string,
): T[] {
  const next = loadRecentSearches<T>(storageKey).filter((entry) => getKey(entry) !== targetKey);
  saveRecentSearches(storageKey, next);
  return next;
}

export function clearRecentSearches(storageKey: string): void {
  if (typeof localStorage === "undefined") return;
  try {
    localStorage.removeItem(storageKey);
  } catch {
    // Best-effort local cleanup.
  }
}
