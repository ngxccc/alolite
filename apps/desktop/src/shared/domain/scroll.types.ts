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
