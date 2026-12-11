import {
  MUTE_DURATION_PRESETS,
  resolveMuteDurationSec,
} from "@/features/threads/utils/mute-presets";
import {
  Archive,
  ArchiveRestore,
  BellOff,
  Check,
  Eye,
  EyeOff,
  MailCheck,
  MailOpen,
  Pin,
  PinOff,
  Tag,
  Trash2,
} from "lucide-react";
import type { AppSettings, ConversationLabel, Thread } from "@/shared/types/ipc.generated";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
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
import { UserAvatar } from "@/shared/ui/user-avatar";
import { formatIpcError, getIpcClient } from "@/shared/api/ipc";
import { ANTI_PEEKING_THREAD_BLUR_CLASS } from "@/shared/domain/anti-peeking";
import { hasVisibleDraftIndicator } from "@/shared/domain/thread-drafts";
import { useChatStore, useContactsStore } from "@/stores";
import {
  DEFAULT_LABEL_COLOR,
  getLabelBadgeForeground,
  isCloudThread,
  isThreadArchived,
  isThreadHidden,
  isThreadMuted,
  isThreadPinned,
  threadMemberCount,
  threadUnreadCount,
} from "@/shared/domain/threads";
import { cn } from "cn";
import { cleanSidebarPreview } from "./use-sidebar-search";

export interface ThreadListRowProps {
  thread: Thread;
  rowSize: number;
  rowStart: number;
  selected: boolean;
  settings: AppSettings | null;
  showTypingIndicator: boolean;
  showOnlineStatus: boolean;
  antiPeekingActive: boolean;
  threadLabel: ConversationLabel | null;
  conversationLabels: ConversationLabel[];
  onSelect: (thread: Thread) => void;
  onTogglePin: (thread: Thread) => void;
  onToggleMute: (thread: Thread, durationSec: number, mute: boolean) => void;
  onToggleArchive: (thread: Thread) => void;
  onToggleHide: (thread: Thread) => void;
  onRequestDelete: (thread: Thread) => void;
  onOpenLabelManager: () => void;
  onShowToast: (message: string) => void;
}

export function ThreadListRow({
  thread: t,
  rowSize,
  rowStart,
  selected,
  settings,
  showTypingIndicator,
  showOnlineStatus,
  antiPeekingActive,
  threadLabel,
  conversationLabels,
  onSelect,
  onTogglePin,
  onToggleMute,
  onToggleArchive,
  onToggleHide,
  onRequestDelete,
  onOpenLabelManager,
  onShowToast,
}: ThreadListRowProps) {
  const muted = settings ? isThreadMuted(t, settings) : false;
  const pinned = isThreadPinned(t, settings);
  const unread = threadUnreadCount(t);
  const hasDot = unread > 0 || t.unread.marked_unread;
  const draft = useChatStore((s) => s.draftsByThread[t.id]);
  const isTyping = useChatStore(
    (s) => showTypingIndicator && (s.typingByThread[t.id]?.length ?? 0) > 0,
  );
  const isOnline = useContactsStore((s) => showOnlineStatus && Boolean(s.userOnlineMap[t.id]?.[0]));
  const showDraft = hasVisibleDraftIndicator(draft);
  const showOnline = !t.is_group && !isCloudThread(t) && isOnline;

  return (
    <ContextMenu>
      <ContextMenuTrigger
        render={
          <Button
            type="button"
            variant="ghost"
            aria-current={selected ? "true" : undefined}
            style={{
              height: rowSize,
              transform: `translateY(${rowStart}px)`,
            }}
            onClick={() => onSelect(t)}
            className={cn(
              "group/thread absolute inset-x-2 top-0 flex w-[calc(100%-1rem)] cursor-pointer items-center justify-start gap-3 rounded-md px-2.5 text-left font-normal transition-colors select-none",
              selected ? "bg-muted text-foreground hover:bg-muted" : "hover:bg-muted/60",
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
          {showOnline ? (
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
            {isTyping ? (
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
                    <span className="font-medium text-destructive">[Nháp]</span> {draft.text.trim()}
                  </>
                ) : (
                  (() => {
                    const cleaned = cleanSidebarPreview(t.preview);
                    return t.presentation.last_outgoing &&
                      !cleaned.startsWith("Bạn:") &&
                      !cleaned.startsWith("You:")
                      ? `Bạn: ${cleaned || "Hình ảnh"}`
                      : t.is_group && t.presentation.last_sender && !cleaned.includes(":")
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
                    color: getLabelBadgeForeground(threadLabel.color || DEFAULT_LABEL_COLOR),
                  }}
                  title={threadLabel.text}
                >
                  <span className="truncate">{threadLabel.text}</span>
                </span>
              ) : null}
              {pinned ? <Pin className="h-3 w-3 text-muted-foreground" aria-hidden="true" /> : null}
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
        <ContextMenuItem onClick={() => onTogglePin(t)}>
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
            void getIpcClient().markThreadUnread(t.id, t.is_group, markUnread);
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
          <ContextMenuItem onClick={() => onToggleMute(t, -1, false)}>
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
                  onClick={() => onToggleMute(t, resolveMuteDurationSec(opt.id), true)}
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
                    void getIpcClient()
                      .setThreadLabel(t.id, t.is_group, assigned ? null : label.id)
                      .catch((err) => onShowToast(`Không thể gắn thẻ: ${formatIpcError(err)}`));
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
                    void getIpcClient()
                      .setThreadLabel(t.id, t.is_group, null)
                      .catch((err) => onShowToast(`Không thể bỏ thẻ: ${formatIpcError(err)}`));
                  }}
                >
                  Bỏ phân loại
                </ContextMenuItem>
              </>
            ) : null}
            {conversationLabels.length > 0 ? <ContextMenuSeparator /> : null}
            <ContextMenuItem onClick={onOpenLabelManager}>Quản lý thẻ phân loại…</ContextMenuItem>
          </ContextMenuSubContent>
        </ContextMenuSub>
        {!isThreadHidden(t, settings) && settings?.archived_chat_status ? (
          <ContextMenuItem onClick={() => onToggleArchive(t)}>
            {isThreadArchived(t, settings) ? (
              <>
                <ArchiveRestore className="h-4 w-4" aria-hidden="true" /> Chuyển sang Ưu tiên
              </>
            ) : (
              <>
                <Archive className="h-4 w-4" aria-hidden="true" /> Chuyển sang Khác
              </>
            )}
          </ContextMenuItem>
        ) : null}
        <ContextMenuItem onClick={() => onToggleHide(t)}>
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
        <ContextMenuItem variant="destructive" onClick={() => onRequestDelete(t)}>
          <Trash2 className="h-4 w-4" aria-hidden="true" /> Xóa hội thoại
        </ContextMenuItem>
      </ContextMenuContent>
    </ContextMenu>
  );
}
