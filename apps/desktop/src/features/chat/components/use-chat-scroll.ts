import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { ChatMessage, Thread } from "@/shared/types/ipc.generated";
import { resolveMessageDomKey, uniqueReferenceIndex } from "@/shared/domain/messages";
import { ChatScrollController, type ScrollViewportPort } from "@/shared/domain/scroll-controller";
import { useChatStore, useUIStore } from "@/stores";

interface UseChatScrollOptions {
  thread?: Thread;
  visibleMessages: ChatMessage[];
  quoteHighlightId: string | null;
  onViewportLayoutChange?: () => void;
  scrollToKey?: (targetKey: string, fallbackIds: readonly string[]) => boolean;
}

function messageEdgeKey(msg?: ChatMessage): string {
  if (!msg) return "";
  return `${msg.id || msg.client_message_id || ""}:${msg.ts}`;
}

function toViewportPort(el: HTMLDivElement | null): ScrollViewportPort | null {
  if (!el) return null;
  return {
    get scrollHeight() {
      return el.scrollHeight;
    },
    get scrollTop() {
      return el.scrollTop;
    },
    get clientHeight() {
      return el.clientHeight;
    },
    scrollToBottom(smooth: boolean) {
      el.scrollTo({ top: el.scrollHeight, behavior: smooth ? "smooth" : "auto" });
    },
    setScrollTop(top: number) {
      el.scrollTop = top;
    },
  };
}

export function useChatScroll({
  thread,
  visibleMessages,
  quoteHighlightId,
  onViewportLayoutChange,
  scrollToKey,
}: UseChatScrollOptions) {
  const setQuoteHighlightId = useChatStore((s) => s.setQuoteHighlightId);
  const setRenderLimit = useChatStore((s) => s.setRenderLimit);
  const showToast = useUIStore((s) => s.showToast);

  const scrollRef = useRef<HTMLDivElement | null>(null);
  const contentRef = useRef<HTMLDivElement | null>(null);
  const msgRefs = useRef<Record<string, HTMLDivElement | null>>({});
  const controllerRef = useRef<ChatScrollController | null>(null);
  controllerRef.current ??= new ChatScrollController();

  const visibleMessagesRef = useRef<ChatMessage[]>(visibleMessages);
  visibleMessagesRef.current = visibleMessages;
  const highlightTimerRef = useRef<number | null>(null);
  const onViewportLayoutChangeRef = useRef(onViewportLayoutChange);
  onViewportLayoutChangeRef.current = onViewportLayoutChange;
  const scrollToKeyRef = useRef(scrollToKey);
  scrollToKeyRef.current = scrollToKey;

  const [isAtBottom, setIsAtBottom] = useState(true);
  const [newMessagesBelowCount, setNewMessagesBelowCount] = useState(0);

  const visibleCount = visibleMessages.length;
  const firstKey = messageEdgeKey(visibleMessages[0]);
  const lastMsg = visibleMessages.at(-1);
  const lastKey = messageEdgeKey(lastMsg);
  const lastIsOutgoing = Boolean(lastMsg?.is_outgoing);

  useEffect(() => {
    return () => {
      if (highlightTimerRef.current !== null) {
        window.clearTimeout(highlightTimerRef.current);
      }
    };
  }, []);

  useEffect(() => {
    const content = contentRef.current;
    if (!content || typeof ResizeObserver === "undefined") return;

    const observer = new ResizeObserver(() => {
      controllerRef.current?.onContentResize(toViewportPort(scrollRef.current));
      onViewportLayoutChangeRef.current?.();
    });
    observer.observe(content);
    return () => observer.disconnect();
  }, []);

  const handleScroll = useCallback(() => {
    const viewport = toViewportPort(scrollRef.current);
    const controller = controllerRef.current;
    if (!viewport || !controller) return;
    const state = controller.onViewportScroll(viewport);
    setIsAtBottom(state.isAtBottom);
    if (state.reachedBottom) {
      setNewMessagesBelowCount(0);
    }
  }, []);

  const scrollToBottom = useCallback((smooth = true) => {
    const controller = controllerRef.current;
    if (!controller) return;
    controller.scrollToBottom(toViewportPort(scrollRef.current), smooth);
    setIsAtBottom(true);
    setNewMessagesBelowCount(0);
  }, []);

  useLayoutEffect(() => {
    const controller = controllerRef.current;
    if (!controller) return;

    const transition = controller.applyLayoutSnapshot(
      {
        threadId: thread?.id,
        visibleMessages: visibleMessagesRef.current,
        firstKey,
        lastKey,
        lastMessageIsOutgoing: lastIsOutgoing,
        quoteHighlightActive: Boolean(quoteHighlightId),
        keyOf: messageEdgeKey,
      },
      toViewportPort(scrollRef.current),
    );

    setIsAtBottom(transition.isAtBottom);
    if (transition.resetNewMessagesBelow) {
      setNewMessagesBelowCount(0);
    } else if (transition.appendedUnreadCount > 0) {
      setNewMessagesBelowCount((c) => c + transition.appendedUnreadCount);
    }
  }, [thread?.id, visibleCount, firstKey, lastKey, lastIsOutgoing, quoteHighlightId]);

  const scheduleHighlightClear = useCallback(() => {
    if (highlightTimerRef.current !== null) {
      window.clearTimeout(highlightTimerRef.current);
    }
    highlightTimerRef.current = window.setTimeout(() => {
      highlightTimerRef.current = null;
      setQuoteHighlightId(null);
      const controller = controllerRef.current;
      if (controller) {
        setIsAtBottom(controller.endJump(toViewportPort(scrollRef.current)));
      }
    }, 2200);
  }, [setQuoteHighlightId]);

  const scrollNodeIntoView = useCallback(
    (targetKey: string, fallbackIds: readonly string[], doubleFrame: boolean) => {
      const findMountedNode = (): HTMLDivElement | null => {
        const direct = msgRefs.current[targetKey];
        if (direct) return direct;
        for (const fallback of fallbackIds) {
          if (fallback && msgRefs.current[fallback]) {
            return msgRefs.current[fallback] ?? null;
          }
        }
        return null;
      };

      const scrollNow = () => {
        const node = findMountedNode();
        if (node) {
          node.scrollIntoView({
            behavior: "smooth",
            block: "center",
          });
          return;
        }
        // Row is outside the virtualizer window: jump virtualizer first, then refine once mounted.
        if (scrollToKeyRef.current?.(targetKey, fallbackIds)) {
          requestAnimationFrame(() => {
            findMountedNode()?.scrollIntoView({
              behavior: "auto",
              block: "center",
            });
          });
        }
      };
      if (doubleFrame) {
        requestAnimationFrame(() => {
          requestAnimationFrame(scrollNow);
        });
      } else {
        requestAnimationFrame(scrollNow);
      }
    },
    [],
  );

  const scrollToMessageIndex = useCallback(
    (idx: number) => {
      if (!thread) return false;
      const target = thread.messages[idx];
      if (!target) return false;
      controllerRef.current?.beginJump();
      setIsAtBottom(false);

      const neededLimit = thread.messages.length - idx;
      const needsExpand = neededLimit > visibleMessagesRef.current.length;
      if (needsExpand) {
        setRenderLimit(thread.id, neededLimit + 20);
      }

      const targetKey = resolveMessageDomKey(target, idx);
      setQuoteHighlightId(targetKey);
      scrollNodeIntoView(
        targetKey,
        [target.id, target.client_message_id ?? ""].filter(Boolean),
        needsExpand,
      );
      scheduleHighlightClear();
      return true;
    },
    [thread, setQuoteHighlightId, setRenderLimit, scrollNodeIntoView, scheduleHighlightClear],
  );

  const jumpToMessageKey = useCallback(
    (msgKey: string) => {
      if (!msgKey) return false;
      controllerRef.current?.beginJump();
      setIsAtBottom(false);
      setQuoteHighlightId(msgKey);
      scrollNodeIntoView(msgKey, [], false);
      scheduleHighlightClear();
      return true;
    },
    [setQuoteHighlightId, scrollNodeIntoView, scheduleHighlightClear],
  );

  const jumpToQuoted = useCallback(
    (msg: ChatMessage) => {
      if (!thread) return;
      const idx =
        (msg.reply_to_id ? uniqueReferenceIndex(thread.messages, msg.reply_to_id) : null) ??
        (msg.reply_to_text ? uniqueReferenceIndex(thread.messages, msg.reply_to_text) : null);
      if (idx === null) {
        showToast("Không tìm thấy tin nhắn gốc duy nhất trong lịch sử đang tải");
        return;
      }
      scrollToMessageIndex(idx);
    },
    [thread, scrollToMessageIndex, showToast],
  );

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

  const isMessageVisibleInViewport = useCallback(
    (msgKey: string, fallbackIds: readonly string[] = []) => {
      const container = scrollRef.current;
      let node = msgRefs.current[msgKey];
      if (!node) {
        for (const fallback of fallbackIds) {
          if (fallback && msgRefs.current[fallback]) {
            node = msgRefs.current[fallback];
            break;
          }
        }
      }
      if (!container || !node) return false;
      const containerRect = container.getBoundingClientRect();
      const nodeRect = node.getBoundingClientRect();
      return nodeRect.bottom >= containerRect.top && nodeRect.top <= containerRect.bottom;
    },
    [],
  );

  return {
    scrollRef,
    contentRef,
    msgRefs,
    isAtBottom,
    newMessagesBelowCount,
    handleScroll,
    scrollToBottom,
    jumpToMessageKey,
    jumpToQuoted,
    jumpToMessageById,
    isMessageVisibleInViewport,
  };
}
