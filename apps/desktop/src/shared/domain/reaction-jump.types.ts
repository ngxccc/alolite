export interface ReactionJumpTarget {
  readonly index: number;
  readonly msgKey: string;
  readonly msgId: string;
  readonly clientMsgId: string;
  readonly reactionId: string;
  readonly reactIcon: string;
  readonly senderName: string | null;
}

export interface ReactionJumpVisibilityInput {
  readonly hasTarget: boolean;
  readonly unreadJumpVisible: boolean;
  readonly targetAlreadyVisible: boolean;
}
