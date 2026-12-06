import { describe, expect, test } from "bun:test";
import {
  clearRecentSearches,
  loadRecentSearches,
  recentPhoneSearchKey,
  recentThreadSearchKey,
  recordRecentSearch,
  removeRecentSearch,
} from "./recent-searches";

describe("recent-searches helpers", () => {
  test("keys are scoped by account uin", () => {
    expect(recentThreadSearchKey("123")).toBe("alolite.recent_thread_searches.123");
    expect(recentPhoneSearchKey(null)).toBe("alolite.recent_phone_searches.default");
  });

  test("records, deduplicates, caps, removes, and clears items in localStorage", () => {
    const store = new Map<string, string>();
    (globalThis as Record<string, unknown>).localStorage = {
      getItem: (k: string) => store.get(k) ?? null,
      setItem: (k: string, v: string) => {
        store.set(k, v);
      },
      removeItem: (k: string) => {
        store.delete(k);
      },
    };

    const key = recentThreadSearchKey("u1");
    recordRecentSearch(key, { id: "a", name: "Alice" }, (x) => x.id, 2);
    recordRecentSearch(key, { id: "b", name: "Bob" }, (x) => x.id, 2);
    const deduped = recordRecentSearch(key, { id: "a", name: "Alice Updated" }, (x) => x.id, 2);
    expect(deduped).toEqual([
      { id: "a", name: "Alice Updated" },
      { id: "b", name: "Bob" },
    ]);

    const capped = recordRecentSearch(key, { id: "c", name: "Charlie" }, (x) => x.id, 2);
    expect(capped).toEqual([
      { id: "c", name: "Charlie" },
      { id: "a", name: "Alice Updated" },
    ]);

    const afterRemove = removeRecentSearch<{ id: string; name: string }>(key, "c", (x) => x.id);
    expect(afterRemove).toEqual([{ id: "a", name: "Alice Updated" }]);

    clearRecentSearches(key);
    expect(loadRecentSearches(key)).toEqual([]);
  });
});
