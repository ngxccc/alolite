export interface CollapsedPollActivityInfo {
  count: number;
  multipleActors: boolean;
}

export interface PollTimelineProjection {
  readonly primaryPollKeys: Map<number, string>;
  readonly hiddenPollActivityKeys: Set<string>;
  readonly pollActivitySummaryByKey: Map<string, CollapsedPollActivityInfo>;
  readonly pollCountByPollId: Map<number, number>;
}
