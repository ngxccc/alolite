import {
  Fragment,
  type ReactNode,
  useEffect,
  useRef,
  useState,
  type ClipboardEvent,
  type DragEvent,
  type KeyboardEvent,
  useMemo,
} from "react";
import {
  BarChart3,
  Bold,
  CornerUpLeft,
  IdCard,
  Image,
  Info,
  Italic,
  Landmark,
  Paperclip,
  Send,
  Strikethrough,
  ThumbsUp,
  Underline,
  X,
} from "lucide-react";
import {
  applyComposerFormat,
  type ComposerFormatStyle,
} from "@/features/chat/utils/composer-formatting";
import {
  loadGroupHistory,
  parseLinkPreview,
  pickAndSendAttachment,
  pickAndSendGifFile,
  sendAttachmentBytes,
  sendMessage,
  sendQuote,
  sendGif,
  sendSticker,
  sendTyping,
  suggestComposerStickers,
} from "@/shared/commands";
import { Textarea } from "@/shared/ui/textarea";
import type { Thread } from "@/shared/types/ipc.generated";
import { Alert, AlertDescription } from "@/shared/ui/alert";
import { Button } from "@/shared/ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/shared/ui/tooltip";
import { extractFirstUrl } from "@/shared/utils/text";
import { matchStickerSuggestKeyword } from "@/features/chat/utils/sticker-suggest";
import {
  useAuthStore,
  useBusinessStore,
  useChatStore,
  useMediaCacheStore,
  usePickerCatalogStore,
  useSettingsStore,
} from "@/stores";
import {
  applyMentionSelection,
  buildMentionCandidates,
  findActiveMentionTrigger,
  reconcilePendingMentions,
  toOutgoingMentions,
  type ActiveMentionTrigger,
  type MentionCandidate,
  type PendingComposerMention,
} from "@/features/chat/utils/composer-mentions";
import {
  applyQuickMessageSelection,
  filterQuickMessageCandidates,
  findActiveQuickMessageTrigger,
  type ActiveQuickMessageTrigger,
} from "@/features/chat/utils/composer-quick-messages";
import type { QuickMessageItem } from "@/shared/types/ipc.generated";
import {
  hasRichTextFormatting,
  parseRichTextNodes,
  type RichTextNode,
} from "@/features/chat/utils/rich-text";
import { MentionSuggestionsPopup } from "./mention-suggestions-popup";
import { BankCardDialog } from "./bank-card-dialog";
import { ContactCardDialog } from "./contact-card-dialog";
import { QuickMessageSuggestionsPopup } from "./quick-message-suggestions-popup";
import { CreatePollDialog } from "@/shared/components/create-poll-dialog";
import { StickerPickerPopover, StickerThumb } from "./sticker-picker-popover";

interface ComposerProps {
  thread: Thread;
}

function renderComposerPreviewNodes(nodes: RichTextNode[], keyPrefix: string): ReactNode[] {
  return nodes.map((node, idx) => {
    const key = `${keyPrefix}-${idx}`;
    switch (node.kind) {
      case "text":
        return <Fragment key={key}>{node.text}</Fragment>;
      case "link":
        return (
          <span key={key} className="text-primary underline underline-offset-2">
            {node.text}
          </span>
        );
      case "code":
        return (
          <code key={key} className="rounded bg-muted px-1 py-0.5 text-[0.9em]">
            {node.text}
          </code>
        );
      case "strong":
        return (
          <strong key={key} className="font-bold">
            {renderComposerPreviewNodes(node.children, key)}
          </strong>
        );
      case "em":
        return (
          <em key={key} className="italic">
            {renderComposerPreviewNodes(node.children, key)}
          </em>
        );
      case "underline":
        return (
          <u key={key} className="underline underline-offset-2">
            {renderComposerPreviewNodes(node.children, key)}
          </u>
        );
      case "strike":
        return (
          <s key={key} className="line-through">
            {renderComposerPreviewNodes(node.children, key)}
          </s>
        );
      default: {
        const exhaustive: never = node;
        return exhaustive;
      }
    }
  });
}

export function Composer({ thread }: ComposerProps) {
  const settings = useSettingsStore((s) => s.settings);
  const currentUserUin = useAuthStore((s) => s.uin);
  const replyingTo = useChatStore((s) => s.replyingTo);
  const setReplyingTo = useChatStore((s) => s.setReplyingTo);
  const upsertThreadDraft = useChatStore((s) => s.upsertThreadDraft);
  const clearThreadDraft = useChatStore((s) => s.clearThreadDraft);
  const linkMetadataCache = useMediaCacheStore((s) => s.linkMetadataCache);
  const composerStickerSuggestions = useMediaCacheStore((s) => s.composerStickerSuggestions);
  const stickerSuggestKeywords = useMediaCacheStore((s) => s.stickerSuggestKeywords);
  const stickerSuggestMaxWords = useMediaCacheStore((s) => s.stickerSuggestMaxWords);
  const recordRecentSticker = usePickerCatalogStore((s) => s.recordRecentSticker);
  const setComposerStickerSuggestions = useMediaCacheStore((s) => s.setComposerStickerSuggestions);
  const [initialDraft] = useState(() => useChatStore.getState().draftsByThread[thread.id]);
  const [text, setText] = useState(() => initialDraft?.text ?? "");
  const [pendingMentions, setPendingMentions] = useState<readonly PendingComposerMention[]>(() =>
    initialDraft?.pendingMentions ? [...initialDraft.pendingMentions] : [],
  );
  const [mentionTrigger, setMentionTrigger] = useState<ActiveMentionTrigger | null>(null);
  const [mentionIndex, setMentionIndex] = useState(0);
  const [dismissedTriggerStart, setDismissedTriggerStart] = useState<number | null>(null);
  const quickMessages = useBusinessStore((s) => s.quickMessages);
  const [qmTrigger, setQmTrigger] = useState<ActiveQuickMessageTrigger | null>(null);
  const [qmIndex, setQmIndex] = useState(0);
  const [dismissedQmStart, setDismissedQmStart] = useState<number | null>(null);
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const selectionRef = useRef<{ start: number; end: number }>({ start: 0, end: 0 });
  const requestedRosterRef = useRef<Set<string>>(new Set());
  const [stickerOpen, setStickerOpen] = useState(false);
  const [createPollOpen, setCreatePollOpen] = useState(false);
  const [bankCardOpen, setBankCardOpen] = useState(false);
  const [contactCardOpen, setContactCardOpen] = useState(false);
  const [dismissedLinkFor, setDismissedLinkFor] = useState("");
  const [pendingUpload, setPendingUpload] = useState<{
    fileName: string;
    bytes: Uint8Array;
    previewUrl: string;
  } | null>(null);
  const lastTypingAt = useRef(0);
  const lastSuggestedKeyword = useRef("");

  const isSendLocked =
    thread.is_group &&
    (thread.preview === "Only owner/admins can send messages" ||
      thread.preview === "Chỉ trưởng/phó nhóm mới được gửi tin nhắn" ||
      ("is_locked" in thread && Boolean(thread.is_locked)) ||
      Boolean(
        thread.presentation.group_settings?.lock_send_msg &&
        thread.presentation.creator_id &&
        thread.presentation.creator_id !== currentUserUin &&
        !(thread.presentation.admin_ids ?? []).includes(currentUserUin),
      ));
  const canSuggestMentions = thread.is_group && (settings?.suggest_mentions ?? true);
  const mentionCandidates =
    canSuggestMentions && mentionTrigger && dismissedTriggerStart !== mentionTrigger.start
      ? buildMentionCandidates(thread.presentation.members, currentUserUin, mentionTrigger.query)
      : [];
  const isMentionPopupOpen = mentionCandidates.length > 0;
  const activeMentionIndex =
    mentionCandidates.length > 0 ? Math.min(mentionIndex, mentionCandidates.length - 1) : 0;
  const canSuggestQuickMessages =
    (settings?.quick_messages_enabled ?? true) && quickMessages.length > 0;
  const qmCandidates =
    !isMentionPopupOpen &&
    canSuggestQuickMessages &&
    qmTrigger &&
    dismissedQmStart !== qmTrigger.start
      ? filterQuickMessageCandidates(quickMessages, qmTrigger.query)
      : [];
  const isQmPopupOpen = qmCandidates.length > 0;
  const activeQmIndex = qmCandidates.length > 0 ? Math.min(qmIndex, qmCandidates.length - 1) : 0;

  useEffect(() => {
    const previewUrl = pendingUpload?.previewUrl;
    if (!previewUrl) return;
    return () => {
      URL.revokeObjectURL(previewUrl);
    };
  }, [pendingUpload?.previewUrl]);

  useEffect(() => {
    selectionRef.current = { start: 0, end: 0 };
    setMentionTrigger(null);
    setMentionIndex(0);
    setDismissedTriggerStart(null);
    setQmTrigger(null);
    setQmIndex(0);
    setDismissedQmStart(null);
    setCreatePollOpen(false);
  }, [thread.id]);

  useEffect(() => {
    upsertThreadDraft(thread.id, {
      text,
      replyToId: replyingTo?.id ?? null,
      replyTo: replyingTo,
      pendingMentions,
    });
  }, [thread.id, text, pendingMentions, replyingTo, upsertThreadDraft]);

  useEffect(() => {
    if (!replyingTo || isSendLocked) return;
    // Defer with rAF so Base UI ContextMenu close-focus restoration does not steal focus back.
    const frameId = requestAnimationFrame(() => {
      textareaRef.current?.focus();
    });
    return () => cancelAnimationFrame(frameId);
  }, [replyingTo, isSendLocked]);

  useEffect(() => {
    if (
      canSuggestMentions &&
      mentionTrigger &&
      thread.presentation.members.length === 0 &&
      !requestedRosterRef.current.has(thread.id)
    ) {
      requestedRosterRef.current.add(thread.id);
      void loadGroupHistory(thread.id, true, thread.messages.length, false);
    }
  }, [
    canSuggestMentions,
    mentionTrigger,
    thread.id,
    thread.messages.length,
    thread.presentation.members.length,
  ]);

  const firstUrl = extractFirstUrl(text);
  const linkPreview =
    firstUrl && firstUrl !== dismissedLinkFor ? linkMetadataCache[firstUrl] : undefined;

  useEffect(() => {
    if (!firstUrl || linkMetadataCache[firstUrl]) return;
    const t = window.setTimeout(() => {
      void parseLinkPreview(firstUrl);
    }, 220);
    return () => window.clearTimeout(t);
  }, [firstUrl, linkMetadataCache]);

  const stickerKeywordSet = useMemo(
    () => new Set(stickerSuggestKeywords),
    [stickerSuggestKeywords],
  );

  useEffect(() => {
    lastSuggestedKeyword.current = "";
    setComposerStickerSuggestions([]);
  }, [thread.id, setComposerStickerSuggestions]);

  useEffect(() => {
    if (!settings?.suggest_stickers_while_typing) {
      if (lastSuggestedKeyword.current) {
        lastSuggestedKeyword.current = "";
        setComposerStickerSuggestions([]);
      }
      return;
    }
    const matched = matchStickerSuggestKeyword(text, stickerKeywordSet, stickerSuggestMaxWords);
    if (!matched) {
      if (lastSuggestedKeyword.current) {
        lastSuggestedKeyword.current = "";
        setComposerStickerSuggestions([]);
      }
      return;
    }
    if (matched === lastSuggestedKeyword.current) return;
    const t = window.setTimeout(() => {
      lastSuggestedKeyword.current = matched;
      void suggestComposerStickers(matched);
    }, 260);
    return () => window.clearTimeout(t);
  }, [
    text,
    settings?.suggest_stickers_while_typing,
    stickerKeywordSet,
    stickerSuggestMaxWords,
    setComposerStickerSuggestions,
  ]);

  const sendNow = async () => {
    const clean = text.trim();
    const outgoingMentions = thread.is_group ? toOutgoingMentions(text, pendingMentions) : [];
    if (pendingUpload) {
      const { fileName, bytes } = pendingUpload;
      const quoted = replyingTo;
      setPendingUpload(null);
      setText("");
      setPendingMentions([]);
      setMentionTrigger(null);
      setMentionIndex(0);
      setDismissedTriggerStart(null);
      setQmTrigger(null);
      setQmIndex(0);
      setDismissedQmStart(null);
      if (quoted) {
        setReplyingTo(null);
      }
      clearThreadDraft(thread.id);
      if (quoted) {
        await sendQuote(
          thread.id,
          clean || `[Tệp đính kèm: ${fileName}]`,
          quoted,
          thread.is_group,
          clean ? outgoingMentions : [],
        );
        await sendAttachmentBytes(thread.id, thread.is_group, fileName, Array.from(bytes), "");
      } else {
        await sendAttachmentBytes(thread.id, thread.is_group, fileName, Array.from(bytes), clean);
      }
      return;
    }
    if (!clean) return;
    setText("");
    setPendingMentions([]);
    setMentionTrigger(null);
    setMentionIndex(0);
    setDismissedTriggerStart(null);
    setQmTrigger(null);
    setQmIndex(0);
    setDismissedQmStart(null);
    clearThreadDraft(thread.id);
    if (replyingTo) {
      const quoted = replyingTo;
      setReplyingTo(null);
      await sendQuote(thread.id, clean, quoted, thread.is_group, outgoingMentions);
    } else {
      await sendMessage(thread.id, clean, thread.is_group, outgoingMentions);
    }
  };

  const syncMentionTrigger = (val: string, caret: number) => {
    if (canSuggestMentions) {
      const nextTrigger = findActiveMentionTrigger(val, caret);
      setMentionTrigger(nextTrigger);
      setMentionIndex(0);
      if (!nextTrigger || nextTrigger.start !== dismissedTriggerStart) {
        setDismissedTriggerStart(null);
      }
    } else {
      setMentionTrigger(null);
    }
    const nextQm = canSuggestQuickMessages ? findActiveQuickMessageTrigger(val, caret) : null;
    setQmTrigger(nextQm);
    setQmIndex(0);
    if (!nextQm || nextQm.start !== dismissedQmStart) {
      setDismissedQmStart(null);
    }
  };

  const handleSelectQuickMessage = (item: QuickMessageItem) => {
    if (!qmTrigger) return;
    const result = applyQuickMessageSelection(text, qmTrigger, item);
    setPendingMentions((prev) => reconcilePendingMentions(text, result.text, prev));
    setText(result.text);
    setQmTrigger(null);
    setQmIndex(0);
    setDismissedQmStart(null);
    window.requestAnimationFrame(() => {
      const el = textareaRef.current;
      if (el) {
        el.focus();
        el.setSelectionRange(result.caret, result.caret);
      }
    });
  };

  const syncSelection = (el: HTMLTextAreaElement) => {
    selectionRef.current = {
      start: el.selectionStart,
      end: el.selectionEnd,
    };
  };

  const applyFormat = (style: ComposerFormatStyle) => {
    const el = textareaRef.current;
    const isFocused = el !== null && document.activeElement === el;
    const start = isFocused ? el.selectionStart : selectionRef.current.start;
    const end = isFocused ? el.selectionEnd : selectionRef.current.end;
    const result = applyComposerFormat(text, start, end, style);
    selectionRef.current = { start: result.selectionStart, end: result.selectionEnd };
    setPendingMentions((prev) => reconcilePendingMentions(text, result.text, prev));
    setText(result.text);
    syncMentionTrigger(result.text, result.selectionEnd);
    window.requestAnimationFrame(() => {
      const target = textareaRef.current;
      if (target) {
        target.focus();
        target.setSelectionRange(result.selectionStart, result.selectionEnd);
      }
    });
  };

  const handleSelectMention = (candidate: MentionCandidate) => {
    if (!mentionTrigger) return;
    const result = applyMentionSelection(text, mentionTrigger, candidate, pendingMentions);
    setText(result.text);
    setPendingMentions(result.mentions);
    setMentionTrigger(null);
    setMentionIndex(0);
    setDismissedTriggerStart(null);
    window.requestAnimationFrame(() => {
      const el = textareaRef.current;
      if (el) {
        el.focus();
        el.setSelectionRange(result.caret, result.caret);
      }
    });
  };

  const handleKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (isMentionPopupOpen) {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        setMentionIndex((prev) => (prev + 1) % mentionCandidates.length);
        return;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        setMentionIndex((prev) => (prev - 1 + mentionCandidates.length) % mentionCandidates.length);
        return;
      }
      if (e.key === "Enter" || e.key === "Tab") {
        const chosen = mentionCandidates[activeMentionIndex];
        if (chosen) {
          e.preventDefault();
          handleSelectMention(chosen);
          return;
        }
      }
      if (e.key === "Escape") {
        e.preventDefault();
        if (mentionTrigger) {
          setDismissedTriggerStart(mentionTrigger.start);
        }
        setMentionTrigger(null);
        return;
      }
    }

    if (isQmPopupOpen) {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        setQmIndex((prev) => (prev + 1) % qmCandidates.length);
        return;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        setQmIndex((prev) => (prev - 1 + qmCandidates.length) % qmCandidates.length);
        return;
      }
      if (e.key === "Enter" || e.key === "Tab") {
        const chosen = qmCandidates[activeQmIndex];
        if (chosen) {
          e.preventDefault();
          handleSelectQuickMessage(chosen);
          return;
        }
      }
      if (e.key === "Escape") {
        e.preventDefault();
        if (qmTrigger) {
          setDismissedQmStart(qmTrigger.start);
        }
        setQmTrigger(null);
        return;
      }
    }

    if ((e.ctrlKey || e.metaKey) && !e.altKey) {
      const lower = e.key.toLowerCase();
      if (!e.shiftKey && (lower === "b" || lower === "i" || lower === "u")) {
        e.preventDefault();
        applyFormat(lower === "b" ? "bold" : lower === "i" ? "italic" : "underline");
        return;
      }
      if (e.shiftKey && lower === "x") {
        e.preventDefault();
        applyFormat("strike");
        return;
      }
    }

    const cmdEnterOnly = settings?.send_message_key === "cmd_enter";
    if (e.key === "Enter") {
      if (cmdEnterOnly && (e.ctrlKey || e.metaKey)) {
        e.preventDefault();
        void sendNow();
      } else if (!cmdEnterOnly && !e.shiftKey) {
        e.preventDefault();
        void sendNow();
      }
    }
  };

  const handleTextChange = (val: string, caret: number) => {
    setPendingMentions((prev) => reconcilePendingMentions(text, val, prev));
    setText(val);
    syncMentionTrigger(val, caret);
    if (!settings?.block_typing) {
      const now = Date.now();
      if (now - lastTypingAt.current > 3500 && val.trim().length > 0) {
        lastTypingAt.current = now;
        void sendTyping(thread.id, thread.is_group);
      }
    }
  };

  const handlePaste = async (e: ClipboardEvent<HTMLTextAreaElement>) => {
    const items = e.clipboardData.items;
    for (const item of Array.from(items)) {
      if (item.kind === "file") {
        const file = item.getAsFile();
        if (file) {
          e.preventDefault();
          const buf = new Uint8Array(await file.arrayBuffer());
          setPendingUpload({
            fileName: file.name || `clipboard_${Date.now()}.png`,
            bytes: buf,
            previewUrl: URL.createObjectURL(file),
          });
          return;
        }
      }
    }
  };

  const handleDrop = async (e: DragEvent<HTMLDivElement>) => {
    e.preventDefault();
    const file = e.dataTransfer.files.item(0);
    if (!file) return;
    const buf = new Uint8Array(await file.arrayBuffer());
    setPendingUpload({
      fileName: file.name || `drop_${Date.now()}`,
      bytes: buf,
      previewUrl: file.type.startsWith("image/") ? URL.createObjectURL(file) : "",
    });
  };

  const pickAndUpload = async (imagesOnly: boolean) => {
    const sent = await pickAndSendAttachment(thread.id, thread.is_group, imagesOnly, text.trim());
    if (sent) {
      setText("");
      setPendingMentions([]);
      setQmTrigger(null);
      setQmIndex(0);
      setDismissedQmStart(null);
      clearThreadDraft(thread.id);
    }
  };

  const handlePickEmoji = (emoji: string) => {
    const el = textareaRef.current;
    const start = el?.selectionStart ?? text.length;
    const end = el?.selectionEnd ?? text.length;
    const nextText = `${text.slice(0, start)}${emoji}${text.slice(end)}`;
    const nextCaret = start + emoji.length;
    setPendingMentions((prev) => reconcilePendingMentions(text, nextText, prev));
    setText(nextText);
    syncMentionTrigger(nextText, nextCaret);
    window.requestAnimationFrame(() => {
      const target = textareaRef.current;
      if (target) {
        target.focus();
        target.setSelectionRange(nextCaret, nextCaret);
      }
    });
  };

  if (isSendLocked) {
    return (
      <Alert className="flex h-14 shrink-0 items-center justify-center rounded-none border-0 border-t border-border bg-sidebar px-4 text-muted-foreground">
        <Info className="h-4.5 w-4.5 shrink-0" aria-hidden="true" />
        <AlertDescription className="text-muted-foreground">
          Chỉ <span className="font-semibold text-primary">trưởng/phó nhóm</span> mới được gửi tin
          nhắn vào nhóm này.
        </AlertDescription>
      </Alert>
    );
  }

  return (
    <div
      onDragOver={(e) => e.preventDefault()}
      onDrop={(e) => void handleDrop(e)}
      className="relative flex shrink-0 flex-col border-t border-border bg-sidebar px-4 py-1.5"
    >
      {isMentionPopupOpen ? (
        <MentionSuggestionsPopup
          candidates={mentionCandidates}
          activeIndex={activeMentionIndex}
          onHoverIndex={setMentionIndex}
          onSelect={handleSelectMention}
        />
      ) : isQmPopupOpen ? (
        <QuickMessageSuggestionsPopup
          candidates={qmCandidates}
          activeIndex={activeQmIndex}
          onHoverIndex={setQmIndex}
          onSelect={handleSelectQuickMessage}
        />
      ) : null}
      {composerStickerSuggestions.length > 0 && text.trim().length >= 2 ? (
        <div className="flex gap-1.5 overflow-x-auto pb-1">
          {composerStickerSuggestions.slice(0, 8).map((item) => (
            <div key={`sug_${item.cate_id}_${item.sticker_id}`} className="w-16 shrink-0">
              <StickerThumb
                item={item}
                onPick={() => {
                  recordRecentSticker(item);
                  void sendSticker(
                    thread.id,
                    item.sticker_id,
                    item.cate_id,
                    item.sticker_type,
                    thread.is_group,
                  );
                  setText("");
                  setPendingMentions([]);
                  setQmTrigger(null);
                  setQmIndex(0);
                  setDismissedQmStart(null);
                  clearThreadDraft(thread.id);
                }}
              />
            </div>
          ))}
        </div>
      ) : null}

      {firstUrl && firstUrl !== dismissedLinkFor ? (
        <div className="mb-1 flex items-center justify-between rounded-lg border border-border bg-muted/60 px-2.5 py-1.5 text-xs">
          <div className="min-w-0">
            <div className="truncate font-bold text-foreground">
              {linkPreview?.title ?? "Đang tải xem trước liên kết…"}
            </div>
            <div className="truncate text-xs text-muted-foreground">
              {linkPreview?.desc ?? firstUrl}
            </div>
          </div>
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label="Đóng xem trước liên kết"
            onClick={() => setDismissedLinkFor(firstUrl)}
          >
            <X className="h-3.5 w-3.5" aria-hidden="true" />
          </Button>
        </div>
      ) : null}

      {replyingTo ? (
        <div className="mb-1 flex items-center justify-between gap-3 rounded-md border border-border bg-muted/40 px-3 py-2 text-xs">
          <div className="flex min-w-0 items-center gap-2">
            <CornerUpLeft className="h-3.5 w-3.5 shrink-0 text-foreground" />
            <div className="h-7 w-0.5 shrink-0 rounded-full bg-primary" />
            <div className="min-w-0">
              <div className="font-semibold text-foreground">Đang trả lời {replyingTo.sender}</div>
              <div className="truncate text-muted-foreground">{replyingTo.text}</div>
            </div>
          </div>
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label="Hủy trả lời"
            onClick={() => setReplyingTo(null)}
          >
            <X className="h-3.5 w-3.5" aria-hidden="true" />
          </Button>
        </div>
      ) : null}

      {pendingUpload ? (
        <div className="mb-1 flex items-center justify-between rounded-lg border border-border bg-muted/60 px-2.5 py-1.5">
          <div className="flex items-center gap-2.5">
            {pendingUpload.previewUrl ? (
              <img
                src={pendingUpload.previewUrl}
                alt={pendingUpload.fileName}
                className="h-10 w-10 rounded-md object-cover"
              />
            ) : null}
            <span className="text-xs font-semibold text-foreground">{pendingUpload.fileName}</span>
          </div>
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label="Xóa tệp đính kèm"
            onClick={() => setPendingUpload(null)}
          >
            <X className="h-3.5 w-3.5" aria-hidden="true" />
          </Button>
        </div>
      ) : null}

      <div className="flex items-center text-muted-foreground">
        <StickerPickerPopover
          open={stickerOpen}
          onOpenChange={setStickerOpen}
          onPickSticker={(item) => {
            void sendSticker(
              thread.id,
              item.sticker_id,
              item.cate_id,
              item.sticker_type,
              thread.is_group,
            );
          }}
          onPickEmoji={handlePickEmoji}
          onPickGif={(gif) => {
            void sendGif(thread.id, gif, thread.is_group);
          }}
          onPickGifFile={() => {
            setStickerOpen(false);
            void pickAndSendGifFile(thread.id, thread.is_group);
          }}
        />

        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                type="button"
                variant="ghost"
                size="icon-lg"
                aria-label="Gửi hình ảnh"
                className="flex h-10 w-10 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition hover:bg-accent hover:text-foreground"
                onClick={() => void pickAndUpload(true)}
              >
                <Image className="size-5.5" strokeWidth={1.65} aria-hidden="true" />
              </Button>
            }
          />
          <TooltipContent>Gửi hình ảnh</TooltipContent>
        </Tooltip>

        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                type="button"
                variant="ghost"
                size="icon-lg"
                aria-label="Đính kèm tập tin"
                className="flex h-10 w-10 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition hover:bg-accent hover:text-foreground"
                onClick={() => void pickAndUpload(false)}
              >
                <Paperclip className="size-5.5" strokeWidth={1.65} aria-hidden="true" />
              </Button>
            }
          />
          <TooltipContent>Đính kèm tập tin</TooltipContent>
        </Tooltip>

        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                type="button"
                variant="ghost"
                size="icon-lg"
                aria-label="Gửi danh thiếp"
                className="flex h-10 w-10 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition hover:bg-accent hover:text-foreground"
                onClick={() => setContactCardOpen(true)}
              >
                <IdCard className="size-5.5" strokeWidth={1.65} aria-hidden="true" />
              </Button>
            }
          />
          <TooltipContent>Gửi danh thiếp</TooltipContent>
        </Tooltip>

        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                type="button"
                variant="ghost"
                size="icon-lg"
                aria-label="Gửi thẻ ngân hàng"
                className="flex h-10 w-10 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition hover:bg-accent hover:text-foreground"
                onClick={() => setBankCardOpen(true)}
              >
                <Landmark className="size-5.5" strokeWidth={1.65} aria-hidden="true" />
              </Button>
            }
          />
          <TooltipContent>Gửi thẻ ngân hàng</TooltipContent>
        </Tooltip>

        {thread.is_group ? (
          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-lg"
                  aria-label="Tạo bình chọn"
                  className="flex h-10 w-10 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition hover:bg-accent hover:text-foreground"
                  onClick={() => setCreatePollOpen(true)}
                >
                  <BarChart3 className="size-5.5" strokeWidth={1.65} aria-hidden="true" />
                </Button>
              }
            />
            <TooltipContent>Tạo bình chọn</TooltipContent>
          </Tooltip>
        ) : null}

        <div className="mx-1 h-4 w-px bg-border" aria-hidden="true" />

        {(
          [
            { style: "bold", label: "In đậm (Ctrl/Cmd+B)", Icon: Bold },
            { style: "italic", label: "In nghiêng (Ctrl/Cmd+I)", Icon: Italic },
            { style: "underline", label: "Gạch chân (Ctrl/Cmd+U)", Icon: Underline },
            { style: "strike", label: "Gạch ngang (Ctrl/Cmd+Shift+X)", Icon: Strikethrough },
          ] as const
        ).map(({ style, label, Icon }) => (
          <Tooltip key={style}>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  aria-label={label}
                  className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition hover:bg-accent hover:text-foreground"
                  onMouseDown={(e) => e.preventDefault()}
                  onClick={() => applyFormat(style)}
                >
                  <Icon className="size-4" strokeWidth={1.75} aria-hidden="true" />
                </Button>
              }
            />
            <TooltipContent>{label}</TooltipContent>
          </Tooltip>
        ))}
      </div>

      {hasRichTextFormatting(text) ? (
        <div className="mx-2 mb-1 flex items-baseline gap-2 rounded-md border border-border/60 bg-muted/40 px-2.5 py-1.5 text-sm text-foreground">
          <span className="shrink-0 text-[11px] font-medium text-muted-foreground select-none">
            Xem trước
          </span>
          <div className="min-w-0 flex-1 wrap-anywhere whitespace-pre-wrap">
            {renderComposerPreviewNodes(parseRichTextNodes(text), "preview")}
          </div>
        </div>
      ) : null}

      <div className="flex items-center gap-2 rounded-md pt-0.5">
        <Textarea
          ref={textareaRef}
          aria-label={`Nhập tin nhắn tới ${thread.name || thread.id}`}
          rows={1}
          value={text}
          onChange={(e) => {
            syncSelection(e.currentTarget);
            handleTextChange(e.target.value, e.target.selectionStart);
          }}
          onSelect={(e) => syncSelection(e.currentTarget)}
          onClick={(e) => {
            syncSelection(e.currentTarget);
            syncMentionTrigger(text, e.currentTarget.selectionStart);
          }}
          onKeyUp={(e) => {
            if (
              e.key === "ArrowLeft" ||
              e.key === "ArrowRight" ||
              e.key === "Home" ||
              e.key === "End"
            ) {
              syncMentionTrigger(text, e.currentTarget.selectionStart);
            }
          }}
          onKeyDown={handleKeyDown}
          onPaste={(e) => void handlePaste(e)}
          placeholder={
            thread.is_group
              ? `@, Nhập tin nhắn tới ${thread.name || thread.id}`
              : `Nhập tin nhắn tới ${thread.name || thread.id}`
          }
          // hygiene-allow: parent-focus-within
          className="max-h-28 min-h-9.5 flex-1 resize-none border-0 bg-transparent px-2 py-1.5 text-base text-foreground shadow-none select-text placeholder:text-muted-foreground/60 focus-visible:ring-0 dark:bg-transparent"
        />
        <div className="flex shrink-0 items-center gap-1 pr-1">
          {text.trim() || pendingUpload ? (
            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    variant="default"
                    size="icon"
                    aria-label="Gửi tin nhắn"
                    onClick={() => void sendNow()}
                    className="h-9 w-9 cursor-pointer rounded-full shadow-xs"
                  >
                    <Send className="size-4.5" aria-hidden="true" />
                  </Button>
                }
              />
              <TooltipContent>Gửi tin nhắn</TooltipContent>
            </Tooltip>
          ) : (
            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-lg"
                    aria-label="Gửi Like nhanh"
                    onClick={() => void sendMessage(thread.id, "👍", thread.is_group)}
                    className="flex h-9 w-9 cursor-pointer items-center justify-center rounded-full text-warning transition hover:scale-110 hover:bg-transparent active:scale-95"
                  >
                    <ThumbsUp className="size-5.5 fill-warning" aria-hidden="true" />
                  </Button>
                }
              />
              <TooltipContent>Gửi Like nhanh</TooltipContent>
            </Tooltip>
          )}
        </div>
      </div>

      {thread.is_group ? (
        <CreatePollDialog
          open={createPollOpen}
          onOpenChange={setCreatePollOpen}
          groupId={thread.id}
          groupName={thread.name}
        />
      ) : null}

      <BankCardDialog
        open={bankCardOpen}
        onOpenChange={setBankCardOpen}
        threadId={thread.id}
        isGroup={thread.is_group}
        threadName={thread.name || thread.id}
      />

      <ContactCardDialog
        open={contactCardOpen}
        onOpenChange={setContactCardOpen}
        threadId={thread.id}
        isGroup={thread.is_group}
        threadName={thread.name || thread.id}
      />
    </div>
  );
}
