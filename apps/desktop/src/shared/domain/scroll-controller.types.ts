import type { ScrollAction } from "./scroll";

export interface ScrollViewportPort {
  readonly scrollHeight: number;
  readonly scrollTop: number;
  readonly clientHeight: number;
  scrollToBottom(smooth: boolean): void;
  setScrollTop(top: number): void;
}

export interface LayoutSnapshot<T> {
  readonly threadId: string | undefined;
  readonly visibleMessages: readonly T[];
  readonly firstKey: string;
  readonly lastKey: string;
  readonly lastMessageIsOutgoing: boolean;
  readonly quoteHighlightActive: boolean;
  readonly keyOf: (msg: T) => string;
}

export interface LayoutTransitionResult {
  readonly action: ScrollAction;
  readonly threadChanged: boolean;
  readonly isAtBottom: boolean;
  readonly resetNewMessagesBelow: boolean;
  readonly appendedUnreadCount: number;
}
