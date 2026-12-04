import {
  useEffect,
  useRef,
  useState,
  type ClipboardEvent,
  type DragEvent,
  type KeyboardEvent,
  useMemo,
} from "react";
import { CornerUpLeft, Image, Info, Paperclip, Send, Smile, ThumbsUp, X } from "lucide-react";
import {
  fetchOwnedStickerPacks,
  fetchStickerPack,
  fetchStickerStore,
  loadGroupHistory,
  parseLinkPreview,
  pickAndSendAttachment,
  searchStickers,
  sendAttachmentBytes,
  sendMessage,
  sendQuote,
  sendSticker,
  sendTyping,
  suggestComposerStickers,
} from "@/shared/commands";
import { Textarea } from "@/shared/ui/textarea";
import type { StickerItem, Thread } from "@/shared/types/ipc.generated";
import { Alert, AlertDescription } from "@/shared/ui/alert";
import { Button } from "@/shared/ui/button";
import { Input } from "@/shared/ui/input";
import { Popover, PopoverContent, PopoverTrigger } from "@/shared/ui/popover";
import { ScrollArea } from "@/shared/ui/scroll-area";
import { Tabs, TabsList, TabsTrigger } from "@/shared/ui/tabs";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/shared/ui/tooltip";
import { cn } from "cn";
import { extractFirstUrl } from "@/shared/utils/text";
import { stickerThumbnailUrl } from "@/features/chat/utils/messages";
import { matchStickerSuggestKeyword } from "@/features/chat/utils/sticker-suggest";
import { useAuthStore, useChatStore, useMediaCacheStore, useSettingsStore } from "@/stores";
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
import { MentionSuggestionsPopup } from "./mention-suggestions-popup";

interface ComposerProps {
  thread: Thread;
}
type StickerTabId = "popular" | "onion" | "search" | "store" | number;

function StickerThumb({ item, onPick }: { item: StickerItem; onPick: () => void }) {
  return (
    <Button
      type="button"
      variant="ghost"
      title={item.label}
      onClick={onPick}
      className="flex aspect-square h-auto w-full cursor-pointer items-center justify-center rounded-lg border border-transparent bg-muted/40 p-1 transition hover:border-border hover:bg-accent"
    >
      <img
        src={stickerThumbnailUrl({
          sticker_id: item.sticker_id,
          cate_id: item.cate_id,
        })}
        alt={item.label}
        loading="lazy"
        decoding="async"
        className="h-14 w-14 object-contain transition-transform hover:scale-110"
      />
    </Button>
  );
}

export function Composer({ thread }: ComposerProps) {
  const settings = useSettingsStore((s) => s.settings);
  const currentUserUin = useAuthStore((s) => s.uin);
  const mediaCache = useMediaCacheStore((s) => s.mediaCache);
  const replyingTo = useChatStore((s) => s.replyingTo);
  const setReplyingTo = useChatStore((s) => s.setReplyingTo);
  const pinnedPacks = useChatStore((s) => s.pinnedPacks);
  const linkMetadataCache = useMediaCacheStore((s) => s.linkMetadataCache);
  const popularStickers = useMediaCacheStore((s) => s.popularStickers);
  const onionStickers = useMediaCacheStore((s) => s.onionStickers);
  const stickerSearchResults = useMediaCacheStore((s) => s.stickerSearchResults);
  const stickerPackItems = useMediaCacheStore((s) => s.stickerPackItems);
  const composerStickerSuggestions = useMediaCacheStore((s) => s.composerStickerSuggestions);
  const stickerSuggestKeywords = useMediaCacheStore((s) => s.stickerSuggestKeywords);
  const stickerSuggestMaxWords = useMediaCacheStore((s) => s.stickerSuggestMaxWords);
  const ownedStickerPacks = useMediaCacheStore((s) => s.ownedStickerPacks);
  const stickerStoreLoading = useMediaCacheStore((s) => s.stickerStoreLoading);
  const stickerStorePacks = useMediaCacheStore((s) => s.stickerStorePacks);
  const setStickerStoreLoading = useMediaCacheStore((s) => s.setStickerStoreLoading);
  const setStickerSearchLoading = useMediaCacheStore((s) => s.setStickerSearchLoading);
  const setComposerStickerSuggestions = useMediaCacheStore((s) => s.setComposerStickerSuggestions);
  const [text, setText] = useState("");
  const [pendingMentions, setPendingMentions] = useState<readonly PendingComposerMention[]>([]);
  const [mentionTrigger, setMentionTrigger] = useState<ActiveMentionTrigger | null>(null);
  const [mentionIndex, setMentionIndex] = useState(0);
  const [dismissedTriggerStart, setDismissedTriggerStart] = useState<number | null>(null);
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const requestedRosterRef = useRef<Set<string>>(new Set());
  const [stickerOpen, setStickerOpen] = useState(false);
  const [stickerTab, setStickerTab] = useState<StickerTabId>("popular");
  const [stickerQuery, setStickerQuery] = useState("");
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
      ("is_locked" in thread && Boolean(thread.is_locked)));
  const canSuggestMentions = thread.is_group && (settings?.suggest_mentions ?? true);
  const mentionCandidates =
    canSuggestMentions && mentionTrigger && dismissedTriggerStart !== mentionTrigger.start
      ? buildMentionCandidates(thread.presentation.members, currentUserUin, mentionTrigger.query)
      : [];
  const isMentionPopupOpen = mentionCandidates.length > 0;
  const activeMentionIndex =
    mentionCandidates.length > 0 ? Math.min(mentionIndex, mentionCandidates.length - 1) : 0;

  useEffect(() => {
    setPendingMentions([]);
    setMentionTrigger(null);
    setMentionIndex(0);
    setDismissedTriggerStart(null);
  }, [thread.id]);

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

  const ownedPackTabs = useMemo(() => {
    const pinnedIds = new Set(pinnedPacks.map((p) => p.cate_id));
    return ownedStickerPacks.filter((p) => p.id !== 0 && !pinnedIds.has(p.id));
  }, [ownedStickerPacks, pinnedPacks]);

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

  useEffect(() => {
    if (stickerOpen && ownedStickerPacks.length === 0) {
      void fetchOwnedStickerPacks();
    }
  }, [stickerOpen, ownedStickerPacks.length]);

  useEffect(() => {
    if (stickerTab === "store" && stickerStorePacks.length === 0) {
      setStickerStoreLoading(true);
      void fetchStickerStore();
    }
  }, [stickerTab, stickerStorePacks.length, setStickerStoreLoading]);

  const sendNow = async () => {
    if (pendingUpload) {
      const { fileName, bytes } = pendingUpload;
      setPendingUpload(null);
      await sendAttachmentBytes(
        thread.id,
        thread.is_group,
        fileName,
        Array.from(bytes),
        text.trim(),
      );
      setText("");
      return;
    }
    const clean = text.trim();
    if (!clean) return;
    const outgoingMentions = thread.is_group ? toOutgoingMentions(text, pendingMentions) : [];
    setText("");
    setPendingMentions([]);
    setMentionTrigger(null);
    setMentionIndex(0);
    setDismissedTriggerStart(null);
    if (replyingTo) {
      const quoted = replyingTo;
      setReplyingTo(null);
      await sendQuote(thread.id, clean, quoted, thread.is_group, outgoingMentions);
    } else {
      await sendMessage(thread.id, clean, thread.is_group, outgoingMentions);
    }
  };

  const syncMentionTrigger = (val: string, caret: number) => {
    if (!canSuggestMentions) {
      setMentionTrigger(null);
      return;
    }
    const nextTrigger = findActiveMentionTrigger(val, caret);
    setMentionTrigger(nextTrigger);
    setMentionIndex(0);
    if (!nextTrigger || nextTrigger.start !== dismissedTriggerStart) {
      setDismissedTriggerStart(null);
    }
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
    if (settings?.show_typing_indicator && !settings.block_typing) {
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
    }
  };

  const displayedStickers: StickerItem[] =
    stickerTab === "popular"
      ? popularStickers
      : stickerTab === "onion"
        ? onionStickers
        : stickerTab === "search"
          ? stickerSearchResults
          : typeof stickerTab === "number"
            ? (stickerPackItems[stickerTab] ?? [])
            : [];

  if (isSendLocked) {
    return (
      <Alert className="flex h-14 shrink-0 items-center justify-center rounded-none border-0 border-t border-border bg-sidebar px-4 text-muted-foreground dark:border-[rgba(255,255,255,0.1)]">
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
      className="relative flex shrink-0 flex-col border-t border-border bg-sidebar px-4 py-1.5 dark:border-[rgba(255,255,255,0.1)]"
    >
      {isMentionPopupOpen ? (
        <MentionSuggestionsPopup
          candidates={mentionCandidates}
          activeIndex={activeMentionIndex}
          mediaCache={mediaCache}
          onHoverIndex={setMentionIndex}
          onSelect={handleSelectMention}
        />
      ) : null}
      {composerStickerSuggestions.length > 0 && text.trim().length >= 2 ? (
        <div className="flex gap-1.5 overflow-x-auto pb-1">
          {composerStickerSuggestions.slice(0, 8).map((item) => (
            <div key={`sug_${item.cate_id}_${item.sticker_id}`} className="w-16 shrink-0">
              <StickerThumb
                item={item}
                onPick={() => {
                  void sendSticker(
                    thread.id,
                    item.sticker_id,
                    item.cate_id,
                    item.sticker_type,
                    thread.is_group,
                  );
                  setText("");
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
          <Button variant="ghost" size="icon-sm" onClick={() => setDismissedLinkFor(firstUrl)}>
            <X className="h-3.5 w-3.5" />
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
          <Button variant="ghost" size="icon-sm" onClick={() => setReplyingTo(null)}>
            <X className="h-3.5 w-3.5" />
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
          <Button variant="ghost" size="icon-sm" onClick={() => setPendingUpload(null)}>
            <X className="h-3.5 w-3.5" />
          </Button>
        </div>
      ) : null}

      <div className="flex items-center text-muted-foreground">
        <Popover open={stickerOpen} onOpenChange={setStickerOpen}>
          <PopoverTrigger
            render={
              <Button
                type="button"
                variant="ghost"
                size="icon-lg"
                aria-label="Gửi nhãn dán"
                title="Gửi nhãn dán"
                className={cn(
                  "flex h-10 w-10 cursor-pointer items-center justify-center rounded-md transition hover:bg-black/5 hover:text-foreground dark:hover:bg-white/5",
                  stickerOpen ? "text-primary" : "text-muted-foreground",
                )}
              />
            }
          >
            <Smile className="size-5.5" strokeWidth={1.65} aria-hidden="true" />
          </PopoverTrigger>
          <PopoverContent
            side="top"
            align="start"
            className="flex h-90 w-87.5 flex-col overflow-hidden p-0"
          >
            <Tabs
              value={String(stickerTab)}
              onValueChange={(val: unknown) => {
                if (val === "popular" || val === "onion" || val === "search" || val === "store") {
                  setStickerTab(val);
                } else {
                  const num = Number(val);
                  if (!Number.isNaN(num)) {
                    setStickerTab(num);
                    if (!stickerPackItems[num]) {
                      const owned = ownedPackTabs.find((p) => p.id === num);
                      if (owned) {
                        void fetchStickerPack(owned.id, owned.name);
                      }
                    }
                  }
                }
              }}
              className="gap-0"
            >
              <TabsList
                variant="line"
                className="h-auto w-full justify-start gap-1 overflow-x-auto border-b border-border p-1.5"
              >
                {[
                  { id: "popular" as const, label: "Phổ biến" },
                  { id: "onion" as const, label: "Củ hành" },
                  ...ownedPackTabs.map((p) => ({
                    id: p.id,
                    label: p.name,
                  })),
                  ...pinnedPacks.map((p) => ({
                    id: p.cate_id,
                    label: p.name,
                  })),
                  { id: "search" as const, label: "Tìm kiếm" },
                  { id: "store" as const, label: "Kho" },
                ].map((t) => (
                  <TabsTrigger
                    key={String(t.id)}
                    value={String(t.id)}
                    className="h-auto flex-none shrink-0 rounded-md px-2.5 py-1 text-xs font-medium after:hidden data-active:bg-accent data-active:font-semibold data-active:text-accent-foreground"
                  >
                    {t.label}
                  </TabsTrigger>
                ))}
              </TabsList>
            </Tabs>

            {stickerTab === "search" ? (
              <div className="flex gap-1.5 border-b border-border p-2">
                <Input
                  value={stickerQuery}
                  onChange={(e) => setStickerQuery(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" && stickerQuery.trim()) {
                      setStickerSearchLoading(true);
                      void searchStickers(stickerQuery.trim());
                    }
                  }}
                  placeholder="Tìm nhãn dán theo từ khóa…"
                />
                <Button
                  variant="default"
                  onClick={() => {
                    if (!stickerQuery.trim()) return;
                    setStickerSearchLoading(true);
                    void searchStickers(stickerQuery.trim());
                  }}
                >
                  Tìm
                </Button>
              </div>
            ) : null}

            {stickerTab === "store" ? (
              <ScrollArea className="min-h-0 flex-1">
                <div className="flex flex-col gap-1.5 p-2.5">
                  {stickerStoreLoading ? (
                    <div className="p-5 text-center text-xs text-muted-foreground">
                      Đang tải kho nhãn dán…
                    </div>
                  ) : (
                    stickerStorePacks.map((pack) => (
                      <Button
                        key={pack.id}
                        variant="outline"
                        className="w-full justify-between"
                        onClick={() => {
                          setStickerTab(pack.id);
                          if (!stickerPackItems[pack.id]) {
                            void fetchStickerPack(pack.id, pack.name);
                          }
                        }}
                      >
                        <span className="truncate">{pack.name}</span>
                        <span className="text-xs text-muted-foreground">
                          {pack.total_image} nhãn
                        </span>
                      </Button>
                    ))
                  )}
                </div>
              </ScrollArea>
            ) : (
              <ScrollArea className="min-h-0 flex-1">
                <div className="grid grid-cols-4 gap-1.5 p-2.5">
                  {displayedStickers.map((item) => (
                    <StickerThumb
                      key={`${item.cate_id}_${item.sticker_id}`}
                      item={item}
                      onPick={() => {
                        void sendSticker(
                          thread.id,
                          item.sticker_id,
                          item.cate_id,
                          item.sticker_type,
                          thread.is_group,
                        );
                        setStickerOpen(false);
                      }}
                    />
                  ))}
                </div>
              </ScrollArea>
            )}
          </PopoverContent>
        </Popover>

        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                type="button"
                variant="ghost"
                size="icon-lg"
                aria-label="Gửi hình ảnh"
                className="flex h-10 w-10 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition hover:bg-black/5 hover:text-foreground dark:hover:bg-white/5"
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
                className="flex h-10 w-10 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition hover:bg-black/5 hover:text-foreground dark:hover:bg-white/5"
                onClick={() => void pickAndUpload(false)}
              >
                <Paperclip className="size-5.5" strokeWidth={1.65} aria-hidden="true" />
              </Button>
            }
          />
          <TooltipContent>Đính kèm tập tin</TooltipContent>
        </Tooltip>
      </div>

      <div className="flex items-center gap-2 pt-0.5">
        <Textarea
          ref={textareaRef}
          rows={1}
          value={text}
          onChange={(e) => handleTextChange(e.target.value, e.target.selectionStart)}
          onClick={(e) => syncMentionTrigger(text, e.currentTarget.selectionStart)}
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
                    className="flex h-9 w-9 cursor-pointer items-center justify-center rounded-full text-yellow-500 transition hover:scale-110 hover:bg-transparent active:scale-95"
                  >
                    <ThumbsUp className="size-5.5 fill-yellow-500" aria-hidden="true" />
                  </Button>
                }
              />
              <TooltipContent>Gửi Like nhanh</TooltipContent>
            </Tooltip>
          )}
        </div>
      </div>
    </div>
  );
}
