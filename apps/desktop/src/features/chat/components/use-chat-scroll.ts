import { useCallback, useLayoutEffect, useRef, useState } from "react";
import type { ChatMessage, Thread } from "@/shared/types/ipc.generated";
import { uniqueReferenceIndex } from "@/features/chat/utils/messages";
import {
  computeScrollAction,
  countAppendedMessages,
  isNearBottom,
} from "@/features/chat/utils/scroll";
import { useChatStore, useUIStore } from "@/stores";

interface UseChatScrollOptions {
  thread?: Thread;
  visibleMessages: ChatMessage[];
  quoteHighlightId: string | null;
}

function messageEdgeKey(msg?: ChatMessage): string {
  if (!msg) return "";
  return `${msg.id || msg.client_message_id || ""}:${msg.ts}`;
}

export function useChatScroll({ thread, visibleMessages, quoteHighlightId }: UseChatScrollOptions) {
  const setQuoteHighlightId = useChatStore((s) => s.setQuoteHighlightId);
  const showToast = useUIStore((s) => s.showToast);
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const msgRefs = useRef<Record<string, HTMLDivElement | null>>({});

  const prevThreadIdRef = useRef<string | undefined>(undefined);
  const prevCountRef = useRef<number>(0);
  const prevFirstKeyRef = useRef<string>("");
  const prevLastKeyRef = useRef<string>("");
  const prevScrollHeightRef = useRef<number>(0);
  const wasAtBottomRef = useRef<boolean>(true);
  const visibleMessagesRef = useRef<ChatMessage[]>(visibleMessages);
  visibleMessagesRef.current = visibleMessages;
  const [stickToBottomSignal, setStickToBottomSignal] = useState(0);
  const [newMessagesBelowCount, setNewMessagesBelowCount] = useState(0);

  const visibleCount = visibleMessages.length;
  const firstKey = messageEdgeKey(visibleMessages[0]);
  const lastMsg = visibleMessages.at(-1);
  const lastKey = messageEdgeKey(lastMsg);
  const lastIsOutgoing = Boolean(lastMsg?.is_outgoing);

  const handleScroll = useCallback(() => {
    const el = scrollRef.current;
    if (!el) return;
    const atBottom = isNearBottom(el.scrollHeight, el.scrollTop, el.clientHeight);
    wasAtBottomRef.current = atBottom;
    if (atBottom) {
      setNewMessagesBelowCount(0);
    }
  }, []);

  const clearNewMessagesBelow = useCallback(() => {
    wasAtBottomRef.current = true;
    setNewMessagesBelowCount(0);
  }, []);

  useLayoutEffect(() => {
    const el = scrollRef.current;
    const threadChanged = prevThreadIdRef.current !== thread?.id;
    const action = computeScrollAction({
      threadChanged,
      quoteHighlightActive: Boolean(quoteHighlightId),
      wasAtBottom: wasAtBottomRef.current,
      prevCount: prevCountRef.current,
      nextCount: visibleCount,
      prevFirstKey: prevFirstKeyRef.current,
      nextFirstKey: firstKey,
      prevLastKey: prevLastKeyRef.current,
      nextLastKey: lastKey,
      lastMessageIsOutgoing: lastIsOutgoing,
    });

    if (threadChanged || action === "to-bottom") {
      setNewMessagesBelowCount(0);
    } else if (
      action === "none" &&
      lastKey !== prevLastKeyRef.current &&
      !lastIsOutgoing &&
      prevLastKeyRef.current
    ) {
      const added = countAppendedMessages(
        visibleMessagesRef.current,
        messageEdgeKey,
        prevLastKeyRef.current,
      );
      if (added > 0) {
        setNewMessagesBelowCount((c) => c + added);
      }
    }

    if (el) {
      if (action === "to-bottom") {
        wasAtBottomRef.current = true;
        el.scrollTop = el.scrollHeight;
        setStickToBottomSignal((n) => n + 1);
      } else if (action === "preserve-prepend") {
        const delta = el.scrollHeight - prevScrollHeightRef.current;
        if (delta > 0) {
          el.scrollTop += delta;
        }
      }
      prevScrollHeightRef.current = el.scrollHeight;
    }

    prevThreadIdRef.current = thread?.id;
    prevCountRef.current = visibleCount;
    prevFirstKeyRef.current = firstKey;
    prevLastKeyRef.current = lastKey;
  }, [thread?.id, visibleCount, firstKey, lastKey, lastIsOutgoing, quoteHighlightId]);

  const jumpToQuoted = (msg: ChatMessage) => {
    if (!thread) return;
    const ref = msg.reply_to_id ?? msg.reply_to_text ?? "";
    const idx = uniqueReferenceIndex(thread.messages, ref);
    if (idx === null) {
      showToast("Không tìm thấy tin nhắn gốc duy nhất trong lịch sử đang tải");
      return;
    }
    const target = thread.messages[idx];
    if (!target) return;
    const targetKey = target.id || String(target.ts);
    setQuoteHighlightId(targetKey);
    requestAnimationFrame(() => {
      msgRefs.current[targetKey]?.scrollIntoView({
        behavior: "smooth",
        block: "center",
      });
    });
    window.setTimeout(() => setQuoteHighlightId(null), 2200);
  };

  return {
    scrollRef,
    msgRefs,
    jumpToQuoted,
    handleScroll,
    stickToBottomSignal,
    newMessagesBelowCount,
    clearNewMessagesBelow,
  };
}
