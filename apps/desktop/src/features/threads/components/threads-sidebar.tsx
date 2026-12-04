import {
  MUTE_DURATION_PRESETS,
  computeMuteUntilSec,
  resolveMuteDurationSec,
} from "@/features/threads/utils/mute-presets";
import { useEffect, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  BellOff,
  CheckCheck,
  Eye,
  EyeOff,
  MailCheck,
  MailOpen,
  MoreHorizontal,
  Pin,
  PinOff,
  Search,
  SlidersHorizontal,
  SquarePen,
  Trash2,
  X,
} from "lucide-react";
import type { AppSettings, Thread } from "@/shared/types/ipc.generated";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/shared/ui/dialog";
import { Input } from "@/shared/ui/input";
import { PinOtpInput } from "@/shared/ui/pin-otp-input";
import { Tabs, TabsList, TabsTrigger } from "@/shared/ui/tabs";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/shared/ui/tooltip";
import {
  deleteThreadWithFeedback,
  formatIpcError,
  lookupPhone,
  markThreadUnread,
  sendSeen,
  setHiddenChatPin,
  verifyHiddenChatPin,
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
  DropdownMenuTrigger,
} from "@/shared/ui/dropdown-menu";
import { cn } from "cn";
import { matchesVnQuery } from "@/shared/utils/text";
import {
  useChatStore,
  useContactsStore,
  useMediaCacheStore,
  useSettingsStore,
  useUIStore,
} from "@/stores";
import {
  isThreadMuted,
  isThreadPinned,
  sortThreads,
  threadMemberCount,
  threadUnreadCount,
} from "@/features/threads/utils/threads";

export function ThreadsSidebar() {
  const threads = useChatStore((s) => s.threads);
  const selectedThreadId = useChatStore((s) => s.selectedThreadId);
  const threadFilter = useChatStore((s) => s.threadFilter);
  const searchQuery = useChatStore((s) => s.searchQuery);
  const settings = useSettingsStore((s) => s.settings);
  const selectThread = useChatStore((s) => s.selectThread);
  const setThreadFilter = useChatStore((s) => s.setThreadFilter);
  const setSearchQuery = useChatStore((s) => s.setSearchQuery);
  const togglePinThread = useSettingsStore((s) => s.togglePinThread);
  const muteThread = useSettingsStore((s) => s.muteThread);
  const hideThread = useSettingsStore((s) => s.hideThread);
  const unhideThread = useSettingsStore((s) => s.unhideThread);
  const mediaCache = useMediaCacheStore((s) => s.mediaCache);
  const setPhoneLookupOpen = useUIStore((s) => s.setPhoneLookupOpen);
  const setActiveSection = useUIStore((s) => s.setActiveSection);
  const setInChatSearchOpen = useUIStore((s) => s.setInChatSearchOpen);
  const threadsSidebarOpen = useUIStore((s) => s.threadsSidebarOpen);
  const setPhoneLookupLoading = useContactsStore((s) => s.setPhoneLookupLoading);
  const setPhoneLookupError = useContactsStore((s) => s.setPhoneLookupError);
  const userOnlineMap = useContactsStore((s) => s.userOnlineMap);

  const listRef = useRef<HTMLDivElement>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const [unreadOnly, setUnreadOnly] = useState(false);
  const [showHiddenThreads, setShowHiddenThreads] = useState(false);
  const [revealPinDialogOpen, setRevealPinDialogOpen] = useState(false);
  const [pinDialogThread, setPinDialogThread] = useState<Thread | null>(null);
  const [pinInput, setPinInput] = useState("");
  const [pinError, setPinError] = useState<string | null>(null);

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

  const totalUnread = threads.reduce((sum, t) => sum + threadUnreadCount(t), 0);

  const hiddenSet = new Set(settings?.hidden_threads ?? []);
  const orderedThreads = settings ? sortThreads(threads, settings) : threads;

  const visibleThreads = filterVisibleThreads(
    orderedThreads,
    settings,
    threadFilter,
    unreadOnly,
    searchQuery,
    showHiddenThreads,
  );

  const virtualizer = useVirtualizer({
    count: visibleThreads.length,
    getScrollElement: () => listRef.current,
    estimateSize: () => 58,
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
    const isHidden = hiddenSet.has(thread.id) || thread.presentation.hidden;
    if (isHidden) {
      void unhideThread(thread.id, thread.is_group);
      return;
    }
    setPinDialogThread(thread);
    setPinInput("");
    setPinError(null);
  };

  const handleConfirmPin = async () => {
    if (!pinDialogThread && !revealPinDialogOpen) return;
    const pin = pinInput.trim();
    if (!/^\d{4}$/.test(pin)) {
      setPinError("Mã PIN phải gồm đúng 4 chữ số.");
      return;
    }
    try {
      if (revealPinDialogOpen) {
        await verifyHiddenChatPin(pin);
        setRevealPinDialogOpen(false);
        setShowHiddenThreads(true);
        setPinInput("");
        setPinError(null);
        return;
      }
      if (settings && !settings.hidden_chat_pin_configured) {
        await setHiddenChatPin(pin);
      } else {
        await verifyHiddenChatPin(pin);
      }
    } catch {
      setPinError("Mã PIN không đúng.");
      return;
    }
    const target = pinDialogThread;
    setPinDialogThread(null);
    setPinInput("");
    setPinError(null);
    if (target) {
      void hideThread(target.id, target.is_group);
    }
  };

  if (!threadsSidebarOpen) {
    return null;
  }

  return (
    <section
      aria-label="Danh sách hội thoại"
      className="flex h-full w-75 shrink-0 flex-col border-r border-border bg-sidebar text-sidebar-foreground"
    >
      <header className="flex shrink-0 flex-col gap-3 border-b border-border p-3">
        <div className="flex items-center justify-between gap-2">
          <h2 className="text-sm font-semibold tracking-tight text-foreground">Tin nhắn</h2>
          <div className="flex items-center gap-1">
            <DropdownMenu>
              <DropdownMenuTrigger
                render={
                  <Button
                    type="button"
                    variant={threadFilter !== "all" ? "secondary" : "ghost"}
                    size="icon"
                    aria-label={
                      threadFilter === "direct"
                        ? "Đang lọc: Cá nhân"
                        : threadFilter === "groups"
                          ? "Đang lọc: Nhóm"
                          : "Phân loại hội thoại"
                    }
                    title={
                      threadFilter === "direct"
                        ? "Đang lọc: Cá nhân"
                        : threadFilter === "groups"
                          ? "Đang lọc: Nhóm"
                          : "Phân loại hội thoại"
                    }
                    className={cn(
                      "inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-md transition-colors",
                      threadFilter !== "all"
                        ? "border border-border text-foreground"
                        : "text-muted-foreground hover:text-foreground",
                    )}
                  />
                }
              >
                <SlidersHorizontal className="h-4 w-4" />
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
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
                      setPinInput("");
                      setPinError(null);
                      setRevealPinDialogOpen(true);
                    } else {
                      setShowHiddenThreads(true);
                    }
                  }}
                >
                  {showHiddenThreads ? "Thoát xem hội thoại ẩn" : "Hội thoại đã ẩn"}
                </DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>

            <DropdownMenu>
              <DropdownMenuTrigger
                render={
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon"
                    aria-label="Tùy chọn khác"
                    title="Tùy chọn khác"
                    className="inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
                  />
                }
              >
                <MoreHorizontal className="h-4 w-4" />
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                <DropdownMenuItem
                  onClick={() => {
                    for (const t of threads) {
                      const unread = threadUnreadCount(t);
                      if (unread > 0 || t.unread.marked_unread) {
                        useChatStore.getState().markThreadRead(t.id);
                        const newestNumeric =
                          t.messages.toReversed().find((m) => /^\d+$/.test(m.id))?.id ??
                          t.messages.at(-1)?.id ??
                          "";
                        void sendSeen(t.id, t.is_group, newestNumeric);
                      }
                    }
                  }}
                >
                  <CheckCheck className="h-4 w-4" /> Đánh dấu đã đọc tất cả
                </DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>

            <Button
              type="button"
              variant="outline"
              aria-label="Tạo hội thoại hoặc tìm số điện thoại"
              onClick={() => setPhoneLookupOpen(true)}
              className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-md border border-border bg-background px-2.5 text-xs font-medium text-foreground transition-colors hover:bg-accent"
            >
              <SquarePen className="h-3.5 w-3.5" />
              <span>Mới</span>
            </Button>
          </div>
        </div>

        <div
          onClick={() => searchInputRef.current?.focus()}
          className="flex h-9 cursor-text items-center gap-2 rounded-md border border-input bg-background px-3 focus-within:ring-1 focus-within:ring-ring"
        >
          <Search className="h-4 w-4 shrink-0 text-muted-foreground" />
          <Input
            ref={searchInputRef}
            type="text"
            value={searchQuery}
            onChange={(e) => setSearchQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") {
                setSearchQuery("");
                searchInputRef.current?.blur();
                return;
              }
              handleSearchKeyDown(e.key);
            }}
            placeholder="Tìm hội thoại..."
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
                    onClick={() => setSearchQuery("")}
                    className="inline-flex h-4 w-4 shrink-0 cursor-pointer items-center justify-center p-0 text-muted-foreground hover:text-foreground"
                  >
                    <X className="h-3 w-3" aria-hidden="true" />
                  </Button>
                }
              />
              <TooltipContent>Xóa tìm kiếm</TooltipContent>
            </Tooltip>
          ) : (
            <kbd className="shrink-0 rounded border border-border bg-muted px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground">
              {shortcutLabel}
            </kbd>
          )}
        </div>

        <Tabs
          value={unreadOnly ? "unread" : "all"}
          onValueChange={(v) => setUnreadOnly(v === "unread")}
        >
          <TabsList className="grid h-auto w-full grid-cols-2 p-1">
            <TabsTrigger value="all" className="py-1 text-xs font-medium">
              Tất cả
            </TabsTrigger>
            <TabsTrigger value="unread" className="py-1 text-xs font-medium tabular-nums">
              {totalUnread > 0
                ? `Chưa đọc (${totalUnread > 99 ? "99+" : totalUnread})`
                : "Chưa đọc"}
            </TabsTrigger>
          </TabsList>
        </Tabs>
      </header>

      <div ref={listRef} className="flex-1 overflow-y-auto py-1">
        {visibleThreads.length === 0 ? (
          <div className="p-6 text-center text-sm text-muted-foreground">
            Không có hội thoại phù hợp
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
              const isOnline = !t.is_group && Boolean(userOnlineMap[t.id]?.[0]);

              return (
                <ContextMenu key={t.id}>
                  <ContextMenuTrigger
                    render={
                      <div
                        style={{
                          height: vRow.size,
                          transform: `translateY(${vRow.start}px)`,
                        }}
                        onClick={() => {
                          setActiveSection("chat");
                          setInChatSearchOpen(false);
                          const hadUnread = threadUnreadCount(t) > 0 || t.unread.marked_unread;
                          selectThread(t.id);
                          const last = t.messages.at(-1);
                          const newestNumeric =
                            t.messages.toReversed().find((m) => /^\d+$/.test(m.id))?.id ??
                            last?.id ??
                            "";
                          if (hadUnread || (last && !last.is_outgoing && newestNumeric)) {
                            void sendSeen(t.id, t.is_group, newestNumeric);
                          }
                        }}
                        className={cn(
                          "absolute inset-x-2 top-0 flex cursor-pointer items-center gap-3 rounded-md px-2.5 transition-colors select-none",
                          selected ? "bg-muted text-foreground" : "hover:bg-muted/60",
                        )}
                      />
                    }
                  >
                    <div className="relative shrink-0">
                      <UserAvatar
                        id={t.id}
                        name={t.name}
                        avatarUrl={t.avatar}
                        isGroup={t.is_group}
                        memberCount={t.is_group ? threadMemberCount(t) : undefined}
                        size={36}
                        mediaCache={mediaCache}
                      />
                      {isOnline ? (
                        <span className="absolute right-0 bottom-0 h-2.5 w-2.5 rounded-full bg-online ring-2 ring-sidebar" />
                      ) : null}
                    </div>
                    <div className="flex min-w-0 flex-1 flex-col">
                      <div className="flex items-center justify-between gap-2">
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
                      </div>
                      <div className="flex items-center justify-between gap-2">
                        <span
                          className={cn(
                            "truncate text-xs",
                            hasDot ? "font-medium text-foreground" : "text-muted-foreground",
                          )}
                        >
                          {t.presentation.last_outgoing &&
                          !t.preview.startsWith("Bạn:") &&
                          !t.preview.startsWith("You:")
                            ? `You: ${t.preview || "Hình ảnh"}`
                            : t.is_group && t.presentation.last_sender && !t.preview.includes(":")
                              ? `${t.presentation.last_sender}: ${t.preview}`
                              : t.preview || "Chưa có tin nhắn"}
                        </span>
                        <div className="inline-flex shrink-0 items-center gap-1">
                          {pinned ? <Pin className="h-3 w-3 text-muted-foreground" /> : null}
                          {muted ? <BellOff className="h-3 w-3 text-muted-foreground" /> : null}
                          {unread > 0 ? (
                            <Badge className="h-4 min-w-4 border-transparent bg-red-600 px-1 text-[10px] leading-none font-semibold text-white tabular-nums">
                              {unread > 99 ? "99+" : unread}
                            </Badge>
                          ) : t.unread.marked_unread ? (
                            <span className="h-2 w-2 rounded-full bg-red-600" />
                          ) : null}
                        </div>
                      </div>
                    </div>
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
                    <ContextMenuItem onClick={() => toggleHide(t)}>
                      {hiddenSet.has(t.id) || t.presentation.hidden ? (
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
                      onClick={() => {
                        const last = t.messages.at(-1);
                        void deleteThreadWithFeedback(
                          t.id,
                          t.is_group,
                          last?.client_message_id ?? "",
                        );
                      }}
                    >
                      <Trash2 className="h-4 w-4" /> Xóa hội thoại
                    </ContextMenuItem>
                  </ContextMenuContent>
                </ContextMenu>
              );
            })}
          </div>
        )}
      </div>
      <Dialog
        open={Boolean(pinDialogThread) || revealPinDialogOpen}
        onOpenChange={(open) => {
          if (!open) {
            setPinDialogThread(null);
            setRevealPinDialogOpen(false);
            setPinInput("");
            setPinError(null);
          }
        }}
      >
        <DialogContent className="sm:max-w-sm">
          <DialogHeader>
            <DialogTitle>
              {revealPinDialogOpen
                ? "Nhập mã PIN để xem hội thoại ẩn"
                : settings?.hidden_chat_pin_configured
                  ? "Nhập mã PIN ẩn trò chuyện"
                  : "Tạo mã PIN ẩn trò chuyện"}
            </DialogTitle>
            <DialogDescription>
              {revealPinDialogOpen
                ? "Nhập mã PIN 4 chữ số để hiển thị các hội thoại đã ẩn."
                : settings?.hidden_chat_pin_configured
                  ? "Nhập mã PIN 4 chữ số để ẩn hội thoại này."
                  : "Thiết lập mã PIN 4 chữ số để bảo vệ các hội thoại đã ẩn."}
            </DialogDescription>
          </DialogHeader>
          <div className="flex flex-col items-center gap-2 py-2">
            <PinOtpInput
              value={pinInput}
              invalid={Boolean(pinError)}
              autoFocus
              onChange={(value) => {
                setPinInput(value);
                setPinError(null);
              }}
              onSubmit={() => void handleConfirmPin()}
            />
            {pinError && <p className="text-center text-xs text-destructive">{pinError}</p>}
          </div>
          <DialogFooter>
            <Button
              variant="outline"
              onClick={() => {
                setPinDialogThread(null);
                setRevealPinDialogOpen(false);
                setPinInput("");
                setPinError(null);
              }}
            >
              Hủy
            </Button>
            <Button onClick={() => void handleConfirmPin()}>Xác nhận</Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </section>
  );
}

export function filterVisibleThreads(
  orderedThreads: Thread[],
  settings: AppSettings | null,
  threadFilter: "all" | "direct" | "groups",
  unreadOnly: boolean,
  searchQuery: string,
  showHiddenThreads = false,
): Thread[] {
  const hiddenSet = new Set(settings?.hidden_threads ?? []);
  const trimmedQuery = searchQuery.trim();

  return orderedThreads.filter((t) => {
    const isHidden = hiddenSet.has(t.id) || t.presentation.hidden;
    if (showHiddenThreads) {
      return isHidden;
    }
    if (isHidden) return false;
    if (threadFilter === "direct" && t.is_group) return false;
    if (threadFilter === "groups" && !t.is_group) return false;
    if (unreadOnly) {
      const unread = threadUnreadCount(t);
      if (unread === 0 && !t.unread.marked_unread) return false;
    }
    if (!trimmedQuery) return true;
    return (
      matchesVnQuery(t.name, searchQuery) ||
      matchesVnQuery(t.preview, searchQuery) ||
      t.messages.some((m) => matchesVnQuery(m.text, searchQuery))
    );
  });
}
