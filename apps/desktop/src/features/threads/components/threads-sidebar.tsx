import { computeMuteUntilSec } from "@/features/threads/utils/mute-presets";
import { useCallback, useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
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
import { Button } from "@/shared/ui/button";
import { HiddenChatPinDialog } from "@/shared/ui/hidden-chat-pin-dialog";
import { deleteThreadWithFeedback, sendSeen } from "@/shared/commands";
import type { RecentThreadSearch } from "@/shared/lib/recent-searches";
import { formatAntiPeekingShortcut } from "@/shared/domain/anti-peeking";
import {
  buildThreadLabelMap,
  countUnreadByInboxTab,
  filterVisibleThreads,
  isThreadHidden,
  resolveLabelThreadIds,
  resolveLastValidClientMessageId,
  resolveNewestSeenMessageId,
  sortThreads,
  threadUnreadCount,
} from "@/shared/domain/threads";
import {
  selectAntiPeekingActive,
  useChatStore,
  useContactsStore,
  useSettingsStore,
  useUIStore,
} from "@/stores";
import { CreateGroupDialog } from "./create-group-dialog";
import { LabelManagerDialog } from "./label-manager-dialog";
import { SidebarHeader } from "./threads-sidebar/sidebar-header";
import { SidebarSearchResultsView } from "./threads-sidebar/sidebar-search-results";
import { ThreadListRow } from "./threads-sidebar/thread-list-row";
import { useSidebarSearch } from "./threads-sidebar/use-sidebar-search";

const ESTIMATE_THREAD_ROW_SIZE = () => 58;

export function ThreadsSidebar() {
  const threads = useChatStore((s) => s.threads);
  const draftsByThread = useChatStore((s) => s.draftsByThread);
  const selectedThreadId = useChatStore((s) => s.selectedThreadId);
  const typingByThread = useChatStore((s) => s.typingByThread);
  const showTypingIndicator = useSettingsStore((s) => s.settings?.show_typing_indicator ?? true);
  const threadFilter = useChatStore((s) => s.threadFilter);
  const inboxTab = useChatStore((s) => s.inboxTab);
  const setInboxTab = useChatStore((s) => s.setInboxTab);
  const conversationLabels = useChatStore((s) => s.conversationLabels);
  const selectedLabelId = useChatStore((s) => s.selectedLabelId);
  const setSelectedLabelId = useChatStore((s) => s.setSelectedLabelId);
  const settings = useSettingsStore((s) => s.settings);
  const selectThread = useChatStore((s) => s.selectThread);
  const setQuoteHighlightId = useChatStore((s) => s.setQuoteHighlightId);
  const setThreadFilter = useChatStore((s) => s.setThreadFilter);
  const togglePinThread = useSettingsStore((s) => s.togglePinThread);
  const toggleArchiveThread = useSettingsStore((s) => s.toggleArchiveThread);
  const muteThread = useSettingsStore((s) => s.muteThread);
  const hideThread = useSettingsStore((s) => s.hideThread);
  const unhideThread = useSettingsStore((s) => s.unhideThread);
  const setProfileModalUser = useUIStore((s) => s.setProfileModalUser);
  const antiPeekingBlur = useUIStore((s) => s.antiPeekingBlur);
  const toggleAntiPeekingBlur = useUIStore((s) => s.toggleAntiPeekingBlur);
  const antiPeekingActive = useUIStore(selectAntiPeekingActive);
  const setActiveSection = useUIStore((s) => s.setActiveSection);
  const setInChatSearchOpen = useUIStore((s) => s.setInChatSearchOpen);
  const threadsSidebarOpen = useUIStore((s) => s.threadsSidebarOpen);
  const showToast = useUIStore((s) => s.showToast);
  const userOnlineMap = useContactsStore((s) => s.userOnlineMap);
  const isSyncing = useChatStore((s) => s.isSyncing);

  const listRef = useRef<HTMLDivElement>(null);
  const [createGroupOpen, setCreateGroupOpen] = useState(false);
  const [unreadOnly, setUnreadOnly] = useState(false);
  const [showHiddenThreads, setShowHiddenThreads] = useState(false);
  const [revealPinDialogOpen, setRevealPinDialogOpen] = useState(false);
  const [pinDialogThread, setPinDialogThread] = useState<Thread | null>(null);
  const [labelManagerOpen, setLabelManagerOpen] = useState(false);
  const [pendingDeleteThread, setPendingDeleteThread] = useState<Thread | null>(null);

  const search = useSidebarSearch(threads);

  const isMac =
    typeof navigator !== "undefined" && /Mac|iPod|iPhone|iPad/i.test(navigator.platform);
  const shortcutLabel = isMac ? "⌘K" : "Ctrl+K";
  const antiPeekingShortcut = formatAntiPeekingShortcut(isMac);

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
        search.searchQuery,
        showHiddenThreads,
        labelThreadIds,
        activeInboxTab,
      ),
    [
      orderedThreads,
      settings,
      threadFilter,
      unreadOnly,
      search.searchQuery,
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

  const handleMarkAllRead = () => {
    for (const t of threads) {
      const unread = threadUnreadCount(t);
      if (unread > 0 || t.unread.marked_unread) {
        useChatStore.getState().markThreadRead(t.id);
        void sendSeen(t.id, t.is_group, resolveNewestSeenMessageId(t));
      }
    }
  };

  const handleSelectSearchThread = (item: RecentThreadSearch) => {
    setActiveSection("chat");
    setInChatSearchOpen(false);
    selectThread(item.id);
    search.recordRecentThread(item);
    search.closeSearch();
  };

  const handleSelectThreadRow = (t: Thread) => {
    setActiveSection("chat");
    setInChatSearchOpen(false);
    const hadUnread = threadUnreadCount(t) > 0 || t.unread.marked_unread;
    selectThread(t.id);
    if (search.trimmedSearch) {
      search.recordRecentThread({
        id: t.id,
        name: t.name,
        avatar: t.avatar ?? "",
        is_group: t.is_group,
      });
      search.closeSearch();
    }
    const last = t.messages.at(-1);
    const newestNumeric = resolveNewestSeenMessageId(t);
    if (hadUnread || (last && !last.is_outgoing && newestNumeric)) {
      void sendSeen(t.id, t.is_group, newestNumeric);
    }
  };

  const togglePin = (thread: Thread) => {
    void togglePinThread(thread.id, thread.is_group);
  };

  const toggleMute = (thread: Thread, durationSec: number, mute: boolean) => {
    const untilSec = mute ? computeMuteUntilSec(durationSec) : null;
    void muteThread(thread.id, thread.is_group, mute ? durationSec : -1, mute, untilSec);
  };

  const toggleArchive = (thread: Thread) => {
    void toggleArchiveThread(thread.id, thread.is_group);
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

  const showOnlineStatus = settings?.show_online_status ?? true;

  return (
    <section
      aria-label="Danh sách hội thoại"
      className="flex h-full w-75 shrink-0 flex-col border-r border-border bg-sidebar text-sidebar-foreground"
    >
      <SidebarHeader
        searchInputRef={search.searchInputRef}
        searchQuery={search.searchQuery}
        trimmedSearch={search.trimmedSearch}
        searchActive={search.searchActive}
        searchTab={search.searchTab}
        shortcutLabel={shortcutLabel}
        antiPeekingBlur={antiPeekingBlur}
        antiPeekingShortcut={antiPeekingShortcut}
        showInboxTabs={showInboxTabs}
        inboxTab={inboxTab}
        priorityUnread={priorityUnread}
        otherUnread={otherUnread}
        totalUnread={totalUnread}
        unreadOnly={unreadOnly}
        threadFilter={threadFilter}
        showHiddenThreads={showHiddenThreads}
        selectedLabelId={selectedLabelId}
        conversationLabels={conversationLabels}
        hiddenChatPinConfigured={Boolean(settings?.hidden_chat_pin_configured)}
        onSearchActiveChange={search.setSearchActive}
        onSearchQueryChange={search.setSearchQuery}
        onSearchKeyDown={search.handleSearchKeyDown}
        onCloseSearch={search.closeSearch}
        onSearchTabChange={search.setSearchTab}
        onOpenCreateGroup={() => setCreateGroupOpen(true)}
        onToggleAntiPeekingBlur={toggleAntiPeekingBlur}
        onInboxTabChange={setInboxTab}
        onThreadFilterChange={setThreadFilter}
        onUnreadOnlyChange={setUnreadOnly}
        onShowHiddenThreadsChange={setShowHiddenThreads}
        onOpenRevealPinDialog={() => setRevealPinDialogOpen(true)}
        onOpenLabelManager={() => setLabelManagerOpen(true)}
        onMarkAllRead={handleMarkAllRead}
        onSelectLabel={setSelectedLabelId}
      />

      <div ref={listRef} className="flex-1 overflow-y-auto py-1">
        {search.searchActive ? (
          <SidebarSearchResultsView
            trimmedSearch={search.trimmedSearch}
            searchTab={search.searchTab}
            isPhoneSearchQuery={search.isPhoneSearchQuery}
            antiPeekingActive={antiPeekingActive}
            recentSearches={search.recentSearches}
            phoneLookupLoading={search.phoneLookupLoading}
            phoneLookupError={search.phoneLookupError}
            phoneLookupResult={search.phoneLookupResult}
            searchResults={search.searchResults}
            onSelectSearchTab={search.setSearchTab}
            onSelectRecentThread={handleSelectSearchThread}
            onRemoveRecentThread={search.removeRecentThread}
            onClearRecentThreads={search.clearAllRecentThreads}
            onSelectPhoneUser={(result) =>
              setProfileModalUser({
                userId: result.user_id,
                name: result.display_name || result.zalo_name,
                avatar: result.avatar,
              })
            }
            onSelectContactThread={handleSelectSearchThread}
            onSelectMessageResult={(threadId, msgKey) => {
              setActiveSection("chat");
              setInChatSearchOpen(false);
              selectThread(threadId);
              setQuoteHighlightId(msgKey);
              search.closeSearch();
            }}
          />
        ) : visibleThreads.length === 0 ? (
          search.isPhoneSearchQuery ? null : (
            <div className="flex flex-col items-center gap-2 p-6 text-center text-sm text-muted-foreground">
              <span>
                {threads.length === 0
                  ? isSyncing
                    ? "Đang đồng bộ danh sách hội thoại…"
                    : "Chưa có hội thoại nào"
                  : "Không có hội thoại phù hợp"}
              </span>
              {threads.length > 0 &&
              (search.trimmedSearch ||
                unreadOnly ||
                selectedLabelId !== null ||
                threadFilter !== "all") ? (
                <Button
                  type="button"
                  variant="outline"
                  size="xs"
                  onClick={() => {
                    search.setSearchQuery("");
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
        ) : (
          <div style={{ height: virtualizer.getTotalSize() }} className="relative w-full">
            {virtualizer.getVirtualItems().map((vRow) => {
              const t = visibleThreads.at(vRow.index);
              if (!t) return null;
              return (
                <ThreadListRow
                  key={t.id}
                  thread={t}
                  rowSize={vRow.size}
                  rowStart={vRow.start}
                  selected={t.id === selectedThreadId}
                  settings={settings}
                  draft={draftsByThread[t.id]}
                  isTyping={showTypingIndicator && (typingByThread[t.id]?.length ?? 0) > 0}
                  isOnline={showOnlineStatus && Boolean(userOnlineMap[t.id]?.[0])}
                  antiPeekingActive={antiPeekingActive}
                  threadLabel={threadLabelMap.get(t.id) ?? null}
                  conversationLabels={conversationLabels}
                  onSelect={handleSelectThreadRow}
                  onTogglePin={togglePin}
                  onToggleMute={toggleMute}
                  onToggleArchive={toggleArchive}
                  onToggleHide={toggleHide}
                  onRequestDelete={setPendingDeleteThread}
                  onOpenLabelManager={() => setLabelManagerOpen(true)}
                  onShowToast={showToast}
                />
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
