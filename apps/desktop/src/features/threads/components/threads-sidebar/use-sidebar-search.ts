import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { Thread } from "@/shared/types/ipc.generated";
import { formatIpcError, getIpcClient } from "@/shared/api/ipc";
import {
  clearRecentSearches,
  loadRecentSearches,
  recentThreadSearchKey,
  recordRecentSearch,
  removeRecentSearch,
  type RecentThreadSearch,
} from "@/shared/lib/recent-searches";
import {
  isFileMessage,
  resolveMessageDomKey,
  stripFallbackMediaPrefix,
} from "@/shared/domain/messages";
import { matchesVnQuery, scoreVnMatch } from "@/shared/utils/text";
import { useAuthStore, useChatStore, useContactsStore, useUIStore } from "@/stores";

export type SidebarSearchTab = "all" | "contacts" | "messages" | "files";

export interface SidebarSearchResults {
  contacts: { thread: Thread; score: number; matchedMemberName?: string }[];
  messages: { thread: Thread; msg: Thread["messages"][number]; msgKey: string }[];
  files: { thread: Thread; msg: Thread["messages"][number]; msgKey: string }[];
}

export function cleanSidebarPreview(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return "";
  if (/^(?:content|file|ph|assets-library):\/\//i.test(trimmed)) return "Hình ảnh";
  if (/^\[\^\d+,\d+\^\]$/.test(trimmed)) return "[Nhãn dán]";
  return stripFallbackMediaPrefix(trimmed);
}

export function useSidebarSearch(threads: Thread[]) {
  const currentUin = useAuthStore((s) => s.uin);
  const searchQuery = useChatStore((s) => s.searchQuery);
  const setSearchQuery = useChatStore((s) => s.setSearchQuery);
  const sidebarSearchFocusSeq = useUIStore((s) => s.sidebarSearchFocusSeq);
  const phoneLookupResult = useContactsStore((s) => s.phoneLookupResult);
  const phoneLookupLoading = useContactsStore((s) => s.phoneLookupLoading);
  const phoneLookupError = useContactsStore((s) => s.phoneLookupError);
  const setPhoneLookupResult = useContactsStore((s) => s.setPhoneLookupResult);
  const setPhoneLookupLoading = useContactsStore((s) => s.setPhoneLookupLoading);
  const setPhoneLookupError = useContactsStore((s) => s.setPhoneLookupError);

  const searchInputRef = useRef<HTMLInputElement>(null);
  const [searchActive, setSearchActive] = useState(false);
  const [searchTab, setSearchTab] = useState<SidebarSearchTab>("all");
  const searchStorageKey = recentThreadSearchKey(currentUin);
  const [recentSearches, setRecentSearches] = useState<RecentThreadSearch[]>(() =>
    loadRecentSearches<RecentThreadSearch>(searchStorageKey),
  );
  const recentSearchVersionRef = useRef(0);

  useEffect(() => {
    recentSearchVersionRef.current = 0;
    setRecentSearches(loadRecentSearches<RecentThreadSearch>(searchStorageKey));
  }, [searchStorageKey]);

  const syncRecentSearchesToServer = useCallback((next: RecentThreadSearch[]) => {
    const nowSec = Math.floor(Date.now() / 1000);
    const payload = next.map((item, idx) => ({
      thread_id: item.id,
      is_group: item.is_group,
      last_update_time: nowSec - idx,
    }));
    void getIpcClient()
      .updateRecentSearches(payload, recentSearchVersionRef.current)
      .then((res) => {
        recentSearchVersionRef.current = res.version;
      })
      .catch((err) => {
        console.warn("[recent_search] update failed:", err);
      });
  }, []);

  const recordRecentThread = useCallback(
    (item: RecentThreadSearch) => {
      const next = recordRecentSearch<RecentThreadSearch>(
        searchStorageKey,
        item,
        (entry) => entry.id,
      );
      setRecentSearches(next);
      syncRecentSearchesToServer(next);
    },
    [searchStorageKey, syncRecentSearchesToServer],
  );

  const removeRecentThread = useCallback(
    (id: string) => {
      const next = removeRecentSearch<RecentThreadSearch>(
        searchStorageKey,
        id,
        (entry) => entry.id,
      );
      setRecentSearches(next);
      syncRecentSearchesToServer(next);
    },
    [searchStorageKey, syncRecentSearchesToServer],
  );

  const clearAllRecentThreads = useCallback(() => {
    clearRecentSearches(searchStorageKey);
    setRecentSearches([]);
    syncRecentSearchesToServer([]);
  }, [searchStorageKey, syncRecentSearchesToServer]);

  useEffect(() => {
    if (!currentUin && !searchActive) return;
    let cancelled = false;
    void getIpcClient()
      .fetchRecentSearches(recentSearchVersionRef.current)
      .then((res) => {
        if (cancelled) return;
        recentSearchVersionRef.current = res.version;
        const allThreads = useChatStore.getState().threads;
        const exactById = new Map(allThreads.map((t) => [t.id, t]));
        const cleanById = new Map(allThreads.map((t) => [t.id.replace(/^(?:group_|g)/i, ""), t]));
        const cachedById = new Map(
          loadRecentSearches<RecentThreadSearch>(searchStorageKey).map((item) => [item.id, item]),
        );
        const merged: RecentThreadSearch[] = res.items.slice(0, 10).map((entry) => {
          const clean = entry.thread_id.replace(/^(?:group_|g)/i, "");
          const live = exactById.get(entry.thread_id) ?? cleanById.get(clean);
          const cached =
            cachedById.get(entry.thread_id) ?? (live ? cachedById.get(live.id) : undefined);
          return {
            id: live?.id ?? entry.thread_id,
            name: live?.name ?? cached?.name ?? entry.thread_id,
            avatar: live?.avatar ?? cached?.avatar ?? "",
            is_group: live?.is_group ?? entry.is_group,
          };
        });
        setRecentSearches(merged);
        try {
          localStorage.setItem(searchStorageKey, JSON.stringify(merged));
        } catch {
          // Best-effort local cache sync.
        }
      })
      .catch((err) => {
        console.warn("[recent_search] list failed:", err);
      });
    return () => {
      cancelled = true;
    };
  }, [currentUin, searchActive, searchStorageKey]);

  const closeSearch = useCallback(() => {
    setSearchQuery("");
    setSearchActive(false);
    setSearchTab("all");
    setPhoneLookupResult(null);
    setPhoneLookupError(null);
    setPhoneLookupLoading(false);
    searchInputRef.current?.blur();
  }, [setPhoneLookupError, setPhoneLookupLoading, setPhoneLookupResult, setSearchQuery]);

  useEffect(() => {
    if (sidebarSearchFocusSeq === 0) return;
    setSearchActive(true);
    const id = window.setTimeout(() => {
      searchInputRef.current?.focus();
    }, 0);
    return () => window.clearTimeout(id);
  }, [sidebarSearchFocusSeq]);

  const trimmedSearch = searchQuery.trim();
  const phoneSearchDigits = trimmedSearch.replace(/\D/g, "");
  const isPhoneSearchQuery = phoneSearchDigits.length >= 8 && !/[a-zA-ZÀ-ỹ]/.test(trimmedSearch);

  const searchResults = useMemo<SidebarSearchResults>(() => {
    if (!searchActive || !trimmedSearch) {
      return {
        contacts: [],
        messages: [],
        files: [],
      };
    }
    const contacts: SidebarSearchResults["contacts"] = [];
    for (const t of threads) {
      if (t.presentation?.hidden) continue;
      const nameScore = scoreVnMatch(t.name, trimmedSearch);
      if (nameScore > 0) {
        contacts.push({ thread: t, score: nameScore });
        continue;
      }
      if (t.is_group && t.presentation.members.length > 0) {
        let bestMember: { name: string; score: number } | null = null;
        for (const m of t.presentation.members) {
          const mScore = scoreVnMatch(m.name, trimmedSearch);
          if (mScore > 0 && (!bestMember || mScore > bestMember.score)) {
            bestMember = { name: m.name, score: mScore };
          }
        }
        if (bestMember) {
          contacts.push({
            thread: t,
            score: bestMember.score * 0.25,
            matchedMemberName: bestMember.name,
          });
        }
      }
    }
    contacts.sort(
      (a, b) =>
        b.score - a.score ||
        b.thread.presentation.last_message_ts - a.thread.presentation.last_message_ts,
    );

    const messages: SidebarSearchResults["messages"] = [];
    const files: SidebarSearchResults["files"] = [];
    for (const t of threads) {
      if (t.presentation?.hidden) continue;
      for (let i = 0; i < t.messages.length; i += 1) {
        const m = t.messages[i];
        if (!m) continue;
        const msgKey = resolveMessageDomKey(m, i);
        if (isFileMessage(m)) {
          const title = m.link_title || stripFallbackMediaPrefix(m.text);
          if (matchesVnQuery(title, trimmedSearch)) {
            files.push({ thread: t, msg: m, msgKey });
          }
        } else {
          const cleaned = stripFallbackMediaPrefix(m.text);
          if (cleaned && matchesVnQuery(cleaned, trimmedSearch)) {
            messages.push({ thread: t, msg: m, msgKey });
          }
        }
      }
    }
    messages.sort((a, b) => b.msg.ts - a.msg.ts);
    files.sort((a, b) => b.msg.ts - a.msg.ts);
    return { contacts, messages, files };
  }, [searchActive, threads, trimmedSearch]);

  useEffect(() => {
    if (!isPhoneSearchQuery) {
      setPhoneLookupResult(null);
      setPhoneLookupError(null);
      setPhoneLookupLoading(false);
      return;
    }
    const timer = window.setTimeout(() => {
      setPhoneLookupError(null);
      setPhoneLookupLoading(true);
      void getIpcClient()
        .lookupPhone(trimmedSearch)
        .catch((err) => {
          setPhoneLookupError(formatIpcError(err));
        });
    }, 350);
    return () => window.clearTimeout(timer);
  }, [
    isPhoneSearchQuery,
    setPhoneLookupError,
    setPhoneLookupLoading,
    setPhoneLookupResult,
    trimmedSearch,
  ]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === "k") {
        e.preventDefault();
        searchInputRef.current?.focus();
        searchInputRef.current?.select();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  const handleSearchKeyDown = (key: string) => {
    if (key !== "Enter") return;
    if (isPhoneSearchQuery) {
      setPhoneLookupError(null);
      setPhoneLookupLoading(true);
      void getIpcClient()
        .lookupPhone(trimmedSearch)
        .catch((err) => {
          setPhoneLookupError(formatIpcError(err));
        });
    }
  };

  return {
    searchInputRef,
    searchQuery,
    setSearchQuery,
    searchActive,
    setSearchActive,
    searchTab,
    setSearchTab,
    trimmedSearch,
    isPhoneSearchQuery,
    searchResults,
    recentSearches,
    phoneLookupResult,
    phoneLookupLoading,
    phoneLookupError,
    closeSearch,
    handleSearchKeyDown,
    recordRecentThread,
    removeRecentThread,
    clearAllRecentThreads,
  };
}
