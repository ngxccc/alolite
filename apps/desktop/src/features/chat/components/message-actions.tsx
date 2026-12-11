import { isSelectableMessage } from "@/features/chat/utils/multi-select";
import { isOaMessage } from "@/shared/domain/messages";
import { useState } from "react";
import {
  CheckSquare,
  Copy,
  CornerUpLeft,
  Eye,
  Forward,
  Pin,
  PinOff,
  RotateCcw,
  ShieldAlert,
  SmilePlus,
  Star,
  Trash2,
  Undo2,
} from "lucide-react";
import { getIpcClient } from "@/shared/api/ipc";
import { canPinThreadMessage, isMessagePinnedInThread } from "@/shared/domain/board";
import { isRecalledMessage, RECALLED_PLACEHOLDER } from "@/shared/domain/messages";
import { canAdminDeleteMessage } from "@/shared/domain/threads";
import type { ChatMessage, Thread } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import {
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuSeparator,
} from "@/shared/ui/context-menu";
import { cn } from "cn";
import {
  useAuthStore,
  useChatStore,
  useSettingsStore,
  useUIStore,
  pinMessage,
  unpinMessage,
} from "@/stores";
import { useBoardStore } from "@/stores/use-board-store";
import {
  CATEGORY_ICONS,
  EMOJI_CATEGORIES,
  PINNED_REACTIONS,
  REACTION_LIST,
} from "../constants/emojis";
import { ReactionBadge } from "./message-reactions";

interface MessageContextMenuProps {
  msg: ChatMessage;
  msgKey: string;
  thread: Thread;
  onSelectReaction: (emoji: string) => void;
  onViewSeenStatus?: () => void;
}

export function MessageContextMenu({
  msg,
  msgKey,
  thread,
  onSelectReaction,
  onViewSeenStatus,
}: MessageContextMenuProps) {
  const currentUserId = useAuthStore((s) => s.uin);
  const setReplyingTo = useChatStore((s) => s.setReplyingTo);
  const setForwardMsg = useChatStore((s) => s.setForwardMsg);
  const enterSelectionMode = useChatStore((s) => s.enterSelectionMode);
  const toggleLocalStar = useChatStore((s) => s.toggleLocalStar);
  const showToast = useUIStore((s) => s.showToast);
  const preserveRecalledMessages = useSettingsStore(
    (s) => s.settings?.preserve_recalled_messages ?? true,
  );
  const isRecalled = isRecalledMessage(msg);
  const canCopyText =
    (!isRecalled || preserveRecalledMessages) &&
    Boolean(msg.text.trim() && msg.text.trim() !== RECALLED_PLACEHOLDER);
  const showAdminDelete = canAdminDeleteMessage(thread, currentUserId, msg);
  const boardPending = useBoardStore((s) => Boolean(s.pendingByScope[thread.id]));
  const canPin = canPinThreadMessage(thread, msg, currentUserId);
  const isPinned = isMessagePinnedInThread(thread, msg);
  const handleTogglePin = () => {
    if (boardPending) return;
    if (isPinned) {
      void unpinMessage(thread.id, thread.is_group, msg).catch(() => undefined);
    } else if (canPin) {
      void pinMessage(thread.id, thread.is_group, msg).catch(() => undefined);
    }
  };
  const handleCopy = () => {
    if (!canCopyText || typeof navigator === "undefined") return;
    void navigator.clipboard
      .writeText(msg.text)
      .then(() => {
        showToast("Đã sao chép tin nhắn", "info");
      })
      .catch(() => {
        showToast("Không thể sao chép tin nhắn", "error");
      });
  };
  const [showAllEmojis, setShowAllEmojis] = useState(false);
  const [category, setCategory] = useState<string>("Smileys");

  const categoryEmojis = EMOJI_CATEGORIES[category] ?? [];

  return (
    <ContextMenuContent className={showAllEmojis && !isRecalled ? "w-75" : undefined}>
      {!isRecalled ? (
        <>
          {!showAllEmojis ? (
            <div className="flex items-center gap-1 px-1.5 py-1">
              {REACTION_LIST.map((r) => (
                <Button
                  key={r.key}
                  type="button"
                  tabIndex={-1}
                  variant="ghost"
                  size="icon-sm"
                  aria-label={`Thả cảm xúc ${r.label}`}
                  title={r.label}
                  onClick={() => onSelectReaction(r.emoji)}
                  className="flex h-7 w-7 cursor-pointer items-center justify-center rounded-md transition-transform hover:scale-120 hover:bg-accent"
                >
                  <ReactionBadge raw={r.emoji} />
                </Button>
              ))}
              <Button
                type="button"
                tabIndex={-1}
                variant="ghost"
                size="icon-sm"
                aria-label="Thêm biểu tượng cảm xúc"
                title="Thêm biểu tượng cảm xúc"
                onClick={(e) => {
                  e.preventDefault();
                  e.stopPropagation();
                  setShowAllEmojis(true);
                }}
                className="flex h-7 w-7 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
              >
                <SmilePlus className="h-4 w-4" />
              </Button>
            </div>
          ) : (
            <div className="space-y-2 p-2">
              <div className="flex items-center justify-between border-b border-border pb-1 text-xs text-muted-foreground">
                <span className="font-medium text-foreground">Ghim & Phổ biến</span>
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-xs"
                  aria-label="Thu gọn"
                  title="Thu gọn"
                  onClick={(e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    setShowAllEmojis(false);
                  }}
                  className="flex h-6 w-6 cursor-pointer items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground"
                >
                  <Undo2 className="h-3.5 w-3.5" />
                </Button>
              </div>
              <div className="flex flex-wrap gap-1">
                {PINNED_REACTIONS.map((em) => (
                  <Button
                    key={`pin_${em}`}
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    aria-label={`Thả cảm xúc ${em}`}
                    onClick={() => onSelectReaction(em)}
                    className="flex h-7 w-7 cursor-pointer items-center justify-center rounded text-base transition-transform hover:scale-120 hover:bg-accent"
                  >
                    {em}
                  </Button>
                ))}
              </div>
              <div className="no-scrollbar flex items-center gap-0.5 overflow-x-auto border-t border-border pt-1">
                {Object.keys(EMOJI_CATEGORIES).map((catName) => (
                  <Button
                    key={catName}
                    type="button"
                    variant="ghost"
                    size="icon-xs"
                    aria-label={`Danh mục ${catName}`}
                    title={catName}
                    onClick={(e) => {
                      e.preventDefault();
                      e.stopPropagation();
                      setCategory(catName);
                    }}
                    className={cn(
                      "flex h-6 w-6 shrink-0 cursor-pointer items-center justify-center rounded text-sm transition-colors",
                      category === catName
                        ? "bg-accent font-bold text-accent-foreground"
                        : "text-muted-foreground hover:bg-muted",
                    )}
                  >
                    {CATEGORY_ICONS[catName] ?? "😀"}
                  </Button>
                ))}
              </div>
              <div className="grid max-h-44 grid-cols-8 gap-1 overflow-y-auto pr-1">
                {categoryEmojis.map((em, idx) => (
                  <Button
                    key={`${category}_${em}_${idx}`}
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    aria-label={`Thả cảm xúc ${em}`}
                    onClick={() => onSelectReaction(em)}
                    className="flex h-7 w-7 cursor-pointer items-center justify-center rounded text-base transition-transform hover:scale-120 hover:bg-accent"
                  >
                    {em}
                  </Button>
                ))}
              </div>
            </div>
          )}
          <ContextMenuSeparator />
          <ContextMenuItem onClick={() => setReplyingTo(msg)}>
            <CornerUpLeft className="h-4 w-4" aria-hidden="true" /> Trả lời
          </ContextMenuItem>
          {!isOaMessage(msg) ? (
            <ContextMenuItem onClick={() => setForwardMsg(msg)}>
              <Forward className="h-4 w-4" aria-hidden="true" /> Chuyển tiếp
            </ContextMenuItem>
          ) : null}
          {msg.is_outgoing && onViewSeenStatus ? (
            <ContextMenuItem onClick={onViewSeenStatus}>
              <Eye className="h-4 w-4" aria-hidden="true" /> Xem trạng thái đã xem
            </ContextMenuItem>
          ) : null}
        </>
      ) : null}
      {canCopyText ? (
        <ContextMenuItem onClick={handleCopy}>
          <Copy className="h-4 w-4" aria-hidden="true" /> Sao chép
        </ContextMenuItem>
      ) : null}
      {isSelectableMessage(msg, { preserveRecalledMessages }) ? (
        <ContextMenuItem onClick={() => enterSelectionMode(msgKey)}>
          <CheckSquare className="h-4 w-4" aria-hidden="true" /> Chọn nhiều tin
        </ContextMenuItem>
      ) : null}
      <ContextMenuItem onClick={() => toggleLocalStar(thread.id, msg.id)}>
        <Star className={cn("h-4 w-4", msg.is_starred && "text-warning")} aria-hidden="true" />
        {msg.is_starred ? "Bỏ gắn sao" : "Gắn sao"}
      </ContextMenuItem>
      {canPin || isPinned ? (
        <ContextMenuItem disabled={boardPending} onClick={handleTogglePin}>
          {isPinned ? (
            <PinOff className="h-4 w-4 text-primary" aria-hidden="true" />
          ) : (
            <Pin className="h-4 w-4" aria-hidden="true" />
          )}
          {isPinned ? "Bỏ ghim tin nhắn" : "Ghim tin nhắn"}
        </ContextMenuItem>
      ) : null}
      {msg.is_outgoing && !isRecalled ? (
        <ContextMenuItem
          onClick={() => void getIpcClient().recallMessage(thread.id, thread.is_group, msg)}
        >
          <RotateCcw className="h-4 w-4" aria-hidden="true" /> Thu hồi tin nhắn
        </ContextMenuItem>
      ) : null}
      <ContextMenuSeparator />
      {showAdminDelete ? (
        <ContextMenuItem
          variant="destructive"
          onClick={() => {
            void getIpcClient()
              .deleteMessage(thread.id, thread.is_group, msg, "GroupAdmin")
              .catch(() => undefined);
          }}
        >
          <ShieldAlert className="h-4 w-4" aria-hidden="true" /> Xóa với quyền quản trị
        </ContextMenuItem>
      ) : null}
      <ContextMenuItem
        variant="destructive"
        onClick={() => {
          void getIpcClient()
            .deleteForMe(thread.id, thread.is_group, msg)
            .catch(() => undefined);
        }}
      >
        <Trash2 className="h-4 w-4" aria-hidden="true" /> Xóa chỉ ở phía tôi
      </ContextMenuItem>
    </ContextMenuContent>
  );
}
