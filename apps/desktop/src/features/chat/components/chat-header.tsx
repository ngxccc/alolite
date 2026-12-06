import { resolvePeerPresence } from "@/shared/domain/presence";
import { isCloudThread } from "@/shared/domain/threads";
import { PanelLeft, PanelRight, Phone, Star, Users, Video } from "lucide-react";
import type { Thread } from "@/shared/types/ipc.generated";
import { UserAvatar } from "@/shared/ui/user-avatar";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/shared/ui/tooltip";
import { cn } from "cn";
import {
  useCallStore,
  useChatStore,
  useContactsStore,
  useSettingsStore,
  useUIStore,
} from "@/stores";
import { InChatSearch } from "./in-chat-search";

interface ChatHeaderProps {
  thread: Thread;
}

export function ChatHeader({ thread }: ChatHeaderProps) {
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
  const toggleInfoDrawer = useChatStore((s) => s.toggleInfoDrawer);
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

        <Button
          type="button"
          variant="ghost"
          onClick={toggleInfoDrawer}
          aria-label={thread.is_group ? "Thông tin nhóm" : "Thông tin hội thoại"}
          className="flex h-auto min-w-0 cursor-pointer items-center gap-3 rounded-md px-1.5 py-1 text-left hover:bg-accent/50"
        >
          <UserAvatar
            id={thread.id}
            name={thread.name}
            avatarUrl={thread.avatar}
            isGroup={thread.is_group}
            size={38}
          />
          <div className="min-w-0">
            <div className="flex items-center gap-2">
              <h1 className="truncate text-sm font-semibold text-foreground">
                {thread.name || thread.id}
              </h1>
              {thread.is_group && thread.presentation.member_count ? (
                <Badge
                  variant="secondary"
                  className="shrink-0 border-border text-[11px] font-medium text-muted-foreground tabular-nums"
                >
                  {thread.presentation.member_count} thành viên
                </Badge>
              ) : null}
            </div>
            {thread.is_group ? (
              <div className="flex items-center gap-1 text-xs text-muted-foreground">
                <Users className="h-3 w-3 shrink-0" />
                <span className="truncate">Nhóm trò chuyện</span>
              </div>
            ) : isCloudThread(thread) ? (
              <div className="flex items-center gap-1 text-xs text-muted-foreground">
                Lưu trữ đám mây cá nhân
              </div>
            ) : peerPresence.label ? (
              <div
                className={cn(
                  "flex items-center gap-1 text-xs",
                  peerPresence.isOnline ? "font-medium text-online" : "text-muted-foreground",
                )}
              >
                {peerPresence.label}
              </div>
            ) : null}
          </div>
        </Button>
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
    </header>
  );
}
