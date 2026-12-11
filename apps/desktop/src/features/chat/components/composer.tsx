import {
  lazy,
  Suspense,
  type DragEvent,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { Extension } from "@tiptap/core";
import { EditorState } from "@tiptap/pm/state";
import { EditorContent, useEditor } from "@tiptap/react";
import { StarterKit } from "@tiptap/starter-kit";
import { Placeholder } from "@tiptap/extension-placeholder";
import { Color, FontSize, TextStyle } from "@tiptap/extension-text-style";
import { Info, Send, ThumbsUp } from "lucide-react";
import {
  richTextToTiptapJson,
  serializeTiptapJson,
  type ComposerFormatStyle,
} from "@/features/chat/utils/composer-formatting";
import { getIpcClient } from "@/shared/api/ipc";
import { pickAndSendAttachment, pickAndSendGifFile } from "../utils/attachments";
import type { Thread } from "@/shared/types/ipc.generated";
import { Alert, AlertDescription } from "@/shared/ui/alert";
import { Button } from "@/shared/ui/button";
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
  reconcilePendingMentions,
  toOutgoingMentions,
  type PendingComposerMention,
} from "@/features/chat/utils/composer-mentions";
import { CreatePollDialog } from "@/shared/components/create-poll-dialog";
import { BankCardDialog } from "./bank-card-dialog";
import { ContactCardDialog } from "./contact-card-dialog";
import { MentionSuggestionsPopup } from "./mention-suggestions-popup";
import { QuickMessageSuggestionsPopup } from "./quick-message-suggestions-popup";
import { ComposerActionBar } from "./composer/composer-action-bar";
import { ComposerContextBanners } from "./composer/composer-context-banners";
import { ComposerFormatToolbar } from "./composer/composer-format-toolbar";
import { useComposerTriggers } from "./composer/use-composer-triggers";

interface ComposerProps {
  thread: Thread;
}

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

const AnnotationEditorModal = lazy(() =>
  import("./annotation-editor-modal").then((m) => ({ default: m.AnnotationEditorModal })),
);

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
  const quickMessages = useBusinessStore((s) => s.quickMessages);

  const [initialDraft] = useState(() => useChatStore.getState().draftsByThread[thread.id]);
  const [draftThreadId, setDraftThreadId] = useState(thread.id);
  const [text, setText] = useState(() => initialDraft?.text ?? "");
  const [pendingMentions, setPendingMentions] = useState<readonly PendingComposerMention[]>(() =>
    initialDraft?.pendingMentions ? [...initialDraft.pendingMentions] : [],
  );
  const [stickerOpen, setStickerOpen] = useState(false);
  const [formatBarOpen, setFormatBarOpen] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const [createPollOpen, setCreatePollOpen] = useState(false);
  const [bankCardOpen, setBankCardOpen] = useState(false);
  const [contactCardOpen, setContactCardOpen] = useState(false);
  const [dismissedLinkFor, setDismissedLinkFor] = useState("");

  const keyDownHandlerRef = useRef<(event: globalThis.KeyboardEvent) => boolean>(() => false);
  const pasteHandlerRef = useRef<(event: globalThis.ClipboardEvent) => boolean>(() => false);
  const syncTriggersRef = useRef<((val: string, caret: number) => void) | null>(null);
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

  const triggers = useComposerTriggers({
    thread,
    currentUserUin,
    suggestMentionsEnabled: settings?.suggest_mentions ?? true,
    quickMessagesEnabled: settings?.quick_messages_enabled ?? true,
    quickMessages,
    pendingMentions,
    setPendingMentions,
  });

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
  const threadRef = useRef(thread);
  threadRef.current = thread;
  const blockTypingRef = useRef(Boolean(settings?.block_typing));
  blockTypingRef.current = Boolean(settings?.block_typing);
  const placeholderTextRef = useRef(placeholderText);
  placeholderTextRef.current = placeholderText;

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
      Placeholder.configure({ placeholder: () => placeholderTextRef.current }),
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
      syncTriggersRef.current?.(plainText, plainCaret);
      if (!blockTypingRef.current) {
        const now = Date.now();
        const activeThread = threadRef.current;
        if (now - lastTypingAt.current > 3500 && nextText.trim().length > 0) {
          lastTypingAt.current = now;
          void getIpcClient().sendTyping(activeThread.id, activeThread.is_group);
        }
      }
    },
    onSelectionUpdate: ({ editor: ed }) => {
      const plainText = ed.state.doc.textBetween(0, ed.state.doc.content.size, "\n", "\n");
      const plainCaret = ed.state.doc.textBetween(0, ed.state.selection.from, "\n", "\n").length;
      syncTriggersRef.current?.(plainText, plainCaret);
    },
  });

  const pendingDraftRef = useRef<{
    threadId: string;
    draft: Parameters<typeof upsertThreadDraft>[1];
  } | null>(null);
  const draftFlushTimerRef = useRef<number | null>(null);
  const prevThreadIdRef = useRef(thread.id);

  const flushPendingDraft = () => {
    if (draftFlushTimerRef.current !== null) {
      window.clearTimeout(draftFlushTimerRef.current);
      draftFlushTimerRef.current = null;
    }
    const pending = pendingDraftRef.current;
    if (!pending) return;
    pendingDraftRef.current = null;
    upsertThreadDraft(pending.threadId, pending.draft);
  };

  useLayoutEffect(() => {
    if (prevThreadIdRef.current === thread.id) return;
    prevThreadIdRef.current = thread.id;

    // Persist any debounced draft for the previous thread before loading the next thread's draft.
    flushPendingDraft();

    const nextDraft = useChatStore.getState().draftsByThread[thread.id];
    const nextText = nextDraft?.text ?? "";
    const nextMentions = nextDraft?.pendingMentions ? [...nextDraft.pendingMentions] : [];

    setDraftThreadId(thread.id);
    setText(nextText);
    setPendingMentions(nextMentions);
    setDismissedLinkFor("");
    setCreatePollOpen(false);
    setBankCardOpen(false);
    setContactCardOpen(false);
    setStickerOpen(false);
    lastTypingAt.current = 0;

    if (!editor.isDestroyed) {
      const nextDoc = editor.schema.nodeFromJSON(richTextToTiptapJson(nextText));
      const freshState = EditorState.create({
        doc: nextDoc,
        plugins: editor.state.plugins,
      });
      editor.view.updateState(freshState);
    }
  }, [thread.id, editor]);

  useEffect(() => {
    if (!editor.isDestroyed) {
      editor.view.dom.setAttribute("aria-label", `Nhập tin nhắn tới ${thread.name || thread.id}`);
    }
  }, [editor, thread.id, thread.name]);

  useEffect(() => {
    const onBeforeUnload = () => flushPendingDraft();
    window.addEventListener("beforeunload", onBeforeUnload);
    return () => {
      window.removeEventListener("beforeunload", onBeforeUnload);
      flushPendingDraft();
    };
  }, [upsertThreadDraft]);

  useEffect(() => {
    if (draftThreadId !== thread.id) return;
    if (draftFlushTimerRef.current !== null) {
      window.clearTimeout(draftFlushTimerRef.current);
      draftFlushTimerRef.current = null;
    }

    const nextDraft: Parameters<typeof upsertThreadDraft>[1] = {
      text,
      replyToId: replyingTo?.id ?? null,
      replyTo: replyingTo,
      pendingMentions,
    };

    if (!text.trim() && !replyingTo && pendingMentions.length === 0) {
      pendingDraftRef.current = null;
      upsertThreadDraft(thread.id, nextDraft);
      return;
    }

    pendingDraftRef.current = { threadId: thread.id, draft: nextDraft };
    draftFlushTimerRef.current = window.setTimeout(() => {
      draftFlushTimerRef.current = null;
      const pending = pendingDraftRef.current;
      if (!pending) return;
      pendingDraftRef.current = null;
      upsertThreadDraft(pending.threadId, pending.draft);
    }, 300);
  }, [draftThreadId, thread.id, text, pendingMentions, replyingTo, upsertThreadDraft]);

  useEffect(() => {
    if (!replyingTo || isSendLocked) return;
    // Defer with rAF so Base UI ContextMenu close-focus restoration does not steal focus back.
    const frameId = requestAnimationFrame(() => {
      editor.commands.focus();
    });
    return () => cancelAnimationFrame(frameId);
  }, [replyingTo, isSendLocked]);

  const firstUrl = extractFirstUrl(text);
  const activeLinkUrl = firstUrl && firstUrl !== dismissedLinkFor ? firstUrl : null;
  const linkPreview = activeLinkUrl ? linkMetadataCache[activeLinkUrl] : undefined;

  useEffect(() => {
    if (!firstUrl || linkMetadataCache[firstUrl]) return;
    const t = window.setTimeout(() => {
      void getIpcClient().parseLinkPreview(firstUrl);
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
      void getIpcClient().suggestComposerStickers(matched);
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
      triggers.resetTriggers();
      if (quoted) {
        setReplyingTo(null);
      }
      clearThreadDraft(thread.id);
      if (quoted) {
        await getIpcClient().sendQuote(
          thread.id,
          clean || `[Tệp đính kèm: ${fileName}]`,
          quoted,
          thread.is_group,
          clean ? outgoingMentions : [],
        );
        await getIpcClient().sendAttachmentBytes(
          thread.id,
          thread.is_group,
          fileName,
          Array.from(bytes),
          "",
        );
      } else {
        await getIpcClient().sendAttachmentBytes(
          thread.id,
          thread.is_group,
          fileName,
          Array.from(bytes),
          clean,
        );
      }
      return;
    }
    if (!clean) return;
    editor.commands.clearContent(true);
    setText("");
    setPendingMentions([]);
    triggers.resetTriggers();
    clearThreadDraft(thread.id);
    if (replyingTo) {
      const quoted = replyingTo;
      setReplyingTo(null);
      await getIpcClient().sendQuote(thread.id, clean, quoted, thread.is_group, outgoingMentions);
    } else {
      await getIpcClient().sendMessage(thread.id, clean, thread.is_group, outgoingMentions);
    }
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

  useLayoutEffect(() => {
    syncTriggersRef.current = triggers.syncTriggers;
    keyDownHandlerRef.current = (e: globalThis.KeyboardEvent): boolean => {
      if (triggers.handleTriggerKeyDown(editor, e)) {
        return true;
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
  });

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
      triggers.resetQmTrigger();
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
      {triggers.isMentionPopupOpen ? (
        <MentionSuggestionsPopup
          candidates={triggers.mentionCandidates}
          activeIndex={triggers.activeMentionIndex}
          onHoverIndex={triggers.setMentionIndex}
          onSelect={(candidate) => triggers.handleSelectMention(editor, candidate)}
        />
      ) : triggers.isQmPopupOpen ? (
        <QuickMessageSuggestionsPopup
          candidates={triggers.qmCandidates}
          activeIndex={triggers.activeQmIndex}
          onHoverIndex={triggers.setQmIndex}
          onSelect={(item) => triggers.handleSelectQuickMessage(editor, item)}
        />
      ) : null}

      <ComposerContextBanners
        stickerSuggestions={composerStickerSuggestions}
        showStickerSuggestions={text.trim().length >= 2}
        onPickSuggestedSticker={(item) => {
          recordRecentSticker(item);
          void getIpcClient().sendSticker(
            thread.id,
            item.sticker_id,
            item.cate_id,
            item.sticker_type,
            thread.is_group,
          );
          editor.commands.clearContent(true);
          setText("");
          setPendingMentions([]);
          triggers.resetQmTrigger();
          clearThreadDraft(thread.id);
        }}
        activeLinkUrl={activeLinkUrl}
        linkPreview={linkPreview}
        onDismissLinkPreview={setDismissedLinkFor}
        replyingTo={replyingTo}
        onCancelReply={() => setReplyingTo(null)}
        pendingUpload={pendingUpload}
        onEditPendingAttachment={() => setAnnotationEditorOpen(true)}
        onClearPendingAttachment={clearPendingAttachment}
      />

      <ComposerActionBar
        isGroup={thread.is_group}
        stickerOpen={stickerOpen}
        onStickerOpenChange={setStickerOpen}
        onPickSticker={(item) => {
          void getIpcClient().sendSticker(
            thread.id,
            item.sticker_id,
            item.cate_id,
            item.sticker_type,
            thread.is_group,
          );
        }}
        onPickEmoji={handlePickEmoji}
        onPickGif={(gif) => {
          void getIpcClient().sendGif(thread.id, gif, thread.is_group);
        }}
        onPickGifFile={() => {
          setStickerOpen(false);
          void pickAndSendGifFile(thread.id, thread.is_group);
        }}
        onPickImage={() => void pickAndUpload(true)}
        onScreenshot={() => void triggerRegionScreenshot()}
        screenshotCapturing={screenshotCapturing}
        onPickFile={() => void pickAndUpload(false)}
        onOpenContactCard={() => setContactCardOpen(true)}
        onOpenBankCard={() => setBankCardOpen(true)}
        onOpenCreatePoll={() => setCreatePollOpen(true)}
        formatBarOpen={formatBarOpen}
        onToggleFormatBar={() => setFormatBarOpen((prev) => !prev)}
      />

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
                    onClick={() =>
                      void getIpcClient().sendMessage(thread.id, "👍", thread.is_group)
                    }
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
        <ComposerFormatToolbar
          editor={editor}
          expanded={expanded}
          onToggleExpanded={() => setExpanded((prev) => !prev)}
          onApplyFormat={applyFormat}
        />
      ) : null}

      {annotationEditorOpen && pendingUpload && pendingUpload.previewUrl ? (
        <Suspense fallback={null}>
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
        </Suspense>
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
