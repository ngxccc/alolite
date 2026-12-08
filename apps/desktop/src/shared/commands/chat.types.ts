export interface LocalHistoryCursor {
  beforeTs?: number | null;
  beforeMsgId?: string | null;
  limit?: number | null;
}
