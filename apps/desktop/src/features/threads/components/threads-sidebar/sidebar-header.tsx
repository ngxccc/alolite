import type { RefObject } from "react";
import {
  Check,
  CheckCheck,
  Eye,
  EyeOff,
  ListFilter,
  MoreHorizontal,
  Search,
  Tag,
  Users,
  X,
} from "lucide-react";
import type { ConversationLabel } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/shared/ui/dropdown-menu";
import { Input } from "@/shared/ui/input";
import { Tabs, TabsList, TabsTrigger } from "@/shared/ui/tabs";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/shared/ui/tooltip";
import { DEFAULT_LABEL_COLOR } from "@/shared/domain/threads";
import { cn } from "cn";
import type { SidebarSearchTab } from "./use-sidebar-search";

export interface SidebarHeaderProps {
  searchInputRef: RefObject<HTMLInputElement | null>;
  searchQuery: string;
  trimmedSearch: string;
  searchActive: boolean;
  searchTab: SidebarSearchTab;
  shortcutLabel: string;
  antiPeekingBlur: boolean;
  antiPeekingShortcut: string;
  showInboxTabs: boolean;
  inboxTab: "priority" | "other";
  priorityUnread: number;
  otherUnread: number;
  totalUnread: number;
  unreadOnly: boolean;
  threadFilter: "all" | "direct" | "groups";
  showHiddenThreads: boolean;
  selectedLabelId: number | null;
  conversationLabels: ConversationLabel[];
  hiddenChatPinConfigured: boolean;
  onSearchActiveChange: (active: boolean) => void;
  onSearchQueryChange: (query: string) => void;
  onSearchKeyDown: (key: string) => void;
  onCloseSearch: () => void;
  onSearchTabChange: (tab: SidebarSearchTab) => void;
  onOpenCreateGroup: () => void;
  onToggleAntiPeekingBlur: () => void;
  onInboxTabChange: (tab: "priority" | "other") => void;
  onThreadFilterChange: (filter: "all" | "direct" | "groups") => void;
  onUnreadOnlyChange: (unreadOnly: boolean) => void;
  onShowHiddenThreadsChange: (show: boolean) => void;
  onOpenRevealPinDialog: () => void;
  onOpenLabelManager: () => void;
  onMarkAllRead: () => void;
  onSelectLabel: (labelId: number | null) => void;
}

export function SidebarHeader({
  searchInputRef,
  searchQuery,
  trimmedSearch,
  searchActive,
  searchTab,
  shortcutLabel,
  antiPeekingBlur,
  antiPeekingShortcut,
  showInboxTabs,
  inboxTab,
  priorityUnread,
  otherUnread,
  totalUnread,
  unreadOnly,
  threadFilter,
  showHiddenThreads,
  selectedLabelId,
  conversationLabels,
  hiddenChatPinConfigured,
  onSearchActiveChange,
  onSearchQueryChange,
  onSearchKeyDown,
  onCloseSearch,
  onSearchTabChange,
  onOpenCreateGroup,
  onToggleAntiPeekingBlur,
  onInboxTabChange,
  onThreadFilterChange,
  onUnreadOnlyChange,
  onShowHiddenThreadsChange,
  onOpenRevealPinDialog,
  onOpenLabelManager,
  onMarkAllRead,
  onSelectLabel,
}: SidebarHeaderProps) {
  return (
    <header className="flex shrink-0 flex-col gap-1.5 border-b border-border px-3 pt-2.5 pb-0">
      <div className={cn("flex items-center gap-1", searchActive && "pb-2.5")}>
        {/* hygiene-allow: focus-delegate */}
        <div
          title={`Tìm kiếm (${shortcutLabel})`}
          onClick={() => {
            onSearchActiveChange(true);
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
            onFocus={() => onSearchActiveChange(true)}
            onChange={(e) => onSearchQueryChange(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") {
                onCloseSearch();
                return;
              }
              onSearchKeyDown(e.key);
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
                      onSearchQueryChange("");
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
            onClick={onCloseSearch}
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
                    onClick={onOpenCreateGroup}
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
                    onClick={onToggleAntiPeekingBlur}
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
        <Tabs value={searchTab} onValueChange={(v) => onSearchTabChange(v as SidebarSearchTab)}>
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
              onValueChange={(v) => onInboxTabChange(v === "other" ? "other" : "priority")}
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
                onShowHiddenThreadsChange(false);
                if (v === "unread") {
                  onUnreadOnlyChange(true);
                  onThreadFilterChange("all");
                } else if (v === "groups") {
                  onUnreadOnlyChange(false);
                  onThreadFilterChange("groups");
                } else {
                  onUnreadOnlyChange(false);
                  onThreadFilterChange("all");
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
                      onShowHiddenThreadsChange(false);
                      onUnreadOnlyChange(false);
                      onThreadFilterChange(threadFilter === "direct" ? "all" : "direct");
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
                        onShowHiddenThreadsChange(false);
                        return;
                      }
                      if (hiddenChatPinConfigured) {
                        onOpenRevealPinDialog();
                      } else {
                        onShowHiddenThreadsChange(true);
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
                  <DropdownMenuItem onClick={onOpenLabelManager}>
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
                  <DropdownMenuItem onClick={onMarkAllRead}>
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
                onClick={() => onSelectLabel(null)}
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
                    onClick={() => onSelectLabel(active ? null : label.id)}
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
  );
}
