import {
  MUTE_DURATION_PRESETS,
  computeMuteUntilSec,
  resolveMuteDurationSec,
} from "@/features/threads/utils/mute-presets";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { CreateGroupDialog } from "./create-group-dialog";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  Archive,
  ArchiveRestore,
  BellOff,
  Check,
  CheckCheck,
  ChevronRight,
  Eye,
  EyeOff,
  FileText,
  ListFilter,
  Loader2,
  MailCheck,
  MailOpen,
  MoreHorizontal,
  Pin,
  PinOff,
  Search,
  Tag,
  Trash2,
  Users,
  X,
} from "lucide-react";
import type { Thread } from "@/shared/types/ipc.generated";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/shared/ui/alert-dialog";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import { HiddenChatPinDialog } from "@/shared/ui/hidden-chat-pin-dialog";
import { LabelManagerDialog } from "./label-manager-dialog";
import { Input } from "@/shared/ui/input";
import { Tabs, TabsList, TabsTrigger } from "@/shared/ui/tabs";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/shared/ui/tooltip";
import {
  deleteThreadWithFeedback,
  fetchRecentSearches,
  formatIpcError,
  lookupPhone,
  markThreadUnread,
  sendSeen,
  setThreadLabel,
  updateRecentSearches,
} from "@/shared/commands";
import { UserAvatar } from "@/shared/ui/user-avatar";
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuSub,
  ContextMenuSubContent,
  ContextMenuSubTrigger,
  ContextMenuTrigger,
} from "@/shared/ui/context-menu";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/shared/ui/dropdown-menu";
import {
  clearRecentSearches,
  loadRecentSearches,
  recentThreadSearchKey,
  recordRecentSearch,
  removeRecentSearch,
  type RecentThreadSearch,
} from "@/shared/lib/recent-searches";
import { hasVisibleDraftIndicator } from "@/shared/domain/thread-drafts";
import { cn } from "cn";
import {
  ANTI_PEEKING_THREAD_BLUR_CLASS,
  formatAntiPeekingShortcut,
} from "@/shared/domain/anti-peeking";
import {
  useAuthStore,
  useChatStore,
  useContactsStore,
  useSettingsStore,
  selectAntiPeekingActive,
  useUIStore,
} from "@/stores";
import {
  countUnreadByInboxTab,
  filterVisibleThreads,
  isThreadArchived,
  isThreadHidden,
  isCloudThread,
  resolveLastValidClientMessageId,
  isThreadMuted,
  isThreadPinned,
  buildThreadLabelMap,
  DEFAULT_LABEL_COLOR,
  getLabelBadgeForeground,
  resolveLabelThreadIds,
  resolveNewestSeenMessageId,
  sortThreads,
  threadMemberCount,
  threadUnreadCount,
} from "@/shared/domain/threads";
import {
  isFileMessage,
  resolveMessageDomKey,
  stripFallbackMediaPrefix,
} from "@/shared/domain/messages";
import { buildSearchSnippet, matchesVnQuery, scoreVnMatch } from "@/shared/utils/text";
import { HighlightedText } from "@/shared/ui/highlighted-text";

const ESTIMATE_THREAD_ROW_SIZE = () => 58;
type SidebarSearchTab = "all" | "contacts" | "messages" | "files";

function cleanSidebarPreview(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return "";
  if (/^(?:content|file|ph|assets-library):\/\//i.test(trimmed)) return "Hình ảnh";
  if (/^\[\^\d+,\d+\^\]$/.test(trimmed)) return "[Nhãn dán]";
  return stripFallbackMediaPrefix(trimmed);
}

export function ThreadsSidebar() {
  const currentUin = useAuthStore((s) => s.uin);
  const threads = useChatStore((s) => s.threads);
  const draftsByThread = useChatStore((s) => s.draftsByThread);
  const selectedThreadId = useChatStore((s) => s.selectedThreadId);
  const typingByThread = useChatStore((s) => s.typingByThread);
  const showTypingIndicator = useSettingsStore((s) => s.settings?.show_typing_indicator ?? true);
  const threadFilter = useChatStore((s) => s.threadFilter);
  const inboxTab = useChatStore((s) => s.inboxTab);
  const setInboxTab = useChatStore((s) => s.setInboxTab);
  const searchQuery = useChatStore((s) => s.searchQuery);
  const conversationLabels = useChatStore((s) => s.conversationLabels);
  const selectedLabelId = useChatStore((s) => s.selectedLabelId);
  const setSelectedLabelId = useChatStore((s) => s.setSelectedLabelId);
  const settings = useSettingsStore((s) => s.settings);
  const selectThread = useChatStore((s) => s.selectThread);
  const setQuoteHighlightId = useChatStore((s) => s.setQuoteHighlightId);
  const setThreadFilter = useChatStore((s) => s.setThreadFilter);
  const setSearchQuery = useChatStore((s) => s.setSearchQuery);
  const togglePinThread = useSettingsStore((s) => s.togglePinThread);
  const toggleArchiveThread = useSettingsStore((s) => s.toggleArchiveThread);
  const muteThread = useSettingsStore((s) => s.muteThread);
  const hideThread = useSettingsStore((s) => s.hideThread);
  const unhideThread = useSettingsStore((s) => s.unhideThread);
  const setProfileModalUser = useUIStore((s) => s.setProfileModalUser);
  const sidebarSearchFocusSeq = useUIStore((s) => s.sidebarSearchFocusSeq);
  const antiPeekingBlur = useUIStore((s) => s.antiPeekingBlur);
  const toggleAntiPeekingBlur = useUIStore((s) => s.toggleAntiPeekingBlur);
  const antiPeekingActive = useUIStore(selectAntiPeekingActive);
  const setActiveSection = useUIStore((s) => s.setActiveSection);
  const setInChatSearchOpen = useUIStore((s) => s.setInChatSearchOpen);
  const threadsSidebarOpen = useUIStore((s) => s.threadsSidebarOpen);
  const showToast = useUIStore((s) => s.showToast);
  const [createGroupOpen, setCreateGroupOpen] = useState(false);
  const phoneLookupResult = useContactsStore((s) => s.phoneLookupResult);
  const phoneLookupLoading = useContactsStore((s) => s.phoneLookupLoading);
  const phoneLookupError = useContactsStore((s) => s.phoneLookupError);
  const setPhoneLookupResult = useContactsStore((s) => s.setPhoneLookupResult);
  const setPhoneLookupLoading = useContactsStore((s) => s.setPhoneLookupLoading);
  const setPhoneLookupError = useContactsStore((s) => s.setPhoneLookupError);
  const userOnlineMap = useContactsStore((s) => s.userOnlineMap);

  const listRef = useRef<HTMLDivElement>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const [unreadOnly, setUnreadOnly] = useState(false);
  const [searchActive, setSearchActive] = useState(false);
  const [searchTab, setSearchTab] = useState<SidebarSearchTab>("all");
  const searchStorageKey = recentThreadSearchKey(currentUin);
  const [recentSearches, setRecentSearches] = useState<RecentThreadSearch[]>(() =>
    loadRecentSearches<RecentThreadSearch>(searchStorageKey),
  );
  const recentSearchVersionRef = useRef(0);
  const [showHiddenThreads, setShowHiddenThreads] = useState(false);
  const [revealPinDialogOpen, setRevealPinDialogOpen] = useState(false);
  const [pinDialogThread, setPinDialogThread] = useState<Thread | null>(null);
  const isSyncing = useChatStore((s) => s.isSyncing);
  const [labelManagerOpen, setLabelManagerOpen] = useState(false);
  const [pendingDeleteThread, setPendingDeleteThread] = useState<Thread | null>(null);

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
    void updateRecentSearches(payload, recentSearchVersionRef.current)
      .then((res) => {
        recentSearchVersionRef.current = res.version;
      })
      .catch((err) => {
        console.warn("[recent_search] update failed:", err);
      });
  }, []);

  useEffect(() => {
    if (!currentUin && !searchActive) return;
    let cancelled = false;
    void fetchRecentSearches(recentSearchVersionRef.current)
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

  const searchResults = useMemo(() => {
    if (!searchActive || !trimmedSearch) {
      return {
        contacts: [] as { thread: Thread; score: number; matchedMemberName?: string }[],
        messages: [] as { thread: Thread; msg: Thread["messages"][number]; msgKey: string }[],
        files: [] as { thread: Thread; msg: Thread["messages"][number]; msgKey: string }[],
      };
    }
    const contacts: { thread: Thread; score: number; matchedMemberName?: string }[] = [];
    for (const t of threads) {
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

    const messages: { thread: Thread; msg: Thread["messages"][number]; msgKey: string }[] = [];
    const files: { thread: Thread; msg: Thread["messages"][number]; msgKey: string }[] = [];
    for (const t of threads) {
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
      void lookupPhone(trimmedSearch).catch((err) => {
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

  const isMac =
    typeof navigator !== "undefined" && /Mac|iPod|iPhone|iPad/i.test(navigator.platform);
  const shortcutLabel = isMac ? "⌘K" : "Ctrl+K";
  const antiPeekingShortcut = formatAntiPeekingShortcut(isMac);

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

  const showInboxTabs = Boolean(settings?.archived_chat_status) && !showHiddenThreads;
  const activeInboxTab = showInboxTabs ? inboxTab : null;

  const { priorityUnread, otherUnread } = useMemo(
    () => countUnreadByInboxTab(threads, settings),
    [threads, settings],
  );

  const totalUnread = showInboxTabs
    ? inboxTab === "other"
      ? otherUnread
      : priorityUnread
    : priorityUnread + otherUnread;

  const orderedThreads = useMemo(
    () => (settings ? sortThreads(threads, settings) : threads),
    [threads, settings],
  );

  const labelThreadIds = useMemo(
    () => resolveLabelThreadIds(conversationLabels, selectedLabelId),
    [conversationLabels, selectedLabelId],
  );

  const threadLabelMap = useMemo(
    () => buildThreadLabelMap(conversationLabels),
    [conversationLabels],
  );

  const visibleThreads = useMemo(
    () =>
      filterVisibleThreads(
        orderedThreads,
        settings,
        threadFilter,
        unreadOnly,
        searchQuery,
        showHiddenThreads,
        labelThreadIds,
        activeInboxTab,
      ),
    [
      orderedThreads,
      settings,
      threadFilter,
      unreadOnly,
      searchQuery,
      showHiddenThreads,
      labelThreadIds,
      activeInboxTab,
    ],
  );

  const getScrollElement = useCallback(() => listRef.current, []);
  const getItemKey = useCallback(
    (index: number) => visibleThreads.at(index)?.id ?? index,
    [visibleThreads],
  );

  const virtualizer = useVirtualizer({
    count: visibleThreads.length,
    getScrollElement,
    estimateSize: ESTIMATE_THREAD_ROW_SIZE,
    getItemKey,
    overscan: 8,
  });
  const handleSearchKeyDown = (key: string) => {
    if (key !== "Enter") return;
    if (isPhoneSearchQuery) {
      setPhoneLookupError(null);
      setPhoneLookupLoading(true);
      void lookupPhone(trimmedSearch).catch((err) => {
        setPhoneLookupError(formatIpcError(err));
      });
    }
  };

  const togglePin = (thread: Thread) => {
    void togglePinThread(thread.id, thread.is_group);
  };

  const toggleMute = (thread: Thread, durationSec: number, mute: boolean) => {
    const untilSec = mute ? computeMuteUntilSec(durationSec) : null;
    void muteThread(thread.id, thread.is_group, mute ? durationSec : -1, mute, untilSec);
  };

  const toggleHide = (thread: Thread) => {
    if (isThreadHidden(thread, settings)) {
      void unhideThread(thread.id, thread.is_group);
      return;
    }
    setPinDialogThread(thread);
  };

  const pinDialogMode = revealPinDialogOpen
    ? "verify_reveal"
    : pinDialogThread
      ? settings && !settings.hidden_chat_pin_configured
        ? "set"
        : "verify_hide"
      : null;

  if (!threadsSidebarOpen) {
    return null;
  }

  return (
    <section
      aria-label="Danh sách hội thoại"
      className="flex h-full w-75 shrink-0 flex-col border-r border-border bg-sidebar text-sidebar-foreground"
    >
      <header className="flex shrink-0 flex-col gap-1.5 border-b border-border px-3 pt-2.5 pb-0">
        <div className={cn("flex items-center gap-1", searchActive && "pb-2.5")}>
          {/* hygiene-allow: focus-delegate */}
          <div
            title={`Tìm kiếm (${shortcutLabel})`}
            onClick={() => {
              setSearchActive(true);
              searchInputRef.current?.focus();
            }}
            className="flex h-8 min-w-0 flex-1 cursor-text items-center gap-1.5 rounded-md border border-input bg-background px-2 focus-within:ring-1 focus-within:ring-ring"
          >
            <Search className="h-4 w-4 shrink-0 text-muted-foreground" aria-hidden="true" />
            <Input
              ref={searchInputRef}
              type="text"
              aria-label="Tìm kiếm hội thoại"
              value={searchQuery}
              onFocus={() => setSearchActive(true)}
              onChange={(e) => setSearchQuery(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Escape") {
                  closeSearch();
                  return;
                }
                handleSearchKeyDown(e.key);
              }}
              placeholder={searchActive ? "Tìm kiếm hoặc nhập SĐT…" : "Tìm kiếm, nhập SĐT…"}
              // hygiene-allow: parent-focus-within
              className="h-full w-full border-0 bg-transparent py-1 pr-0 pl-0.5 text-sm leading-normal text-foreground shadow-none placeholder:text-muted-foreground focus-visible:ring-0 dark:bg-transparent"
            />
            {searchQuery ? (
              <Tooltip>
                <TooltipTrigger
                  render={
                    <Button
                      type="button"
                      variant="ghost"
                      size="icon-xs"
                      aria-label="Xóa tìm kiếm"
                      onClick={(e) => {
                        e.stopPropagation();
                        setSearchQuery("");
                        searchInputRef.current?.focus();
                      }}
                      className="inline-flex h-4 w-4 shrink-0 cursor-pointer items-center justify-center p-0 text-muted-foreground hover:text-foreground"
                    >
                      <X className="h-3 w-3" aria-hidden="true" />
                    </Button>
                  }
                />
                <TooltipContent>Xóa tìm kiếm</TooltipContent>
              </Tooltip>
            ) : null}
          </div>

          {searchActive ? (
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onClick={closeSearch}
              className="h-8 shrink-0 px-2.5 text-xs font-medium text-foreground"
            >
              Đóng
            </Button>
          ) : (
            <>
              <Tooltip>
                <TooltipTrigger
                  render={
                    <Button
                      type="button"
                      variant="ghost"
                      size="icon-sm"
                      aria-label="Tạo nhóm"
                      onClick={() => setCreateGroupOpen(true)}
                      className="h-7 w-7 shrink-0 text-muted-foreground hover:bg-accent hover:text-foreground"
                    >
                      <Users className="h-4 w-4" aria-hidden="true" />
                    </Button>
                  }
                />
                <TooltipContent>Tạo nhóm</TooltipContent>
              </Tooltip>
              <Tooltip>
                <TooltipTrigger
                  render={
                    <Button
                      type="button"
                      variant={antiPeekingBlur ? "secondary" : "ghost"}
                      size="icon-sm"
                      aria-label={`Chế độ chống nhìn trộm (${antiPeekingShortcut})`}
                      aria-pressed={antiPeekingBlur}
                      onClick={toggleAntiPeekingBlur}
                      className={cn(
                        "h-7 w-7 shrink-0 rounded-md transition-colors hover:bg-accent hover:text-foreground",
                        antiPeekingBlur ? "text-primary" : "text-muted-foreground",
                      )}
                    >
                      {antiPeekingBlur ? (
                        <EyeOff className="h-4 w-4" aria-hidden="true" />
                      ) : (
                        <Eye className="h-4 w-4" aria-hidden="true" />
                      )}
                    </Button>
                  }
                />
                <TooltipContent>
                  {antiPeekingBlur
                    ? `Tắt chống nhìn trộm (${antiPeekingShortcut})`
                    : `Bật chống nhìn trộm (${antiPeekingShortcut})`}
                </TooltipContent>
              </Tooltip>
            </>
          )}
        </div>

        {searchActive && trimmedSearch ? (
          <Tabs value={searchTab} onValueChange={(v) => setSearchTab(v as SidebarSearchTab)}>
            <TabsList
              variant="line"
              className="h-auto w-full justify-start gap-3 border-b border-border p-0"
            >
              <TabsTrigger
                value="all"
                className="flex-none rounded-none px-0.5 py-1.5 text-xs font-medium after:bg-primary group-data-[orientation=horizontal]/tabs:after:bottom-0"
              >
                Tất cả
              </TabsTrigger>
              <TabsTrigger
                value="contacts"
                className="flex-none rounded-none px-0.5 py-1.5 text-xs font-medium after:bg-primary group-data-[orientation=horizontal]/tabs:after:bottom-0"
              >
                Liên hệ
              </TabsTrigger>
              <TabsTrigger
                value="messages"
                className="flex-none rounded-none px-0.5 py-1.5 text-xs font-medium after:bg-primary group-data-[orientation=horizontal]/tabs:after:bottom-0"
              >
                Tin nhắn
              </TabsTrigger>
              <TabsTrigger
                value="files"
                className="flex-none rounded-none px-0.5 py-1.5 text-xs font-medium after:bg-primary group-data-[orientation=horizontal]/tabs:after:bottom-0"
              >
                File
              </TabsTrigger>
            </TabsList>
          </Tabs>
        ) : !searchActive ? (
          <>
            {showInboxTabs ? (
              <Tabs
                value={inboxTab}
                onValueChange={(v) => setInboxTab(v === "other" ? "other" : "priority")}
              >
                <TabsList
                  variant="line"
                  className="grid h-auto w-full grid-cols-2 border-b border-border p-0"
                >
                  <TabsTrigger
                    value="priority"
                    className="rounded-none py-1.5 text-xs font-medium tabular-nums after:bg-primary group-data-[orientation=horizontal]/tabs:after:bottom-0"
                  >
                    {priorityUnread > 0
                      ? `Ưu tiên (${priorityUnread > 99 ? "99+" : priorityUnread})`
                      : "Ưu tiên"}
                  </TabsTrigger>
                  <TabsTrigger
                    value="other"
                    className="rounded-none py-1.5 text-xs font-medium tabular-nums after:bg-primary group-data-[orientation=horizontal]/tabs:after:bottom-0"
                  >
                    {otherUnread > 0 ? `Khác (${otherUnread > 99 ? "99+" : otherUnread})` : "Khác"}
                  </TabsTrigger>
                </TabsList>
              </Tabs>
            ) : null}

            <div className="flex items-center justify-between gap-2">
              <Tabs
                value={
                  unreadOnly
                    ? "unread"
                    : threadFilter === "groups"
                      ? "groups"
                      : threadFilter === "direct" || showHiddenThreads
                        ? ""
                        : "all"
                }
                onValueChange={(v) => {
                  setShowHiddenThreads(false);
                  if (v === "unread") {
                    setUnreadOnly(true);
                    setThreadFilter("all");
                  } else if (v === "groups") {
                    setUnreadOnly(false);
                    setThreadFilter("groups");
                  } else {
                    setUnreadOnly(false);
                    setThreadFilter("all");
                  }
                }}
              >
                <TabsList variant="line" className="h-auto gap-3 p-0">
                  <TabsTrigger
                    value="all"
                    className="flex-none rounded-none px-0.5 py-1.5 text-xs font-medium after:bg-primary group-data-[orientation=horizontal]/tabs:after:bottom-0"
                  >
                    Tất cả
                  </TabsTrigger>
                  <TabsTrigger
                    value="unread"
                    className="flex-none rounded-none px-0.5 py-1.5 text-xs font-medium tabular-nums after:bg-primary group-data-[orientation=horizontal]/tabs:after:bottom-0"
                  >
                    {totalUnread > 0
                      ? `Chưa đọc (${totalUnread > 99 ? "99+" : totalUnread})`
                      : "Chưa đọc"}
                  </TabsTrigger>
                  <TabsTrigger
                    value="groups"
                    className="flex-none rounded-none px-0.5 py-1.5 text-xs font-medium after:bg-primary group-data-[orientation=horizontal]/tabs:after:bottom-0"
                  >
                    Nhóm
                  </TabsTrigger>
                </TabsList>
              </Tabs>

              <div className="flex items-center gap-0.5 pb-0.5">
                <DropdownMenu>
                  <DropdownMenuTrigger
                    render={
                      <Button
                        type="button"
                        variant="ghost"
                        size="icon-xs"
                        aria-label="Phân loại hội thoại"
                        title="Phân loại hội thoại"
                        className={cn(
                          "relative h-7 w-7",
                          threadFilter === "direct" || showHiddenThreads || selectedLabelId !== null
                            ? "text-primary"
                            : "text-muted-foreground hover:bg-accent hover:text-foreground",
                        )}
                      />
                    }
                  >
                    <ListFilter className="h-4 w-4" aria-hidden="true" />
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="start">
                    <DropdownMenuItem
                      onClick={() => {
                        setShowHiddenThreads(false);
                        setUnreadOnly(false);
                        setThreadFilter(threadFilter === "direct" ? "all" : "direct");
                      }}
                    >
                      <span className="flex-1">Tin nhắn cá nhân</span>
                      {threadFilter === "direct" && !showHiddenThreads ? (
                        <Check className="h-3.5 w-3.5 text-primary" aria-hidden="true" />
                      ) : null}
                    </DropdownMenuItem>
                    <DropdownMenuItem
                      onClick={() => {
                        if (showHiddenThreads) {
                          setShowHiddenThreads(false);
                          return;
                        }
                        if (settings?.hidden_chat_pin_configured) {
                          setRevealPinDialogOpen(true);
                        } else {
                          setShowHiddenThreads(true);
                        }
                      }}
                    >
                      <span className="flex-1">
                        {showHiddenThreads ? "Thoát xem hội thoại ẩn" : "Hội thoại đã ẩn"}
                      </span>
                      {showHiddenThreads ? (
                        <Check className="h-3.5 w-3.5 text-primary" aria-hidden="true" />
                      ) : null}
                    </DropdownMenuItem>
                    <DropdownMenuSeparator />
                    <DropdownMenuItem onClick={() => setLabelManagerOpen(true)}>
                      <Tag className="h-4 w-4" aria-hidden="true" /> Quản lý thẻ phân loại…
                    </DropdownMenuItem>
                  </DropdownMenuContent>
                </DropdownMenu>

                <DropdownMenu>
                  <DropdownMenuTrigger
                    render={
                      <Button
                        type="button"
                        variant="ghost"
                        size="icon-xs"
                        aria-label="Tùy chọn khác"
                        title="Tùy chọn khác"
                        className="h-7 w-7 text-muted-foreground hover:bg-accent hover:text-foreground"
                      />
                    }
                  >
                    <MoreHorizontal className="h-4 w-4" aria-hidden="true" />
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="start">
                    <DropdownMenuItem
                      onClick={() => {
                        for (const t of threads) {
                          const unread = threadUnreadCount(t);
                          if (unread > 0 || t.unread.marked_unread) {
                            useChatStore.getState().markThreadRead(t.id);
                            void sendSeen(t.id, t.is_group, resolveNewestSeenMessageId(t));
                          }
                        }
                      }}
                    >
                      <CheckCheck className="h-4 w-4" aria-hidden="true" /> Đánh dấu đã đọc tất cả
                    </DropdownMenuItem>
                  </DropdownMenuContent>
                </DropdownMenu>
              </div>
            </div>

            {conversationLabels.length > 0 ? (
              <div
                onWheel={(e) => {
                  if (Math.abs(e.deltaY) > Math.abs(e.deltaX)) {
                    e.currentTarget.scrollLeft += e.deltaY;
                  }
                }}
                className="flex scrollbar-none items-center gap-1.5 overflow-x-auto overflow-y-hidden pb-2 [&::-webkit-scrollbar]:hidden"
              >
                <Button
                  type="button"
                  variant={selectedLabelId === null ? "secondary" : "ghost"}
                  size="xs"
                  onClick={() => setSelectedLabelId(null)}
                  className="h-6 shrink-0 rounded-full px-2.5 text-[11px]"
                >
                  Tất cả thẻ
                </Button>
                {conversationLabels.map((label) => {
                  const active = selectedLabelId === label.id;
                  return (
                    <Button
                      key={label.id}
                      type="button"
                      variant={active ? "secondary" : "ghost"}
                      size="xs"
                      onClick={() => setSelectedLabelId(active ? null : label.id)}
                      className={cn(
                        "h-6 shrink-0 gap-1.5 rounded-full px-2.5 text-[11px]",
                        active && "border border-border font-semibold",
                      )}
                    >
                      <span
                        className="h-2 w-2 shrink-0 rounded-full"
                        style={{ backgroundColor: label.color || DEFAULT_LABEL_COLOR }}
                      />
                      <span className="max-w-28 truncate">
                        {label.emoji ? `${label.emoji} ${label.text}` : label.text}
                      </span>
                    </Button>
                  );
                })}
              </div>
            ) : null}
          </>
        ) : null}
      </header>

      <div ref={listRef} className="flex-1 overflow-y-auto py-1">
        {searchActive && !searchQuery.trim() ? (
          <div className="flex flex-col px-2 py-1.5">
            <div className="flex items-center justify-between px-2 pb-1.5">
              <span className="text-xs font-semibold text-muted-foreground">Tìm kiếm gần đây</span>
              {recentSearches.length > 0 ? (
                <Button
                  type="button"
                  variant="ghost"
                  size="xs"
                  onClick={() => {
                    clearRecentSearches(searchStorageKey);
                    setRecentSearches([]);
                    syncRecentSearchesToServer([]);
                  }}
                  className="h-6 px-1.5 text-[11px] text-muted-foreground hover:text-foreground"
                >
                  Xóa tất cả
                </Button>
              ) : null}
            </div>
            {recentSearches.length === 0 ? (
              <div className="px-2 py-6 text-center text-xs text-muted-foreground">
                Chưa có tìm kiếm gần đây
              </div>
            ) : (
              <div className="flex flex-col gap-0.5">
                {recentSearches.map((item) => (
                  <div
                    key={item.id}
                    className="group/recent flex items-center gap-1 rounded-md pr-1 hover:bg-muted/60"
                  >
                    <Button
                      type="button"
                      variant="ghost"
                      onClick={() => {
                        setActiveSection("chat");
                        setInChatSearchOpen(false);
                        selectThread(item.id);
                        const next = recordRecentSearch(
                          searchStorageKey,
                          item,
                          (entry) => entry.id,
                        );
                        setRecentSearches(next);
                        syncRecentSearchesToServer(next);
                        closeSearch();
                      }}
                      className="group/thread h-11 min-w-0 flex-1 justify-start gap-3 px-2.5 text-left font-normal hover:bg-transparent"
                    >
                      <span
                        className={cn(
                          "flex min-w-0 flex-1 items-center gap-3",
                          antiPeekingActive && ANTI_PEEKING_THREAD_BLUR_CLASS,
                        )}
                      >
                        <UserAvatar
                          id={item.id}
                          name={item.name}
                          avatarUrl={item.avatar}
                          isGroup={item.is_group}
                          size={34}
                        />
                        <span className="truncate text-sm font-medium text-foreground">
                          {item.name}
                        </span>
                      </span>
                    </Button>
                    <Button
                      type="button"
                      variant="ghost"
                      size="icon-xs"
                      aria-label={`Xóa ${item.name} khỏi tìm kiếm gần đây`}
                      onClick={() => {
                        const next = removeRecentSearch<RecentThreadSearch>(
                          searchStorageKey,
                          item.id,
                          (entry) => entry.id,
                        );
                        setRecentSearches(next);
                        syncRecentSearchesToServer(next);
                      }}
                      className="h-6 w-6 shrink-0 text-muted-foreground opacity-0 group-hover/recent:opacity-100 hover:text-foreground focus-visible:opacity-100"
                    >
                      <X className="h-3.5 w-3.5" aria-hidden="true" />
                    </Button>
                  </div>
                ))}
              </div>
            )}
          </div>
        ) : null}

        {searchActive && isPhoneSearchQuery ? (
          <div className="mb-1 border-b border-border px-2 pb-2">
            <div className="px-2 py-1 text-xs font-semibold text-muted-foreground">
              Tìm theo số điện thoại
            </div>
            {phoneLookupLoading ? (
              <div className="flex items-center gap-2 px-2 py-2.5 text-xs text-muted-foreground">
                <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
                <span>Đang tra cứu tài khoản…</span>
              </div>
            ) : phoneLookupError ? (
              <div className="px-2 py-2 text-xs text-muted-foreground">{phoneLookupError}</div>
            ) : phoneLookupResult ? (
              <Button
                type="button"
                variant="ghost"
                onClick={() =>
                  setProfileModalUser({
                    userId: phoneLookupResult.user_id,
                    name: phoneLookupResult.display_name || phoneLookupResult.zalo_name,
                    avatar: phoneLookupResult.avatar,
                  })
                }
                className="group/thread flex h-auto w-full items-center justify-between gap-2.5 rounded-md px-2.5 py-2 text-left font-normal"
              >
                <span
                  className={cn(
                    "flex min-w-0 items-center gap-2.5",
                    antiPeekingActive && ANTI_PEEKING_THREAD_BLUR_CLASS,
                  )}
                >
                  <UserAvatar
                    id={phoneLookupResult.user_id}
                    name={phoneLookupResult.display_name || phoneLookupResult.zalo_name}
                    avatarUrl={phoneLookupResult.avatar}
                    size={36}
                  />
                  <span className="flex min-w-0 flex-col">
                    <span className="truncate text-sm font-medium text-foreground">
                      {phoneLookupResult.display_name || phoneLookupResult.zalo_name}
                    </span>
                    <span className="truncate text-xs text-muted-foreground tabular-nums">
                      {phoneLookupResult.phone || trimmedSearch}
                    </span>
                  </span>
                </span>
                <ChevronRight
                  className="h-4 w-4 shrink-0 text-muted-foreground"
                  aria-hidden="true"
                />
              </Button>
            ) : null}
          </div>
        ) : null}

        {searchActive && trimmedSearch ? (
          <div className="flex flex-col gap-3 px-2 py-2">
            {(searchTab === "all" || searchTab === "contacts") &&
            searchResults.contacts.length > 0 ? (
              <div className="flex flex-col gap-0.5">
                <div className="px-2 pb-1 text-xs font-semibold text-muted-foreground">
                  Liên hệ ({searchResults.contacts.length})
                </div>
                {(searchTab === "all"
                  ? searchResults.contacts.slice(0, 5)
                  : searchResults.contacts
                ).map(({ thread: t, matchedMemberName }) => (
                  <Button
                    key={t.id}
                    type="button"
                    variant="ghost"
                    onClick={() => {
                      setActiveSection("chat");
                      setInChatSearchOpen(false);
                      selectThread(t.id);
                      const next = recordRecentSearch<RecentThreadSearch>(
                        searchStorageKey,
                        { id: t.id, name: t.name, avatar: t.avatar ?? "", is_group: t.is_group },
                        (entry) => entry.id,
                      );
                      setRecentSearches(next);
                      syncRecentSearchesToServer(next);
                      closeSearch();
                    }}
                    className="group/thread flex h-auto items-center justify-start gap-2.5 px-2.5 py-2 text-left font-normal"
                  >
                    <span
                      className={cn(
                        "flex min-w-0 flex-1 items-center gap-2.5",
                        antiPeekingActive && ANTI_PEEKING_THREAD_BLUR_CLASS,
                      )}
                    >
                      <UserAvatar
                        id={t.id}
                        name={t.name}
                        avatarUrl={t.avatar}
                        isGroup={t.is_group}
                        size={34}
                      />
                      <span className="flex min-w-0 flex-1 flex-col">
                        <span className="truncate text-sm font-medium text-foreground">
                          <HighlightedText text={t.name || t.id} query={trimmedSearch} />
                        </span>
                        {matchedMemberName ? (
                          <span className="truncate text-xs text-muted-foreground">
                            Thành viên:{" "}
                            <HighlightedText text={matchedMemberName} query={trimmedSearch} />
                          </span>
                        ) : null}
                      </span>
                    </span>
                  </Button>
                ))}
                {searchTab === "all" && searchResults.contacts.length > 5 ? (
                  <Button
                    type="button"
                    variant="secondary"
                    size="xs"
                    onClick={() => setSearchTab("contacts")}
                    className="mx-2 mt-1 h-7 text-xs"
                  >
                    Xem tất cả liên hệ
                  </Button>
                ) : null}
              </div>
            ) : null}

            {(searchTab === "all" || searchTab === "messages") &&
            searchResults.messages.length > 0 ? (
              <div className="flex flex-col gap-0.5 border-t border-border pt-2">
                <div className="px-2 pb-1 text-xs font-semibold text-muted-foreground">
                  Tin nhắn ({searchResults.messages.length})
                </div>
                {(searchTab === "all"
                  ? searchResults.messages.slice(0, 5)
                  : searchResults.messages.slice(0, 50)
                ).map(({ thread: t, msg: m, msgKey }) => (
                  <Button
                    key={`${t.id}_${msgKey}`}
                    type="button"
                    variant="ghost"
                    onClick={() => {
                      setActiveSection("chat");
                      setInChatSearchOpen(false);
                      selectThread(t.id);
                      setQuoteHighlightId(msgKey);
                      closeSearch();
                    }}
                    className="group/thread flex h-auto items-center justify-start gap-2.5 px-2.5 py-2 text-left font-normal"
                  >
                    <span
                      className={cn(
                        "flex min-w-0 flex-1 items-center gap-2.5",
                        antiPeekingActive && ANTI_PEEKING_THREAD_BLUR_CLASS,
                      )}
                    >
                      <UserAvatar
                        id={t.id}
                        name={t.name}
                        avatarUrl={t.avatar}
                        isGroup={t.is_group}
                        size={34}
                      />
                      <span className="flex min-w-0 flex-1 flex-col">
                        <span className="flex items-center justify-between gap-2">
                          <span className="truncate text-xs font-semibold text-foreground">
                            {t.name || t.id}
                          </span>
                          <span className="shrink-0 text-[11px] text-muted-foreground tabular-nums">
                            {m.time}
                          </span>
                        </span>
                        <span className="truncate text-xs text-muted-foreground">
                          <HighlightedText
                            text={buildSearchSnippet(cleanSidebarPreview(m.text), trimmedSearch)}
                            query={trimmedSearch}
                          />
                        </span>
                      </span>
                    </span>
                  </Button>
                ))}
                {searchTab === "all" && searchResults.messages.length > 5 ? (
                  <Button
                    type="button"
                    variant="secondary"
                    size="xs"
                    onClick={() => setSearchTab("messages")}
                    className="mx-2 mt-1 h-7 text-xs"
                  >
                    Xem tất cả tin nhắn
                  </Button>
                ) : null}
              </div>
            ) : null}

            {(searchTab === "all" || searchTab === "files") && searchResults.files.length > 0 ? (
              <div className="flex flex-col gap-0.5 border-t border-border pt-2">
                <div className="px-2 pb-1 text-xs font-semibold text-muted-foreground">
                  File ({searchResults.files.length})
                </div>
                {(searchTab === "all"
                  ? searchResults.files.slice(0, 5)
                  : searchResults.files.slice(0, 50)
                ).map(({ thread: t, msg: m, msgKey }) => (
                  <Button
                    key={`file_${t.id}_${msgKey}`}
                    type="button"
                    variant="ghost"
                    onClick={() => {
                      setActiveSection("chat");
                      setInChatSearchOpen(false);
                      selectThread(t.id);
                      setQuoteHighlightId(msgKey);
                      closeSearch();
                    }}
                    className="group/thread flex h-auto items-center justify-start gap-2.5 px-2.5 py-2 text-left font-normal"
                  >
                    <span
                      className={cn(
                        "flex min-w-0 flex-1 items-center gap-2.5",
                        antiPeekingActive && ANTI_PEEKING_THREAD_BLUR_CLASS,
                      )}
                    >
                      <span className="flex h-8 w-8 shrink-0 items-center justify-center rounded-md bg-muted text-muted-foreground">
                        <FileText className="h-4 w-4" aria-hidden="true" />
                      </span>
                      <span className="flex min-w-0 flex-1 flex-col">
                        <span className="truncate text-xs font-medium text-foreground">
                          <HighlightedText
                            text={m.link_title || cleanSidebarPreview(m.text)}
                            query={trimmedSearch}
                          />
                        </span>
                        <span className="truncate text-[11px] text-muted-foreground">
                          {t.name || t.id} · {m.time}
                        </span>
                      </span>
                    </span>
                  </Button>
                ))}
                {searchTab === "all" && searchResults.files.length > 5 ? (
                  <Button
                    type="button"
                    variant="secondary"
                    size="xs"
                    onClick={() => setSearchTab("files")}
                    className="mx-2 mt-1 h-7 text-xs"
                  >
                    Xem tất cả file
                  </Button>
                ) : null}
              </div>
            ) : null}

            {!isPhoneSearchQuery &&
            ((searchTab === "all" &&
              searchResults.contacts.length === 0 &&
              searchResults.messages.length === 0 &&
              searchResults.files.length === 0) ||
              (searchTab === "contacts" && searchResults.contacts.length === 0) ||
              (searchTab === "messages" && searchResults.messages.length === 0) ||
              (searchTab === "files" && searchResults.files.length === 0)) ? (
              <div className="px-2 py-8 text-center text-xs text-muted-foreground">
                Không tìm thấy kết quả phù hợp
              </div>
            ) : null}
          </div>
        ) : !(searchActive && !searchQuery.trim()) && visibleThreads.length === 0 ? (
          isPhoneSearchQuery ? null : (
            <div className="flex flex-col items-center gap-2 p-6 text-center text-sm text-muted-foreground">
              <span>
                {threads.length === 0
                  ? isSyncing
                    ? "Đang đồng bộ danh sách hội thoại…"
                    : "Chưa có hội thoại nào"
                  : "Không có hội thoại phù hợp"}
              </span>
              {threads.length > 0 &&
              (searchQuery.trim() ||
                unreadOnly ||
                selectedLabelId !== null ||
                threadFilter !== "all") ? (
                <Button
                  type="button"
                  variant="outline"
                  size="xs"
                  onClick={() => {
                    setSearchQuery("");
                    setUnreadOnly(false);
                    setSelectedLabelId(null);
                    setThreadFilter("all");
                  }}
                >
                  Xóa bộ lọc
                </Button>
              ) : null}
            </div>
          )
        ) : !(searchActive && !searchQuery.trim()) ? (
          <div style={{ height: virtualizer.getTotalSize() }} className="relative w-full">
            {virtualizer.getVirtualItems().map((vRow) => {
              const t = visibleThreads.at(vRow.index);
              if (!t) return null;
              const selected = t.id === selectedThreadId;
              const muted = settings ? isThreadMuted(t, settings) : false;
              const pinned = isThreadPinned(t, settings);
              const unread = threadUnreadCount(t);
              const hasDot = unread > 0 || t.unread.marked_unread;
              const draft = draftsByThread[t.id];
              const showDraft = hasVisibleDraftIndicator(draft);
              const showOnlineStatus = settings?.show_online_status ?? true;
              const isOnline =
                !t.is_group &&
                !isCloudThread(t) &&
                showOnlineStatus &&
                Boolean(userOnlineMap[t.id]?.[0]);
              const threadLabel = threadLabelMap.get(t.id) ?? null;

              return (
                <ContextMenu key={t.id}>
                  <ContextMenuTrigger
                    render={
                      <Button
                        type="button"
                        variant="ghost"
                        aria-current={selected ? "true" : undefined}
                        style={{
                          height: vRow.size,
                          transform: `translateY(${vRow.start}px)`,
                        }}
                        onClick={() => {
                          setActiveSection("chat");
                          setInChatSearchOpen(false);
                          const hadUnread = threadUnreadCount(t) > 0 || t.unread.marked_unread;
                          selectThread(t.id);
                          if (searchQuery.trim()) {
                            const next = recordRecentSearch<RecentThreadSearch>(
                              searchStorageKey,
                              {
                                id: t.id,
                                name: t.name,
                                avatar: t.avatar ?? "",
                                is_group: t.is_group,
                              },
                              (entry) => entry.id,
                            );
                            setRecentSearches(next);
                            syncRecentSearchesToServer(next);
                            closeSearch();
                          }
                          const last = t.messages.at(-1);
                          const newestNumeric = resolveNewestSeenMessageId(t);
                          if (hadUnread || (last && !last.is_outgoing && newestNumeric)) {
                            void sendSeen(t.id, t.is_group, newestNumeric);
                          }
                        }}
                        className={cn(
                          "group/thread absolute inset-x-2 top-0 flex w-[calc(100%-1rem)] cursor-pointer items-center justify-start gap-3 rounded-md px-2.5 text-left font-normal transition-colors select-none",
                          selected
                            ? "bg-muted text-foreground hover:bg-muted"
                            : "hover:bg-muted/60",
                        )}
                      />
                    }
                  >
                    <span
                      className={cn(
                        "relative inline-flex shrink-0",
                        antiPeekingActive && ANTI_PEEKING_THREAD_BLUR_CLASS,
                      )}
                    >
                      <UserAvatar
                        id={t.id}
                        name={t.name}
                        avatarUrl={t.avatar}
                        isGroup={t.is_group}
                        memberCount={t.is_group ? threadMemberCount(t) : undefined}
                        size={36}
                      />
                      {isOnline ? (
                        <span className="absolute right-0 bottom-0 h-2.5 w-2.5 rounded-full bg-online ring-2 ring-sidebar" />
                      ) : null}
                    </span>
                    <span
                      className={cn(
                        "flex min-w-0 flex-1 flex-col",
                        antiPeekingActive && ANTI_PEEKING_THREAD_BLUR_CLASS,
                      )}
                    >
                      <span className="flex items-center justify-between gap-2">
                        <span
                          className={cn(
                            "truncate text-sm text-foreground",
                            selected || hasDot ? "font-semibold" : "font-medium",
                          )}
                        >
                          {t.name || t.id}
                        </span>
                        <span className="shrink-0 text-[11px] text-muted-foreground tabular-nums">
                          {t.time}
                        </span>
                      </span>
                      <span className="flex items-center justify-between gap-2">
                        {showTypingIndicator && (typingByThread[t.id]?.length ?? 0) > 0 ? (
                          <span className="truncate text-xs font-medium text-primary italic">
                            Đang soạn tin...
                          </span>
                        ) : (
                          <span
                            className={cn(
                              "truncate text-xs",
                              hasDot ? "font-medium text-foreground" : "text-muted-foreground",
                            )}
                          >
                            {showDraft && draft ? (
                              <>
                                <span className="font-medium text-destructive">[Nháp]</span>{" "}
                                {draft.text.trim()}
                              </>
                            ) : (
                              (() => {
                                const cleaned = cleanSidebarPreview(t.preview);
                                return t.presentation.last_outgoing &&
                                  !cleaned.startsWith("Bạn:") &&
                                  !cleaned.startsWith("You:")
                                  ? `Bạn: ${cleaned || "Hình ảnh"}`
                                  : t.is_group &&
                                      t.presentation.last_sender &&
                                      !cleaned.includes(":")
                                    ? `${t.presentation.last_sender}: ${cleaned}`
                                    : cleaned || "Chưa có tin nhắn";
                              })()
                            )}
                          </span>
                        )}
                        <span className="inline-flex shrink-0 items-center gap-1">
                          {threadLabel ? (
                            <span
                              className="inline-flex max-w-20 items-center gap-1 rounded px-1.5 py-0.5 text-[10px] leading-none font-medium"
                              style={{
                                backgroundColor: threadLabel.color || DEFAULT_LABEL_COLOR,
                                color: getLabelBadgeForeground(
                                  threadLabel.color || DEFAULT_LABEL_COLOR,
                                ),
                              }}
                              title={threadLabel.text}
                            >
                              <span className="truncate">{threadLabel.text}</span>
                            </span>
                          ) : null}
                          {pinned ? (
                            <Pin className="h-3 w-3 text-muted-foreground" aria-hidden="true" />
                          ) : null}
                          {muted ? (
                            <BellOff className="h-3 w-3 text-muted-foreground" aria-hidden="true" />
                          ) : null}
                          {unread > 0 ? (
                            <Badge
                              className={cn(
                                "h-4 min-w-4 border-transparent px-1 text-[10px] leading-none font-semibold tabular-nums",
                                muted
                                  ? "bg-muted text-muted-foreground"
                                  : "bg-destructive text-destructive-foreground",
                              )}
                            >
                              {unread > 99 ? "99+" : unread}
                            </Badge>
                          ) : t.unread.marked_unread ? (
                            <span className="h-2 w-2 rounded-full bg-destructive">
                              <span className="sr-only">Chưa đọc</span>
                            </span>
                          ) : null}
                        </span>
                      </span>
                    </span>
                  </ContextMenuTrigger>

                  <ContextMenuContent>
                    <ContextMenuItem onClick={() => togglePin(t)}>
                      {pinned ? (
                        <>
                          <PinOff className="h-4 w-4" /> Bỏ ghim hội thoại
                        </>
                      ) : (
                        <>
                          <Pin className="h-4 w-4" /> Ghim hội thoại
                        </>
                      )}
                    </ContextMenuItem>
                    <ContextMenuItem
                      onClick={() => {
                        const markUnread = !t.unread.marked_unread;
                        void markThreadUnread(t.id, t.is_group, markUnread);
                      }}
                    >
                      {t.unread.marked_unread ? (
                        <>
                          <MailOpen className="h-4 w-4" /> Đánh dấu đã đọc
                        </>
                      ) : (
                        <>
                          <MailCheck className="h-4 w-4" /> Đánh dấu chưa đọc
                        </>
                      )}
                    </ContextMenuItem>
                    {muted ? (
                      <ContextMenuItem onClick={() => toggleMute(t, -1, false)}>
                        <BellOff className="h-4 w-4" aria-hidden="true" /> Bật lại thông báo
                      </ContextMenuItem>
                    ) : (
                      <ContextMenuSub>
                        <ContextMenuSubTrigger>
                          <BellOff className="h-4 w-4" aria-hidden="true" /> Tắt thông báo
                        </ContextMenuSubTrigger>
                        <ContextMenuSubContent>
                          {MUTE_DURATION_PRESETS.map((opt) => (
                            <ContextMenuItem
                              key={opt.id}
                              onClick={() => toggleMute(t, resolveMuteDurationSec(opt.id), true)}
                            >
                              {opt.label}
                            </ContextMenuItem>
                          ))}
                        </ContextMenuSubContent>
                      </ContextMenuSub>
                    )}
                    <ContextMenuSub>
                      <ContextMenuSubTrigger>
                        <Tag className="h-4 w-4" aria-hidden="true" /> Phân loại
                      </ContextMenuSubTrigger>
                      <ContextMenuSubContent>
                        {conversationLabels.map((label) => {
                          const assigned = threadLabel?.id === label.id;
                          return (
                            <ContextMenuItem
                              key={label.id}
                              onClick={() => {
                                void setThreadLabel(
                                  t.id,
                                  t.is_group,
                                  assigned ? null : label.id,
                                ).catch((err) =>
                                  showToast(`Không thể gắn thẻ: ${formatIpcError(err)}`),
                                );
                              }}
                            >
                              <span
                                className="h-2.5 w-2.5 shrink-0 rounded-full"
                                style={{ backgroundColor: label.color || DEFAULT_LABEL_COLOR }}
                              />
                              <span className="flex-1 truncate">
                                {label.emoji ? `${label.emoji} ${label.text}` : label.text}
                              </span>
                              {assigned ? (
                                <Check className="h-3.5 w-3.5 text-primary" aria-hidden="true" />
                              ) : null}
                            </ContextMenuItem>
                          );
                        })}
                        {threadLabel ? (
                          <>
                            <ContextMenuSeparator />
                            <ContextMenuItem
                              onClick={() => {
                                void setThreadLabel(t.id, t.is_group, null).catch((err) =>
                                  showToast(`Không thể bỏ thẻ: ${formatIpcError(err)}`),
                                );
                              }}
                            >
                              Bỏ phân loại
                            </ContextMenuItem>
                          </>
                        ) : null}
                        {conversationLabels.length > 0 ? <ContextMenuSeparator /> : null}
                        <ContextMenuItem onClick={() => setLabelManagerOpen(true)}>
                          Quản lý thẻ phân loại…
                        </ContextMenuItem>
                      </ContextMenuSubContent>
                    </ContextMenuSub>
                    {!isThreadHidden(t, settings) && settings?.archived_chat_status ? (
                      <ContextMenuItem
                        onClick={() => {
                          void toggleArchiveThread(t.id, t.is_group);
                        }}
                      >
                        {isThreadArchived(t, settings) ? (
                          <>
                            <ArchiveRestore className="h-4 w-4" aria-hidden="true" /> Chuyển sang Ưu
                            tiên
                          </>
                        ) : (
                          <>
                            <Archive className="h-4 w-4" aria-hidden="true" /> Chuyển sang Khác
                          </>
                        )}
                      </ContextMenuItem>
                    ) : null}
                    <ContextMenuItem onClick={() => toggleHide(t)}>
                      {isThreadHidden(t, settings) ? (
                        <>
                          <Eye className="h-4 w-4" /> Bỏ ẩn trò chuyện
                        </>
                      ) : (
                        <>
                          <EyeOff className="h-4 w-4" /> Ẩn trò chuyện
                        </>
                      )}
                    </ContextMenuItem>
                    <ContextMenuSeparator />
                    <ContextMenuItem
                      variant="destructive"
                      onClick={() => setPendingDeleteThread(t)}
                    >
                      <Trash2 className="h-4 w-4" aria-hidden="true" /> Xóa hội thoại
                    </ContextMenuItem>
                  </ContextMenuContent>
                </ContextMenu>
              );
            })}
          </div>
        ) : null}
      </div>
      <AlertDialog
        open={pendingDeleteThread !== null}
        onOpenChange={(open) => {
          if (!open) setPendingDeleteThread(null);
        }}
      >
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Xóa hội thoại?</AlertDialogTitle>
            <AlertDialogDescription>
              Bạn có chắc muốn xóa cuộc trò chuyện với{" "}
              <span className="font-medium text-foreground">
                {pendingDeleteThread?.name || pendingDeleteThread?.id}
              </span>
              ? Hành động này không thể hoàn tác.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Hủy</AlertDialogCancel>
            <AlertDialogAction
              variant="destructive"
              onClick={() => {
                if (!pendingDeleteThread) return;
                const target = pendingDeleteThread;
                setPendingDeleteThread(null);
                void deleteThreadWithFeedback(
                  target.id,
                  target.is_group,
                  resolveLastValidClientMessageId(target),
                );
              }}
            >
              Xóa hội thoại
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
      <CreateGroupDialog open={createGroupOpen} onOpenChange={setCreateGroupOpen} />
      <LabelManagerDialog
        open={labelManagerOpen}
        onOpenChange={setLabelManagerOpen}
        labels={conversationLabels}
      />
      <HiddenChatPinDialog
        mode={pinDialogMode}
        onOpenChange={(open) => {
          if (!open) {
            setPinDialogThread(null);
            setRevealPinDialogOpen(false);
          }
        }}
        onSuccess={(completedMode) => {
          if (completedMode === "verify_reveal") {
            setRevealPinDialogOpen(false);
            setShowHiddenThreads(true);
            return;
          }
          const target = pinDialogThread;
          setPinDialogThread(null);
          if (target) {
            void hideThread(target.id, target.is_group);
          }
        }}
      />
    </section>
  );
}
