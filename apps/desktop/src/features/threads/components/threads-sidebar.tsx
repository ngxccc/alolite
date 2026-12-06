import {
  MUTE_DURATION_PRESETS,
  computeMuteUntilSec,
  resolveMuteDurationSec,
} from "@/features/threads/utils/mute-presets";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  Archive,
  ArchiveRestore,
  BellOff,
  Check,
  CheckCheck,
  ChevronDown,
  Eye,
  EyeOff,
  MailCheck,
  MailOpen,
  MoreHorizontal,
  Pin,
  PinOff,
  Search,
  Tag,
  Trash2,
  UserPlus,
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
import { cn } from "cn";
import {
  useAuthStore,
  useChatStore,
  useContactsStore,
  useSettingsStore,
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

const ESTIMATE_THREAD_ROW_SIZE = () => 58;

export function ThreadsSidebar() {
  const currentUin = useAuthStore((s) => s.uin);
  const threads = useChatStore((s) => s.threads);
  const selectedThreadId = useChatStore((s) => s.selectedThreadId);
  const threadFilter = useChatStore((s) => s.threadFilter);
  const inboxTab = useChatStore((s) => s.inboxTab);
  const setInboxTab = useChatStore((s) => s.setInboxTab);
  const searchQuery = useChatStore((s) => s.searchQuery);
  const conversationLabels = useChatStore((s) => s.conversationLabels);
  const selectedLabelId = useChatStore((s) => s.selectedLabelId);
  const setSelectedLabelId = useChatStore((s) => s.setSelectedLabelId);
  const settings = useSettingsStore((s) => s.settings);
  const selectThread = useChatStore((s) => s.selectThread);
  const setThreadFilter = useChatStore((s) => s.setThreadFilter);
  const setSearchQuery = useChatStore((s) => s.setSearchQuery);
  const togglePinThread = useSettingsStore((s) => s.togglePinThread);
  const toggleArchiveThread = useSettingsStore((s) => s.toggleArchiveThread);
  const muteThread = useSettingsStore((s) => s.muteThread);
  const hideThread = useSettingsStore((s) => s.hideThread);
  const unhideThread = useSettingsStore((s) => s.unhideThread);
  const setPhoneLookupOpen = useUIStore((s) => s.setPhoneLookupOpen);
  const setActiveSection = useUIStore((s) => s.setActiveSection);
  const setInChatSearchOpen = useUIStore((s) => s.setInChatSearchOpen);
  const threadsSidebarOpen = useUIStore((s) => s.threadsSidebarOpen);
  const showToast = useUIStore((s) => s.showToast);
  const setPhoneLookupLoading = useContactsStore((s) => s.setPhoneLookupLoading);
  const setPhoneLookupError = useContactsStore((s) => s.setPhoneLookupError);
  const userOnlineMap = useContactsStore((s) => s.userOnlineMap);

  const listRef = useRef<HTMLDivElement>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const [unreadOnly, setUnreadOnly] = useState(false);
  const [searchActive, setSearchActive] = useState(false);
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
        console.debug("[recent_search] update failed:", err);
      });
  }, []);

  useEffect(() => {
    if (!searchActive) return;
    let cancelled = false;
    void fetchRecentSearches(recentSearchVersionRef.current)
      .then((res) => {
        if (cancelled) return;
        recentSearchVersionRef.current = res.version;
        if (res.items.length === 0) return;
        const threadById = new Map(useChatStore.getState().threads.map((t) => [t.id, t]));
        const cachedById = new Map(
          loadRecentSearches<RecentThreadSearch>(searchStorageKey).map((item) => [item.id, item]),
        );
        const merged: RecentThreadSearch[] = res.items.slice(0, 10).map((entry) => {
          const live = threadById.get(entry.thread_id);
          const cached = cachedById.get(entry.thread_id);
          return {
            id: entry.thread_id,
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
        console.debug("[recent_search] list failed:", err);
      });
    return () => {
      cancelled = true;
    };
  }, [searchActive, searchStorageKey]);

  const closeSearch = useCallback(() => {
    setSearchQuery("");
    setSearchActive(false);
    searchInputRef.current?.blur();
  }, [setSearchQuery]);

  const isMac =
    typeof navigator !== "undefined" && /Mac|iPod|iPhone|iPad/i.test(navigator.platform);
  const shortcutLabel = isMac ? "⌘K" : "Ctrl+K";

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
    const digits = searchQuery.replace(/\D/g, "");
    if (digits.length >= 8) {
      setPhoneLookupOpen(true);
      setPhoneLookupError(null);
      setPhoneLookupLoading(true);
      void lookupPhone(searchQuery.trim()).catch((err) => {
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
      <header className="flex shrink-0 flex-col gap-2 border-b border-border px-3 pt-3 pb-0">
        <div className={cn("flex items-center gap-1.5", searchActive && "pb-3")}>
          {/* hygiene-allow: focus-delegate */}
          <div
            onClick={() => {
              setSearchActive(true);
              searchInputRef.current?.focus();
            }}
            className="flex h-8.5 min-w-0 flex-1 cursor-text items-center gap-2 rounded-md border border-input bg-background px-2.5 focus-within:ring-1 focus-within:ring-ring"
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
              placeholder="Tìm kiếm"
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
            ) : !searchActive ? (
              <kbd className="shrink-0 rounded border border-border bg-muted px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground">
                {shortcutLabel}
              </kbd>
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
            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    aria-label="Thêm bạn"
                    onClick={() => setPhoneLookupOpen(true)}
                    className="h-8 w-8 shrink-0 text-muted-foreground hover:bg-accent hover:text-foreground"
                  >
                    <UserPlus className="h-4.5 w-4.5" aria-hidden="true" />
                  </Button>
                }
              />
              <TooltipContent>Thêm bạn</TooltipContent>
            </Tooltip>
          )}
        </div>

        {!searchActive ? (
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
                value={unreadOnly ? "unread" : "all"}
                onValueChange={(v) => setUnreadOnly(v === "unread")}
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
                </TabsList>
              </Tabs>

              <div className="flex items-center gap-0.5 pb-0.5">
                <DropdownMenu>
                  <DropdownMenuTrigger
                    render={
                      <Button
                        type="button"
                        variant="ghost"
                        size="xs"
                        aria-label="Phân loại hội thoại"
                        className={cn(
                          "h-7 gap-1 px-2 text-xs font-medium",
                          threadFilter !== "all" || showHiddenThreads || selectedLabelId !== null
                            ? "text-primary"
                            : "text-muted-foreground hover:text-foreground",
                        )}
                      />
                    }
                  >
                    <span>
                      {threadFilter === "direct"
                        ? "Cá nhân"
                        : threadFilter === "groups"
                          ? "Nhóm"
                          : showHiddenThreads
                            ? "Đã ẩn"
                            : "Phân loại"}
                    </span>
                    <ChevronDown className="h-3.5 w-3.5" aria-hidden="true" />
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="start">
                    <DropdownMenuItem
                      onClick={() => {
                        setShowHiddenThreads(false);
                        setThreadFilter("all");
                      }}
                    >
                      Tất cả phân loại
                    </DropdownMenuItem>
                    <DropdownMenuItem
                      onClick={() => {
                        setShowHiddenThreads(false);
                        setThreadFilter("direct");
                      }}
                    >
                      Tin nhắn cá nhân
                    </DropdownMenuItem>
                    <DropdownMenuItem
                      onClick={() => {
                        setShowHiddenThreads(false);
                        setThreadFilter("groups");
                      }}
                    >
                      Tin nhắn nhóm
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
                      {showHiddenThreads ? "Thoát xem hội thoại ẩn" : "Hội thoại đã ẩn"}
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
              <div className="flex items-center gap-1.5 overflow-x-auto pb-2">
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
                      className="h-11 min-w-0 flex-1 justify-start gap-3 px-2.5 text-left font-normal hover:bg-transparent"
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
        ) : visibleThreads.length === 0 ? (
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
        ) : (
          <div style={{ height: virtualizer.getTotalSize() }} className="relative w-full">
            {virtualizer.getVirtualItems().map((vRow) => {
              const t = visibleThreads.at(vRow.index);
              if (!t) return null;
              const selected = t.id === selectedThreadId;
              const muted = settings ? isThreadMuted(t, settings) : false;
              const pinned = isThreadPinned(t, settings);
              const unread = threadUnreadCount(t);
              const hasDot = unread > 0 || t.unread.marked_unread;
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
                          "absolute inset-x-2 top-0 flex w-[calc(100%-1rem)] cursor-pointer items-center justify-start gap-3 rounded-md px-2.5 text-left font-normal transition-colors select-none",
                          selected
                            ? "bg-muted text-foreground hover:bg-muted"
                            : "hover:bg-muted/60",
                        )}
                      />
                    }
                  >
                    <span className="relative inline-flex shrink-0">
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
                    <span className="flex min-w-0 flex-1 flex-col">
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
                        <span
                          className={cn(
                            "truncate text-xs",
                            hasDot ? "font-medium text-foreground" : "text-muted-foreground",
                          )}
                        >
                          {t.presentation.last_outgoing &&
                          !t.preview.startsWith("Bạn:") &&
                          !t.preview.startsWith("You:")
                            ? `Bạn: ${t.preview || "Hình ảnh"}`
                            : t.is_group && t.presentation.last_sender && !t.preview.includes(":")
                              ? `${t.presentation.last_sender}: ${t.preview}`
                              : t.preview || "Chưa có tin nhắn"}
                        </span>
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
                            <Badge className="h-4 min-w-4 border-transparent bg-destructive px-1 text-[10px] leading-none font-semibold text-destructive-foreground tabular-nums">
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
        )}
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
