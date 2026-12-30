import {
  ANTI_PEEKING_ITEM_BLUR_CLASS,
  ANTI_PEEKING_THREAD_BLUR_CLASS,
} from "@/shared/domain/anti-peeking";
import { resolvePeerPresence } from "@/shared/domain/presence";
import {
  buildThreadLabelMap,
  DEFAULT_LABEL_COLOR,
  isCloudThread,
  threadMemberCount,
} from "@/shared/domain/threads";
import { useState } from "react";
import {
  Check,
  History,
  PanelLeft,
  PanelRight,
  Phone,
  Star,
  Tag,
  Users,
  Video,
  X,
} from "lucide-react";
import type { Thread } from "@/shared/types/ipc.generated";
import { getIpcClient } from "@/shared/api/ipc";
import { UserAvatar } from "@/shared/ui/user-avatar";
import { Button } from "@/shared/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/shared/ui/dropdown-menu";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/shared/ui/tooltip";
import { cn } from "cn";
import {
  selectAntiPeekingActive,
  useCallStore,
  useChatStore,
  useContactsStore,
  useSettingsStore,
  useUIStore,
} from "@/stores";
import { InChatSearch } from "./in-chat-search";
import { RecalledMessagesDrawer } from "./recalled-messages-drawer";

interface ChatHeaderProps {
  thread: Thread;
}

export function ChatHeader({ thread }: ChatHeaderProps) {
  const [recalledLogOpen, setRecalledLogOpen] = useState(false);
  const friendStatus = useContactsStore((s) => s.friendStatusByUid[thread.id]);
  const onlineInfo = useContactsStore((s) => s.userOnlineMap[thread.id]);
  const showOnlineStatus = useSettingsStore((s) => s.settings?.show_online_status ?? true);
  const peerPresence = resolvePeerPresence({
    onlineInfo,
    friendStatus,
    showOnlineStatus,
  });
  const inChatSearchOpen = useUIStore((s) => s.inChatSearchOpen);
  const inChatSearchQuery = useUIStore((s) => s.inChatSearchQuery);
  const setInChatSearchOpen = useUIStore((s) => s.setInChatSearchOpen);
  const setInChatSearchQuery = useUIStore((s) => s.setInChatSearchQuery);
  const threadsSidebarOpen = useUIStore((s) => s.threadsSidebarOpen);
  const toggleThreadsSidebar = useUIStore((s) => s.toggleThreadsSidebar);
  const filterStarredOnly = useChatStore((s) => s.filterStarredOnly);
  const toggleFilterStarredOnly = useChatStore((s) => s.toggleFilterStarredOnly);
  const infoDrawerOpen = useChatStore((s) => s.infoDrawerOpen);
  const setInfoDrawerOpen = useChatStore((s) => s.setInfoDrawerOpen);
  const toggleInfoDrawer = useChatStore((s) => s.toggleInfoDrawer);
  const setInfoDrawerView = useUIStore((s) => s.setInfoDrawerView);
  const setProfileModalUser = useUIStore((s) => s.setProfileModalUser);
  const antiPeekingActive = useUIStore(selectAntiPeekingActive);
  const conversationLabels = useChatStore((s) => s.conversationLabels);
  const threadLabel = buildThreadLabelMap(conversationLabels).get(thread.id) ?? null;
  const memberCount = threadMemberCount(thread);
  const callPhase = useCallStore((s) => s.phase);
  const voiceCallSupported = useCallStore((s) => s.voiceCallSupported);
  const voiceCallReason = useCallStore((s) => s.voiceCallReason);
  const startCall = useCallStore((s) => s.startCall);
  const startVideoCall = useCallStore((s) => s.startVideoCall);
  const canAudioCall = !thread.is_group && !isCloudThread(thread);

  return (
    <header className="flex h-16 shrink-0 items-center justify-between border-b border-border bg-background px-5">
      <div className="flex min-w-0 items-center gap-2">
        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                type="button"
                variant="ghost"
                size="icon"
                aria-label={
                  threadsSidebarOpen ? "Ẩn danh sách hội thoại" : "Hiện danh sách hội thoại"
                }
                aria-pressed={threadsSidebarOpen}
                className="h-8 w-8 shrink-0 text-muted-foreground hover:text-foreground"
                onClick={toggleThreadsSidebar}
              >
                <PanelLeft className="h-4.5 w-4.5" aria-hidden="true" />
              </Button>
            }
          />
          <TooltipContent>
            {threadsSidebarOpen ? "Ẩn danh sách hội thoại" : "Hiện danh sách hội thoại"}
          </TooltipContent>
        </Tooltip>

        <div className="flex min-w-0 items-center gap-3">
          <Button
            type="button"
            variant="ghost"
            onClick={() => {
              if (!thread.is_group && !isCloudThread(thread)) {
                setProfileModalUser({
                  userId: thread.id,
                  name: thread.name,
                  avatar: thread.avatar ?? undefined,
                });
              } else {
                toggleInfoDrawer();
              }
            }}
            aria-label={
              thread.is_group
                ? "Thông tin nhóm"
                : isCloudThread(thread)
                  ? "Thông tin hội thoại"
                  : "Thông tin tài khoản"
            }
            className="group/thread h-auto shrink-0 rounded-full p-0 hover:bg-transparent"
          >
            <span
              className={cn("inline-flex", antiPeekingActive && ANTI_PEEKING_THREAD_BLUR_CLASS)}
            >
              <UserAvatar
                id={thread.id}
                name={thread.name}
                avatarUrl={thread.avatar}
                isGroup={thread.is_group}
                size={38}
              />
            </span>
          </Button>
          <div className="min-w-0">
            <h1
              tabIndex={antiPeekingActive ? 0 : undefined}
              className={cn(
                "truncate text-sm font-semibold text-foreground",
                antiPeekingActive && ANTI_PEEKING_ITEM_BLUR_CLASS,
              )}
            >
              {thread.name || thread.id}
            </h1>
            <div className="flex items-center gap-2 text-xs text-muted-foreground">
              {thread.is_group ? (
                <Button
                  type="button"
                  variant="ghost"
                  size="xs"
                  onClick={() => {
                    setInfoDrawerOpen(true);
                    setInfoDrawerView("members");
                  }}
                  className="h-auto gap-1 px-0 py-0 text-xs font-normal text-muted-foreground tabular-nums hover:bg-transparent hover:text-primary"
                >
                  <Users className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                  <span>{memberCount} thành viên</span>
                </Button>
              ) : isCloudThread(thread) ? (
                <span>Lưu trữ đám mây cá nhân</span>
              ) : peerPresence.label ? (
                <span
                  className={cn(
                    peerPresence.isOnline ? "font-medium text-online" : "text-muted-foreground",
                  )}
                >
                  {peerPresence.label}
                </span>
              ) : null}

              {!isCloudThread(thread) ? (
                <>
                  {thread.is_group || peerPresence.label ? (
                    <span className="text-border" aria-hidden="true">
                      |
                    </span>
                  ) : null}
                  <DropdownMenu>
                    <DropdownMenuTrigger
                      render={
                        <Button
                          type="button"
                          variant="ghost"
                          size="xs"
                          aria-label="Gắn thẻ phân loại"
                          className={cn(
                            "h-auto gap-1 px-0.5 py-0 text-xs font-normal hover:bg-transparent hover:text-primary",
                            threadLabel ? "text-foreground" : "text-muted-foreground",
                          )}
                        />
                      }
                    >
                      {threadLabel ? (
                        <>
                          <span
                            className="h-2 w-2 shrink-0 rounded-full"
                            style={{ backgroundColor: threadLabel.color || DEFAULT_LABEL_COLOR }}
                          />
                          <span className="max-w-28 truncate">
                            {threadLabel.emoji
                              ? `${threadLabel.emoji} ${threadLabel.text}`
                              : threadLabel.text}
                          </span>
                        </>
                      ) : (
                        <Tag className="h-3.5 w-3.5" aria-hidden="true" />
                      )}
                    </DropdownMenuTrigger>
                    <DropdownMenuContent align="start">
                      {conversationLabels.length === 0 ? (
                        <DropdownMenuItem disabled>Chưa có thẻ phân loại</DropdownMenuItem>
                      ) : (
                        conversationLabels.map((lbl) => {
                          const assigned = threadLabel?.id === lbl.id;
                          return (
                            <DropdownMenuItem
                              key={lbl.id}
                              onClick={() =>
                                void getIpcClient().setThreadLabel(
                                  thread.id,
                                  thread.is_group,
                                  assigned ? null : lbl.id,
                                )
                              }
                            >
                              <span
                                className="h-2.5 w-2.5 shrink-0 rounded-full"
                                style={{ backgroundColor: lbl.color || DEFAULT_LABEL_COLOR }}
                              />
                              <span className="flex-1 truncate">
                                {lbl.emoji ? `${lbl.emoji} ${lbl.text}` : lbl.text}
                              </span>
                              {assigned ? (
                                <Check className="h-3.5 w-3.5 text-primary" aria-hidden="true" />
                              ) : null}
                            </DropdownMenuItem>
                          );
                        })
                      )}
                      {threadLabel ? (
                        <>
                          <DropdownMenuSeparator />
                          <DropdownMenuItem
                            onClick={() =>
                              void getIpcClient().setThreadLabel(thread.id, thread.is_group, null)
                            }
                          >
                            <X className="h-3.5 w-3.5" aria-hidden="true" /> Bỏ phân loại
                          </DropdownMenuItem>
                        </>
                      ) : null}
                    </DropdownMenuContent>
                  </DropdownMenu>
                </>
              ) : null}
            </div>
          </div>
        </div>
      </div>

      <div className="flex shrink-0 items-center gap-1">
        {canAudioCall ? (
          <>
            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon"
                    aria-label="Gọi thoại"
                    disabled={callPhase !== "idle" || !voiceCallSupported}
                    className="h-8 w-8 text-muted-foreground hover:text-foreground"
                    onClick={() => {
                      void startCall(thread.id, thread.name, thread.avatar);
                    }}
                  >
                    <Phone className="h-4.5 w-4.5" aria-hidden="true" />
                  </Button>
                }
              />
              <TooltipContent>
                {!voiceCallSupported && voiceCallReason ? voiceCallReason : "Gọi thoại"}
              </TooltipContent>
            </Tooltip>
            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon"
                    aria-label="Gọi video"
                    disabled={callPhase !== "idle" || !voiceCallSupported}
                    className="h-8 w-8 text-muted-foreground hover:text-foreground"
                    onClick={() => {
                      void startVideoCall(thread.id, thread.name, thread.avatar);
                    }}
                  >
                    <Video className="h-4.5 w-4.5" aria-hidden="true" />
                  </Button>
                }
              />
              <TooltipContent>
                {!voiceCallSupported && voiceCallReason ? voiceCallReason : "Gọi video"}
              </TooltipContent>
            </Tooltip>
          </>
        ) : null}

        <InChatSearch
          isOpen={inChatSearchOpen}
          query={inChatSearchQuery}
          onOpen={() => setInChatSearchOpen(true)}
          onClose={() => setInChatSearchOpen(false)}
          onQueryChange={setInChatSearchQuery}
        />

        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                variant={filterStarredOnly ? "accent" : "ghost"}
                size="icon"
                aria-label="Lọc tin nhắn đã gắn sao"
                className="h-8 w-8 text-muted-foreground hover:text-foreground"
                onClick={toggleFilterStarredOnly}
              >
                <Star
                  className={cn("h-4.5 w-4.5", filterStarredOnly && "text-warning")}
                  aria-hidden="true"
                />
              </Button>
            }
          />
          <TooltipContent>Lọc tin nhắn đã gắn sao</TooltipContent>
        </Tooltip>

        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                type="button"
                variant="ghost"
                size="icon"
                aria-label="Nhật ký tin nhắn đã thu hồi"
                className="h-8 w-8 text-muted-foreground hover:text-foreground"
                onClick={() => setRecalledLogOpen(true)}
              >
                <History className="h-4.5 w-4.5" aria-hidden="true" />
              </Button>
            }
          />
          <TooltipContent>Nhật ký tin nhắn đã thu hồi</TooltipContent>
        </Tooltip>

        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                type="button"
                variant={infoDrawerOpen ? "secondary" : "ghost"}
                size="icon"
                aria-label="Thông tin hội thoại"
                aria-pressed={infoDrawerOpen}
                className={cn(
                  "h-8 w-8",
                  infoDrawerOpen
                    ? "border border-border text-foreground"
                    : "text-muted-foreground hover:text-foreground",
                )}
                onClick={toggleInfoDrawer}
              >
                <PanelRight className="h-4.5 w-4.5" aria-hidden="true" />
              </Button>
            }
          />
          <TooltipContent>Thông tin hội thoại</TooltipContent>
        </Tooltip>
      </div>

      <RecalledMessagesDrawer
        open={recalledLogOpen}
        onOpenChange={setRecalledLogOpen}
        threadId={thread.id}
      />
    </header>
  );
}
