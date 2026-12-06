export interface ScrollDecisionInput {
  threadChanged: boolean;
  quoteHighlightActive: boolean;
  wasAtBottom: boolean;
  prevCount: number;
  nextCount: number;
  prevFirstKey: string;
  nextFirstKey: string;
  prevLastKey: string;
  nextLastKey: string;
  lastMessageIsOutgoing: boolean;
}

export type ScrollAction = "to-bottom" | "preserve-prepend" | "none";

export function computeScrollAction(input: ScrollDecisionInput): ScrollAction {
  if (input.threadChanged) {
    return input.quoteHighlightActive ? "none" : "to-bottom";
  }

  const appended =
    input.nextLastKey !== input.prevLastKey ||
    (input.nextCount > input.prevCount && input.nextFirstKey === input.prevFirstKey);

  if (appended) {
    return input.lastMessageIsOutgoing || input.wasAtBottom ? "to-bottom" : "none";
  }

  const prepended =
    input.nextCount > input.prevCount &&
    input.nextFirstKey !== input.prevFirstKey &&
    input.nextLastKey === input.prevLastKey;

  if (prepended) {
    return "preserve-prepend";
  }

  return "none";
}

export function isNearBottom(
  scrollHeight: number,
  scrollTop: number,
  clientHeight: number,
  thresholdPx = 80,
): boolean {
  return scrollHeight - scrollTop - clientHeight < thresholdPx;
}

export function shouldAutoStickOnResize(input: {
  isAtBottom: boolean;
  suspendAutoStick: boolean;
}): boolean {
  return input.isAtBottom && !input.suspendAutoStick;
}

export function countAppendedMessages<T>(
  messages: readonly T[],
  keyOf: (msg: T) => string,
  prevLastKey: string,
): number {
  if (!prevLastKey || messages.length === 0) return 0;
  for (let i = messages.length - 1; i >= 0; i--) {
    const item = messages[i];
    if (item && keyOf(item) === prevLastKey) {
      return messages.length - 1 - i;
    }
  }
  return 1;
}
