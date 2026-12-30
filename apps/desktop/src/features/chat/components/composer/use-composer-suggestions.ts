import { useEffect, useMemo, useRef } from "react";
import { getIpcClient } from "@/shared/api/ipc";
import { extractFirstUrl } from "@/shared/utils/text";
import { matchStickerSuggestKeyword } from "@/features/chat/utils/sticker-suggest";
import { useMediaCacheStore } from "@/stores";

interface UseComposerSuggestionsOptions {
  threadId: string;
  text: string;
  dismissedLinkFor: string;
  suggestStickersWhileTyping: boolean;
}

export function useComposerSuggestions({
  threadId,
  text,
  dismissedLinkFor,
  suggestStickersWhileTyping,
}: UseComposerSuggestionsOptions) {
  const linkMetadataCache = useMediaCacheStore((s) => s.linkMetadataCache);
  const stickerSuggestKeywords = useMediaCacheStore((s) => s.stickerSuggestKeywords);
  const stickerSuggestMaxWords = useMediaCacheStore((s) => s.stickerSuggestMaxWords);
  const setComposerStickerSuggestions = useMediaCacheStore((s) => s.setComposerStickerSuggestions);
  const lastSuggestedKeyword = useRef("");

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
  }, [threadId, setComposerStickerSuggestions]);

  useEffect(() => {
    if (!suggestStickersWhileTyping) {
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
    suggestStickersWhileTyping,
    stickerKeywordSet,
    stickerSuggestMaxWords,
    setComposerStickerSuggestions,
  ]);

  return { activeLinkUrl, linkPreview };
}
