import { type DragEvent, useEffect, useMemo, useRef, useState } from "react";
import { Extension } from "@tiptap/core";
import { EditorContent, useEditor } from "@tiptap/react";
import { StarterKit } from "@tiptap/starter-kit";
import { Placeholder } from "@tiptap/extension-placeholder";
import { Color, FontSize, TextStyle } from "@tiptap/extension-text-style";
import {
  ALargeSmall,
  BarChart3,
  Baseline,
  Bold,
  Camera,
  CornerUpLeft,
  Eraser,
  IdCard,
  Image,
  IndentDecrease,
  IndentIncrease,
  Info,
  Italic,
  Landmark,
  List,
  ListOrdered,
  Maximize2,
  Minimize2,
  Paperclip,
  Pencil,
  Redo2,
  Send,
  Strikethrough,
  ThumbsUp,
  Underline,
  Undo2,
  X,
} from "lucide-react";
import {
  plainRangeToPmRange,
  richTextToTiptapJson,
  serializeTiptapJson,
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
import type { Thread } from "@/shared/types/ipc.generated";
import { Alert, AlertDescription } from "@/shared/ui/alert";
import { Button } from "@/shared/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "@/shared/ui/popover";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/shared/ui/tooltip";
import { extractFirstUrl } from "@/shared/utils/text";
import { matchStickerSuggestKeyword } from "@/features/chat/utils/sticker-suggest";
import {
  triggerRegionScreenshot,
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
import { MentionSuggestionsPopup } from "./mention-suggestions-popup";
import { BankCardDialog } from "./bank-card-dialog";
import { ContactCardDialog } from "./contact-card-dialog";
import { QuickMessageSuggestionsPopup } from "./quick-message-suggestions-popup";
import { AnnotationEditorModal } from "./annotation-editor-modal";
import { CreatePollDialog } from "@/shared/components/create-poll-dialog";
import { StickerPickerPopover, StickerThumb } from "./sticker-picker-popover";

interface ComposerProps {
  thread: Thread;
}

const FONT_SIZE_OPTIONS = [
  { label: "Nhỏ", value: "13px" },
  { label: "Mặc định", value: "" },
  { label: "Lớn", value: "18px" },
  { label: "Rất lớn", value: "22px" },
] as const;

const TEXT_COLOR_SWATCHES = [
  { label: "Đỏ", hex: "#db342e" },
  { label: "Cam", hex: "#f27806" },
  { label: "Vàng", hex: "#f7b503" },
  { label: "Xanh lá", hex: "#15a85f" },
  { label: "Xanh dương", hex: "#0068ff" },
  { label: "Tím", hex: "#9b51e0" },
] as const;

const ParagraphIndent = Extension.create({
  name: "paragraphIndent",
  addGlobalAttributes() {
    return [
      {
        types: ["paragraph"],
        attributes: {
          indent: {
            default: 0,
            renderHTML: (attrs) => {
              const level = typeof attrs.indent === "number" ? attrs.indent : 0;
              if (level <= 0) return {};
              return { style: `padding-left: ${level * 16}px` };
            },
          },
        },
      },
    ];
  },
});

export function Composer({ thread }: ComposerProps) {
  const settings = useSettingsStore((s) => s.settings);
  const currentUserUin = useAuthStore((s) => s.uin);
  const replyingTo = useChatStore((s) => s.replyingTo);
  const setReplyingTo = useChatStore((s) => s.setReplyingTo);
  const upsertThreadDraft = useChatStore((s) => s.upsertThreadDraft);
  const clearThreadDraft = useChatStore((s) => s.clearThreadDraft);
  const pendingUpload = useChatStore((s) => s.pendingAttachment);
  const setPendingAttachment = useChatStore((s) => s.setPendingAttachment);
  const clearPendingAttachment = useChatStore((s) => s.clearPendingAttachment);
  const screenshotCapturing = useChatStore((s) => s.screenshotCapturing);
  const annotationEditorOpen = useChatStore((s) => s.annotationEditorOpen);
  const setAnnotationEditorOpen = useChatStore((s) => s.setAnnotationEditorOpen);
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
  const requestedRosterRef = useRef<Set<string>>(new Set());
  const keyDownHandlerRef = useRef<(event: globalThis.KeyboardEvent) => boolean>(() => false);
  const pasteHandlerRef = useRef<(event: globalThis.ClipboardEvent) => boolean>(() => false);
  const [, setEditorTick] = useState(0);
  const [stickerOpen, setStickerOpen] = useState(false);
  const [formatBarOpen, setFormatBarOpen] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const [sizePopoverOpen, setSizePopoverOpen] = useState(false);
  const [colorPopoverOpen, setColorPopoverOpen] = useState(false);
  const [createPollOpen, setCreatePollOpen] = useState(false);
  const [bankCardOpen, setBankCardOpen] = useState(false);
  const [contactCardOpen, setContactCardOpen] = useState(false);
  const [dismissedLinkFor, setDismissedLinkFor] = useState("");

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

  const placeholderText = thread.is_group
    ? `@, Nhập tin nhắn tới ${thread.name || thread.id}`
    : `Nhập tin nhắn tới ${thread.name || thread.id}`;

  const editor = useEditor({
    extensions: [
      StarterKit.configure({
        blockquote: false,
        code: false,
        codeBlock: false,
        heading: false,
        horizontalRule: false,
        link: false,
      }),
      TextStyle,
      Color,
      FontSize,
      ParagraphIndent,
      Placeholder.configure({ placeholder: placeholderText }),
    ],
    content: richTextToTiptapJson(initialDraft?.text ?? ""),
    editorProps: {
      attributes: {
        "aria-label": `Nhập tin nhắn tới ${thread.name || thread.id}`,
        class:
          "tiptap w-full overflow-y-auto px-2 py-1.5 text-base text-foreground outline-none select-text wrap-anywhere whitespace-pre-wrap",
      },
      handleKeyDown: (_view, event) => keyDownHandlerRef.current(event),
      handlePaste: (_view, event) => pasteHandlerRef.current(event),
    },
    onUpdate: ({ editor: ed }) => {
      const nextText = serializeTiptapJson(ed.getJSON());
      const plainText = ed.state.doc.textBetween(0, ed.state.doc.content.size, "\n", "\n");
      const plainCaret = ed.state.doc.textBetween(0, ed.state.selection.from, "\n", "\n").length;
      setText((prev) => {
        setPendingMentions((mentions) => reconcilePendingMentions(prev, nextText, mentions));
        return nextText;
      });
      syncMentionTrigger(plainText, plainCaret);
      if (!settings?.block_typing) {
        const now = Date.now();
        if (now - lastTypingAt.current > 3500 && nextText.trim().length > 0) {
          lastTypingAt.current = now;
          void sendTyping(thread.id, thread.is_group);
        }
      }
    },
    onSelectionUpdate: ({ editor: ed }) => {
      setEditorTick((t) => t + 1);
      const plainText = ed.state.doc.textBetween(0, ed.state.doc.content.size, "\n", "\n");
      const plainCaret = ed.state.doc.textBetween(0, ed.state.selection.from, "\n", "\n").length;
      syncMentionTrigger(plainText, plainCaret);
    },
    onTransaction: () => {
      setEditorTick((t) => t + 1);
    },
  });

  useEffect(() => {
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
      editor.commands.focus();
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
      clearPendingAttachment();
      editor.commands.clearContent(true);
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
    editor.commands.clearContent(true);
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
    const plainText = editor.state.doc.textBetween(0, editor.state.doc.content.size, "\n", "\n");
    const result = applyQuickMessageSelection(plainText, qmTrigger, item);
    const inserted = result.text.slice(
      qmTrigger.start,
      result.text.length - (plainText.length - qmTrigger.end),
    );
    const range = plainRangeToPmRange(editor.state.doc, qmTrigger.start, qmTrigger.end);
    editor.chain().focus().insertContentAt(range, inserted).run();
    setQmTrigger(null);
    setQmIndex(0);
    setDismissedQmStart(null);
  };

  const adjustIndent = (delta: 1 | -1) => {
    const chain = editor.chain().focus();
    const { from, to } = editor.state.selection;
    editor.state.doc.nodesBetween(from, to, (node, pos) => {
      if (node.type.name === "paragraph") {
        const current = typeof node.attrs.indent === "number" ? node.attrs.indent : 0;
        const next = Math.max(0, Math.min(5, current + delta));
        if (next !== current) {
          chain.command(({ tr }) => {
            tr.setNodeMarkup(pos, undefined, { ...node.attrs, indent: next });
            return true;
          });
        }
      }
    });
    chain.run();
  };

  const applyFormat = (style: ComposerFormatStyle | "clear") => {
    const chain = editor.chain().focus();
    switch (style) {
      case "bold":
        chain.toggleBold().run();
        break;
      case "italic":
        chain.toggleItalic().run();
        break;
      case "underline":
        chain.toggleUnderline().run();
        break;
      case "strike":
        chain.toggleStrike().run();
        break;
      case "clear":
        if (editor.state.selection.empty) {
          chain.selectAll().unsetAllMarks().run();
        } else {
          chain.unsetAllMarks().run();
        }
        break;
    }
  };

  const handleSelectMention = (candidate: MentionCandidate) => {
    if (!mentionTrigger) return;
    const plainText = editor.state.doc.textBetween(0, editor.state.doc.content.size, "\n", "\n");
    const result = applyMentionSelection(plainText, mentionTrigger, candidate, pendingMentions);
    const inserted = result.text.slice(
      mentionTrigger.start,
      result.text.length - (plainText.length - mentionTrigger.end),
    );
    const range = plainRangeToPmRange(editor.state.doc, mentionTrigger.start, mentionTrigger.end);
    setPendingMentions(result.mentions);
    editor.chain().focus().insertContentAt(range, inserted).run();
    setMentionTrigger(null);
    setMentionIndex(0);
    setDismissedTriggerStart(null);
  };

  keyDownHandlerRef.current = (e: globalThis.KeyboardEvent): boolean => {
    if (isMentionPopupOpen) {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        setMentionIndex((prev) => (prev + 1) % mentionCandidates.length);
        return true;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        setMentionIndex((prev) => (prev - 1 + mentionCandidates.length) % mentionCandidates.length);
        return true;
      }
      if (e.key === "Enter" || e.key === "Tab") {
        const chosen = mentionCandidates[activeMentionIndex];
        if (chosen) {
          e.preventDefault();
          handleSelectMention(chosen);
          return true;
        }
      }
      if (e.key === "Escape") {
        e.preventDefault();
        if (mentionTrigger) {
          setDismissedTriggerStart(mentionTrigger.start);
        }
        setMentionTrigger(null);
        return true;
      }
    }

    if (isQmPopupOpen) {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        setQmIndex((prev) => (prev + 1) % qmCandidates.length);
        return true;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        setQmIndex((prev) => (prev - 1 + qmCandidates.length) % qmCandidates.length);
        return true;
      }
      if (e.key === "Enter" || e.key === "Tab") {
        const chosen = qmCandidates[activeQmIndex];
        if (chosen) {
          e.preventDefault();
          handleSelectQuickMessage(chosen);
          return true;
        }
      }
      if (e.key === "Escape") {
        e.preventDefault();
        if (qmTrigger) {
          setDismissedQmStart(qmTrigger.start);
        }
        setQmTrigger(null);
        return true;
      }
    }

    if ((e.ctrlKey || e.metaKey) && !e.altKey && e.shiftKey && e.key.toLowerCase() === "x") {
      e.preventDefault();
      applyFormat("strike");
      return true;
    }

    const cmdEnterOnly = settings?.send_message_key === "cmd_enter";
    if (e.key === "Enter") {
      if (cmdEnterOnly && (e.ctrlKey || e.metaKey)) {
        e.preventDefault();
        void sendNow();
        return true;
      } else if (!cmdEnterOnly && !e.shiftKey) {
        e.preventDefault();
        void sendNow();
        return true;
      }
      if (editor.isActive("listItem")) {
        e.preventDefault();
        const isEmptyItem = editor.state.selection.$from.parent.content.size === 0;
        if (isEmptyItem) {
          editor.chain().focus().liftListItem("listItem").run();
        } else {
          editor.chain().focus().splitListItem("listItem").run();
        }
        return true;
      }
    }
    return false;
  };

  pasteHandlerRef.current = (e: globalThis.ClipboardEvent): boolean => {
    const items = e.clipboardData?.items;
    if (!items) return false;
    for (const item of Array.from(items)) {
      if (item.kind === "file") {
        const file = item.getAsFile();
        if (file) {
          e.preventDefault();
          void file.arrayBuffer().then((ab) => {
            setPendingAttachment({
              fileName: file.name || `clipboard_${Date.now()}.png`,
              bytes: new Uint8Array(ab),
              previewUrl: URL.createObjectURL(file),
            });
          });
          return true;
        }
      }
    }
    return false;
  };

  const handleDrop = async (e: DragEvent<HTMLDivElement>) => {
    e.preventDefault();
    const file = e.dataTransfer.files.item(0);
    if (!file) return;
    const buf = new Uint8Array(await file.arrayBuffer());
    setPendingAttachment({
      fileName: file.name || `drop_${Date.now()}`,
      bytes: buf,
      previewUrl: file.type.startsWith("image/") ? URL.createObjectURL(file) : "",
    });
  };

  const pickAndUpload = async (imagesOnly: boolean) => {
    const sent = await pickAndSendAttachment(thread.id, thread.is_group, imagesOnly, text.trim());
    if (sent) {
      editor.commands.clearContent(true);
      setText("");
      setPendingMentions([]);
      setQmTrigger(null);
      setQmIndex(0);
      setDismissedQmStart(null);
      clearThreadDraft(thread.id);
    }
  };

  const handlePickEmoji = (emoji: string) => {
    editor.chain().focus().insertContent(emoji).run();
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
          <div className="flex items-center gap-1">
            {pendingUpload.previewUrl ? (
              <Tooltip>
                <TooltipTrigger
                  render={
                    <Button
                      type="button"
                      variant="ghost"
                      size="icon-sm"
                      aria-label="Chỉnh sửa ảnh"
                      onClick={() => setAnnotationEditorOpen(true)}
                    >
                      <Pencil className="h-3.5 w-3.5" aria-hidden="true" />
                    </Button>
                  }
                />
                <TooltipContent>Chỉnh sửa ảnh</TooltipContent>
              </Tooltip>
            ) : null}
            <Button
              type="button"
              variant="ghost"
              size="icon-sm"
              aria-label="Xóa tệp đính kèm"
              onClick={clearPendingAttachment}
            >
              <X className="h-3.5 w-3.5" aria-hidden="true" />
            </Button>
          </div>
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
                aria-label="Chụp màn hình (Ctrl+Alt+S)"
                disabled={screenshotCapturing}
                className="flex h-10 w-10 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition hover:bg-accent hover:text-foreground disabled:opacity-50"
                onClick={() => void triggerRegionScreenshot()}
              >
                <Camera className="size-5.5" strokeWidth={1.65} aria-hidden="true" />
              </Button>
            }
          />
          <TooltipContent>Chụp màn hình (Ctrl+Alt+S)</TooltipContent>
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

        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                type="button"
                variant="ghost"
                size="icon-lg"
                aria-label="Định dạng văn bản"
                aria-pressed={formatBarOpen}
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => setFormatBarOpen((prev) => !prev)}
                className={`flex h-10 w-10 cursor-pointer items-center justify-center rounded-md transition ${
                  formatBarOpen
                    ? "bg-primary/15 text-primary hover:bg-primary/20 hover:text-primary"
                    : "text-muted-foreground hover:bg-accent hover:text-foreground"
                }`}
              >
                <Baseline className="size-5.5" strokeWidth={1.65} aria-hidden="true" />
              </Button>
            }
          />
          <TooltipContent>Định dạng văn bản</TooltipContent>
        </Tooltip>
      </div>

      <div className="flex items-center gap-2 rounded-md pt-0.5">
        <div
          className={`min-w-0 flex-1 overflow-y-auto transition-[max-height,min-height] ${
            expanded ? "max-h-72 min-h-40" : "max-h-28 min-h-9.5"
          }`}
        >
          <EditorContent editor={editor} />
        </div>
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

      {formatBarOpen ? (
        <div
          role="toolbar"
          aria-label="Thanh công cụ định dạng"
          className="flex flex-wrap items-center gap-0.5 border-t border-border/60 px-1 pt-1.5 text-muted-foreground"
        >
          {(
            [
              { style: "bold", label: "In đậm (Ctrl/Cmd+B)", Icon: Bold },
              { style: "italic", label: "In nghiêng (Ctrl/Cmd+I)", Icon: Italic },
              { style: "underline", label: "Gạch chân (Ctrl/Cmd+U)", Icon: Underline },
              { style: "strike", label: "Gạch ngang (Ctrl/Cmd+Shift+X)", Icon: Strikethrough },
            ] as const
          ).map(({ style, label, Icon }) => {
            const active = editor.isActive(style);
            return (
              <Tooltip key={style}>
                <TooltipTrigger
                  render={
                    <Button
                      type="button"
                      variant="ghost"
                      size="icon-sm"
                      aria-label={label}
                      aria-pressed={active}
                      className={`flex h-8 w-8 cursor-pointer items-center justify-center rounded-md transition ${
                        active
                          ? "bg-primary/15 text-primary hover:bg-primary/20 hover:text-primary"
                          : "text-muted-foreground hover:bg-accent hover:text-foreground"
                      }`}
                      onMouseDown={(e) => e.preventDefault()}
                      onClick={() => applyFormat(style)}
                    >
                      <Icon className="size-4" strokeWidth={1.75} aria-hidden="true" />
                    </Button>
                  }
                />
                <TooltipContent>{label}</TooltipContent>
              </Tooltip>
            );
          })}

          <Popover open={sizePopoverOpen} onOpenChange={setSizePopoverOpen}>
            <Tooltip>
              <TooltipTrigger
                render={
                  <PopoverTrigger
                    render={
                      <Button
                        type="button"
                        variant="ghost"
                        size="icon-sm"
                        aria-label="Cỡ chữ"
                        onMouseDown={(e) => e.preventDefault()}
                        className={`flex h-8 w-8 cursor-pointer items-center justify-center rounded-md transition ${
                          editor.getAttributes("textStyle").fontSize
                            ? "bg-primary/15 text-primary hover:bg-primary/20 hover:text-primary"
                            : "text-muted-foreground hover:bg-accent hover:text-foreground"
                        }`}
                      >
                        <ALargeSmall className="size-4" strokeWidth={1.75} aria-hidden="true" />
                      </Button>
                    }
                  />
                }
              />
              <TooltipContent>Cỡ chữ</TooltipContent>
            </Tooltip>
            <PopoverContent className="w-36 p-1" align="start" side="top">
              <div className="flex flex-col gap-0.5">
                {FONT_SIZE_OPTIONS.map((opt) => {
                  const fontSizeAttr: unknown = editor.getAttributes("textStyle").fontSize;
                  const currentSize = typeof fontSizeAttr === "string" ? fontSizeAttr : "";
                  const selected = currentSize === opt.value;
                  return (
                    <Button
                      key={opt.label}
                      type="button"
                      variant={selected ? "secondary" : "ghost"}
                      size="xs"
                      className="w-full justify-start text-xs"
                      onMouseDown={(e) => e.preventDefault()}
                      onClick={() => {
                        if (opt.value) {
                          editor.chain().focus().setFontSize(opt.value).run();
                        } else {
                          editor.chain().focus().unsetFontSize().run();
                        }
                        setSizePopoverOpen(false);
                      }}
                    >
                      {opt.label}
                    </Button>
                  );
                })}
              </div>
            </PopoverContent>
          </Popover>

          <Popover open={colorPopoverOpen} onOpenChange={setColorPopoverOpen}>
            <Tooltip>
              <TooltipTrigger
                render={
                  <PopoverTrigger
                    render={
                      <Button
                        type="button"
                        variant="ghost"
                        size="icon-sm"
                        aria-label="Màu chữ"
                        onMouseDown={(e) => e.preventDefault()}
                        className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition hover:bg-accent hover:text-foreground"
                      >
                        <Baseline
                          className="size-4"
                          strokeWidth={1.75}
                          style={{
                            color:
                              (editor.getAttributes("textStyle").color as string | undefined) ||
                              undefined,
                          }}
                          aria-hidden="true"
                        />
                      </Button>
                    }
                  />
                }
              />
              <TooltipContent>Màu chữ</TooltipContent>
            </Tooltip>
            <PopoverContent className="w-auto p-2" align="start" side="top">
              <div className="flex items-center gap-1.5">
                <Button
                  type="button"
                  variant="outline"
                  size="xs"
                  aria-label="Màu mặc định"
                  onMouseDown={(e) => e.preventDefault()}
                  onClick={() => {
                    editor.chain().focus().unsetColor().run();
                    setColorPopoverOpen(false);
                  }}
                >
                  Mặc định
                </Button>
                {TEXT_COLOR_SWATCHES.map((swatch) => (
                  <Button
                    key={swatch.hex}
                    type="button"
                    variant="ghost"
                    size="icon-xs"
                    aria-label={swatch.label}
                    style={{ backgroundColor: swatch.hex }}
                    className="h-5 w-5 rounded-full border border-border/60 p-0 hover:scale-110"
                    onMouseDown={(e) => e.preventDefault()}
                    onClick={() => {
                      editor.chain().focus().setColor(swatch.hex).run();
                      setColorPopoverOpen(false);
                    }}
                  />
                ))}
              </div>
            </PopoverContent>
          </Popover>

          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  aria-label="Xóa định dạng"
                  className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition hover:bg-accent hover:text-foreground"
                  onMouseDown={(e) => e.preventDefault()}
                  onClick={() => applyFormat("clear")}
                >
                  <Eraser className="size-4" strokeWidth={1.75} aria-hidden="true" />
                </Button>
              }
            />
            <TooltipContent>Xóa định dạng</TooltipContent>
          </Tooltip>

          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  aria-label="Danh sách dấu đầu dòng"
                  aria-pressed={editor.isActive("bulletList")}
                  className={`flex h-8 w-8 cursor-pointer items-center justify-center rounded-md transition ${
                    editor.isActive("bulletList")
                      ? "bg-primary/15 text-primary hover:bg-primary/20 hover:text-primary"
                      : "text-muted-foreground hover:bg-accent hover:text-foreground"
                  }`}
                  onMouseDown={(e) => e.preventDefault()}
                  onClick={() => editor.chain().focus().toggleBulletList().run()}
                >
                  <List className="size-4" strokeWidth={1.75} aria-hidden="true" />
                </Button>
              }
            />
            <TooltipContent>Danh sách dấu đầu dòng</TooltipContent>
          </Tooltip>

          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  aria-label="Danh sách đánh số"
                  aria-pressed={editor.isActive("orderedList")}
                  className={`flex h-8 w-8 cursor-pointer items-center justify-center rounded-md transition ${
                    editor.isActive("orderedList")
                      ? "bg-primary/15 text-primary hover:bg-primary/20 hover:text-primary"
                      : "text-muted-foreground hover:bg-accent hover:text-foreground"
                  }`}
                  onMouseDown={(e) => e.preventDefault()}
                  onClick={() => editor.chain().focus().toggleOrderedList().run()}
                >
                  <ListOrdered className="size-4" strokeWidth={1.75} aria-hidden="true" />
                </Button>
              }
            />
            <TooltipContent>Danh sách đánh số</TooltipContent>
          </Tooltip>

          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  aria-label="Tăng thụt lề"
                  className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition hover:bg-accent hover:text-foreground"
                  onMouseDown={(e) => e.preventDefault()}
                  onClick={() => adjustIndent(1)}
                >
                  <IndentIncrease className="size-4" strokeWidth={1.75} aria-hidden="true" />
                </Button>
              }
            />
            <TooltipContent>Tăng thụt lề</TooltipContent>
          </Tooltip>

          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  aria-label="Giảm thụt lề"
                  className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition hover:bg-accent hover:text-foreground"
                  onMouseDown={(e) => e.preventDefault()}
                  onClick={() => adjustIndent(-1)}
                >
                  <IndentDecrease className="size-4" strokeWidth={1.75} aria-hidden="true" />
                </Button>
              }
            />
            <TooltipContent>Giảm thụt lề</TooltipContent>
          </Tooltip>

          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  aria-label="Hoàn tác"
                  disabled={!editor.can().undo()}
                  className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition hover:bg-accent hover:text-foreground"
                  onMouseDown={(e) => e.preventDefault()}
                  onClick={() => editor.chain().focus().undo().run()}
                >
                  <Undo2 className="size-4" strokeWidth={1.75} aria-hidden="true" />
                </Button>
              }
            />
            <TooltipContent>Hoàn tác</TooltipContent>
          </Tooltip>

          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  aria-label="Làm lại"
                  disabled={!editor.can().redo()}
                  className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition hover:bg-accent hover:text-foreground"
                  onMouseDown={(e) => e.preventDefault()}
                  onClick={() => editor.chain().focus().redo().run()}
                >
                  <Redo2 className="size-4" strokeWidth={1.75} aria-hidden="true" />
                </Button>
              }
            />
            <TooltipContent>Làm lại</TooltipContent>
          </Tooltip>

          <div className="mx-1 h-4 w-px bg-border" aria-hidden="true" />

          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  aria-label={expanded ? "Thu gọn khung soạn thảo" : "Mở rộng khung soạn thảo"}
                  aria-pressed={expanded}
                  className={`flex h-8 w-8 cursor-pointer items-center justify-center rounded-md transition ${
                    expanded
                      ? "bg-primary/15 text-primary hover:bg-primary/20 hover:text-primary"
                      : "text-muted-foreground hover:bg-accent hover:text-foreground"
                  }`}
                  onMouseDown={(e) => e.preventDefault()}
                  onClick={() => setExpanded((prev) => !prev)}
                >
                  {expanded ? (
                    <Minimize2 className="size-4" strokeWidth={1.75} aria-hidden="true" />
                  ) : (
                    <Maximize2 className="size-4" strokeWidth={1.75} aria-hidden="true" />
                  )}
                </Button>
              }
            />
            <TooltipContent>
              {expanded ? "Thu gọn khung soạn thảo" : "Mở rộng khung soạn thảo"}
            </TooltipContent>
          </Tooltip>
        </div>
      ) : null}

      {annotationEditorOpen && pendingUpload && pendingUpload.previewUrl ? (
        <AnnotationEditorModal
          open={annotationEditorOpen}
          attachment={pendingUpload}
          onConfirm={(next) => {
            setPendingAttachment(next);
            setAnnotationEditorOpen(false);
          }}
          onInsertOcrText={(extracted) => {
            const hasText = text.trim().length > 0;
            const payload = hasText ? `\n${extracted}` : extracted;
            editor.chain().focus("end").insertContent(payload).run();
            window.requestAnimationFrame(() => {
              editor.commands.focus("end");
            });
          }}
          onClose={() => setAnnotationEditorOpen(false)}
        />
      ) : null}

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
