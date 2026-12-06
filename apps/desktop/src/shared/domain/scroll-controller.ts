import {
  computeScrollAction,
  countAppendedMessages,
  isNearBottom,
  type ScrollAction,
} from "./scroll";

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

/**
 * Single owner of chat viewport bottom-stickiness, jump detachment, and prepend preservation.
 * Sits behind `ScrollViewportPort` so DOM and fake test viewports share the exact state machine.
 */
export class ChatScrollController {
  private isAtBottom = true;
  private jumpLockActive = false;
  private prevThreadId: string | undefined = undefined;
  private prevCount = 0;
  private prevFirstKey = "";
  private prevLastKey = "";
  private prevScrollHeight = 0;

  getIsAtBottom(): boolean {
    return this.isAtBottom;
  }

  isJumpLocked(): boolean {
    return this.jumpLockActive;
  }

  onViewportScroll(viewport: ScrollViewportPort): {
    isAtBottom: boolean;
    reachedBottom: boolean;
  } {
    const atBottom = isNearBottom(viewport.scrollHeight, viewport.scrollTop, viewport.clientHeight);
    // Keep jump lock intact while smooth scroll leaves the bottom threshold (80px).
    if (this.jumpLockActive) {
      return { isAtBottom: false, reachedBottom: false };
    }
    this.isAtBottom = atBottom;
    return { isAtBottom: atBottom, reachedBottom: atBottom };
  }

  onContentResize(viewport: ScrollViewportPort | null): void {
    if (!viewport) return;
    if (this.isAtBottom && !this.jumpLockActive) {
      viewport.setScrollTop(viewport.scrollHeight);
    }
    this.prevScrollHeight = viewport.scrollHeight;
  }

  beginJump(): void {
    this.isAtBottom = false;
    this.jumpLockActive = true;
  }

  endJump(viewport: ScrollViewportPort | null): boolean {
    this.jumpLockActive = false;
    if (viewport) {
      this.isAtBottom = isNearBottom(
        viewport.scrollHeight,
        viewport.scrollTop,
        viewport.clientHeight,
      );
    }
    return this.isAtBottom;
  }

  scrollToBottom(viewport: ScrollViewportPort | null, smooth: boolean): void {
    this.isAtBottom = true;
    this.jumpLockActive = false;
    viewport?.scrollToBottom(smooth);
  }

  applyLayoutSnapshot<T>(
    snapshot: LayoutSnapshot<T>,
    viewport: ScrollViewportPort | null,
  ): LayoutTransitionResult {
    const threadChanged = this.prevThreadId !== snapshot.threadId;
    const nextCount = snapshot.visibleMessages.length;
    const action = computeScrollAction({
      threadChanged,
      quoteHighlightActive: snapshot.quoteHighlightActive,
      wasAtBottom: this.isAtBottom,
      prevCount: this.prevCount,
      nextCount,
      prevFirstKey: this.prevFirstKey,
      nextFirstKey: snapshot.firstKey,
      prevLastKey: this.prevLastKey,
      nextLastKey: snapshot.lastKey,
      lastMessageIsOutgoing: snapshot.lastMessageIsOutgoing,
    });

    let resetNewMessagesBelow = false;
    let appendedUnreadCount = 0;

    if (threadChanged || action === "to-bottom") {
      resetNewMessagesBelow = true;
    } else if (
      action === "none" &&
      snapshot.lastKey !== this.prevLastKey &&
      !snapshot.lastMessageIsOutgoing &&
      this.prevLastKey
    ) {
      appendedUnreadCount = countAppendedMessages(
        snapshot.visibleMessages,
        snapshot.keyOf,
        this.prevLastKey,
      );
    }

    if (viewport) {
      if (action === "to-bottom") {
        this.isAtBottom = true;
        this.jumpLockActive = false;
        viewport.setScrollTop(viewport.scrollHeight);
      } else if (action === "preserve-prepend") {
        const delta = viewport.scrollHeight - this.prevScrollHeight;
        if (delta > 0) {
          viewport.setScrollTop(viewport.scrollTop + delta);
        }
      }
      this.prevScrollHeight = viewport.scrollHeight;
    }

    this.prevThreadId = snapshot.threadId;
    this.prevCount = nextCount;
    this.prevFirstKey = snapshot.firstKey;
    this.prevLastKey = snapshot.lastKey;

    return {
      action,
      threadChanged,
      isAtBottom: this.isAtBottom,
      resetNewMessagesBelow,
      appendedUnreadCount,
    };
  }
}
