import { ChevronRight, FileText, Loader2, X } from "lucide-react";
import type { PhoneLookupResult } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { HighlightedText } from "@/shared/ui/highlighted-text";
import { UserAvatar } from "@/shared/ui/user-avatar";
import { ANTI_PEEKING_THREAD_BLUR_CLASS } from "@/shared/domain/anti-peeking";
import type { RecentThreadSearch } from "@/shared/lib/recent-searches";
import { buildSearchSnippet } from "@/shared/utils/text";
import { cn } from "cn";
import {
  cleanSidebarPreview,
  type SidebarSearchResults,
  type SidebarSearchTab,
} from "./use-sidebar-search";

export interface SidebarSearchResultsProps {
  trimmedSearch: string;
  searchTab: SidebarSearchTab;
  isPhoneSearchQuery: boolean;
  antiPeekingActive: boolean;
  recentSearches: RecentThreadSearch[];
  phoneLookupLoading: boolean;
  phoneLookupError: string | null;
  phoneLookupResult: PhoneLookupResult | null;
  searchResults: SidebarSearchResults;
  onSelectSearchTab: (tab: SidebarSearchTab) => void;
  onSelectRecentThread: (item: RecentThreadSearch) => void;
  onRemoveRecentThread: (id: string) => void;
  onClearRecentThreads: () => void;
  onSelectPhoneUser: (result: PhoneLookupResult) => void;
  onSelectContactThread: (item: RecentThreadSearch) => void;
  onSelectMessageResult: (threadId: string, msgKey: string) => void;
}

export function SidebarSearchResultsView({
  trimmedSearch,
  searchTab,
  isPhoneSearchQuery,
  antiPeekingActive,
  recentSearches,
  phoneLookupLoading,
  phoneLookupError,
  phoneLookupResult,
  searchResults,
  onSelectSearchTab,
  onSelectRecentThread,
  onRemoveRecentThread,
  onClearRecentThreads,
  onSelectPhoneUser,
  onSelectContactThread,
  onSelectMessageResult,
}: SidebarSearchResultsProps) {
  return (
    <>
      {!trimmedSearch ? (
        <div className="flex flex-col px-2 py-1.5">
          <div className="flex items-center justify-between px-2 pb-1.5">
            <span className="text-xs font-semibold text-muted-foreground">Tìm kiếm gần đây</span>
            {recentSearches.length > 0 ? (
              <Button
                type="button"
                variant="ghost"
                size="xs"
                onClick={onClearRecentThreads}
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
                    onClick={() => onSelectRecentThread(item)}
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
                    onClick={() => onRemoveRecentThread(item.id)}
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

      {isPhoneSearchQuery ? (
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
              onClick={() => onSelectPhoneUser(phoneLookupResult)}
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
              <ChevronRight className="h-4 w-4 shrink-0 text-muted-foreground" aria-hidden="true" />
            </Button>
          ) : null}
        </div>
      ) : null}

      {trimmedSearch ? (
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
                  onClick={() =>
                    onSelectContactThread({
                      id: t.id,
                      name: t.name,
                      avatar: t.avatar ?? "",
                      is_group: t.is_group,
                    })
                  }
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
                  onClick={() => onSelectSearchTab("contacts")}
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
                  onClick={() => onSelectMessageResult(t.id, msgKey)}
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
                  onClick={() => onSelectSearchTab("messages")}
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
                  onClick={() => onSelectMessageResult(t.id, msgKey)}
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
                  onClick={() => onSelectSearchTab("files")}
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
      ) : null}
    </>
  );
}
