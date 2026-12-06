import { useCallback, useLayoutEffect, useRef, useState } from "react";
import type { ChatMessage, Thread } from "@/shared/types/ipc.generated";
import { uniqueReferenceIndex } from "@/shared/domain/messages";
import { computeScrollAction, countAppendedMessages, isNearBottom } from "@/shared/domain/scroll";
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
  const setRenderLimit = useChatStore((s) => s.setRenderLimit);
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

  const scrollToMessageIndex = useCallback(
    (idx: number) => {
      if (!thread) return false;
      const target = thread.messages[idx];
      if (!target) return false;
      wasAtBottomRef.current = false;
      const neededLimit = thread.messages.length - idx;
      const needsExpand = neededLimit > visibleMessagesRef.current.length;
      if (needsExpand) {
        setRenderLimit(thread.id, neededLimit + 20);
      }
      const targetKey = target.id || target.client_message_id || `${target.ts}_${idx}`;
      setQuoteHighlightId(targetKey);
      const scrollNow = () => {
        const node =
          msgRefs.current[targetKey] ??
          (target.id ? msgRefs.current[target.id] : undefined) ??
          (target.client_message_id ? msgRefs.current[target.client_message_id] : undefined);
        node?.scrollIntoView({
          behavior: "smooth",
          block: "center",
        });
      };
      if (needsExpand) {
        requestAnimationFrame(() => {
          requestAnimationFrame(scrollNow);
        });
      } else {
        requestAnimationFrame(scrollNow);
      }
      window.setTimeout(() => setQuoteHighlightId(null), 2200);
      return true;
    },
    [thread, setQuoteHighlightId, setRenderLimit],
  );

  const jumpToQuoted = (msg: ChatMessage) => {
    if (!thread) return;
    const ref = msg.reply_to_id ?? msg.reply_to_text ?? "";
    const idx = uniqueReferenceIndex(thread.messages, ref);
    if (idx === null) {
      showToast("Không tìm thấy tin nhắn gốc duy nhất trong lịch sử đang tải");
      return;
    }
    scrollToMessageIndex(idx);
  };

  const jumpToMessageById = useCallback(
    (msgId: string, clientMsgId?: string) => {
      if (!thread) return false;
      const targetId = msgId.trim();
      const targetClientId = (clientMsgId ?? "").trim();
      const idx = thread.messages.findIndex(
        (m) =>
          (Boolean(targetId) && m.id === targetId) ||
          (Boolean(targetClientId) && m.client_message_id === targetClientId),
      );
      if (idx < 0) {
        showToast("Không tìm thấy tin nhắn trong lịch sử đang tải");
        return false;
      }
      return scrollToMessageIndex(idx);
    },
    [thread, scrollToMessageIndex, showToast],
  );

  const isMessageVisibleInViewport = useCallback((msgKey: string) => {
    const container = scrollRef.current;
    const node = msgRefs.current[msgKey];
    if (!container || !node) return false;
    const containerRect = container.getBoundingClientRect();
    const nodeRect = node.getBoundingClientRect();
    return nodeRect.bottom >= containerRect.top && nodeRect.top <= containerRect.bottom;
  }, []);

  return {
    scrollRef,
    msgRefs,
    jumpToQuoted,
    jumpToMessageById,
    isMessageVisibleInViewport,
    handleScroll,
    stickToBottomSignal,
    newMessagesBelowCount,
    clearNewMessagesBelow,
  };
}
