//! Reaction event ordering, deduplication ledger, and snapshot merging.

use std::collections::BTreeMap;

use super::icons::emoji_for_type;
use super::types::{
    ReactionCoverage, ReactionEvent, ReactionSnapshotProvenance, ReactionSummary, ReactionVersion,
};

fn known_id(id: &str) -> bool {
    !id.is_empty() && id != "0"
}

fn id_order(a: &str, b: &str) -> std::cmp::Ordering {
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

fn event_order(a: &ReactionEvent, b: &ReactionEvent) -> std::cmp::Ordering {
    alolite_common::clock::normalize_ts_ms(a.ts)
        .cmp(&alolite_common::clock::normalize_ts_ms(b.ts))
        .then_with(|| id_order(&a.client_event_id, &b.client_event_id))
        .then_with(|| id_order(&a.event_id, &b.event_id))
        // Without ordering IDs a clear wins an indistinguishable timestamp.
        .then_with(|| (a.r_type == -1).cmp(&(b.r_type == -1)))
}

fn same_event(a: &ReactionEvent, b: &ReactionEvent) -> bool {
    if known_id(&a.event_id) && known_id(&b.event_id) && a.event_id == b.event_id {
        return true;
    }
    if known_id(&a.client_event_id)
        && known_id(&b.client_event_id)
        && a.client_event_id == b.client_event_id
    {
        return true;
    }
    if known_id(&a.event_id)
        || known_id(&b.event_id)
        || known_id(&a.client_event_id)
        || known_id(&b.client_event_id)
    {
        return false;
    }
    a.ts > 0
        && b.ts > 0
        && alolite_common::clock::normalize_ts_ms(a.ts)
            == alolite_common::clock::normalize_ts_ms(b.ts)
        && a.r_type == b.r_type
}

impl From<&ReactionEvent> for ReactionVersion {
    fn from(event: &ReactionEvent) -> Self {
        Self {
            ts: alolite_common::clock::normalize_ts_ms(event.ts),
            event_id: event.event_id.clone(),
            client_event_id: event.client_event_id.clone(),
            ..Default::default()
        }
    }
}

impl ReactionVersion {
    pub fn precedes(&self, event: &ReactionEvent) -> bool {
        event_order(
            &ReactionEvent {
                ts: self.ts,
                event_id: self.event_id.clone(),
                client_event_id: self.client_event_id.clone(),
                ..Default::default()
            },
            event,
        )
        .is_lt()
    }

    pub fn record(
        &mut self,
        summaries: &mut Vec<ReactionSummary>,
        event: &ReactionEvent,
        authoritative: bool,
    ) -> bool {
        if !self.ledger_initialized {
            for summary in summaries.iter() {
                if let (Some(kind), Some(n)) =
                    (summary.r_type, summary.reactor_counts.get(&event.sender_id))
                {
                    self.baseline.insert(kind, *n);
                }
            }
            // Old cache cursors have no event type. Retain their known identity without guessing one.
            if known_id(&self.event_id) || known_id(&self.client_event_id) {
                self.events.push(ReactionEvent {
                    ts: self.ts,
                    event_id: self.event_id.clone(),
                    client_event_id: self.client_event_id.clone(),
                    r_type: -2,
                    sender_id: event.sender_id.clone(),
                    ..Default::default()
                });
            }
            self.ledger_initialized = true;
            self.snapshot_baseline = authoritative;
        }
        if self
            .events
            .iter()
            .chain(&self.covered_events)
            .any(|seen| same_event(seen, event))
        {
            return false;
        }
        self.events.push(event.clone());
        self.events.sort_by(event_order);
        if self.precedes(event) {
            self.ts = alolite_common::clock::normalize_ts_ms(event.ts);
            self.event_id = event.event_id.clone();
            self.client_event_id = event.client_event_id.clone();
        }
        self.rebuild(summaries, &event.sender_id);
        true
    }

    pub fn rebuild(&self, summaries: &mut Vec<ReactionSummary>, sender: &str) {
        apply_reaction_event(
            summaries,
            &ReactionEvent {
                sender_id: sender.into(),
                r_type: -1,
                ..Default::default()
            },
        );
        for (kind, n) in &self.baseline {
            add(
                summaries,
                Some(*kind),
                emoji_for_type(*kind).into(),
                *n,
                false,
                Some(sender),
            );
        }
        for event in &self.events {
            if event.r_type >= -1 && !(self.snapshot_baseline && event.historical) {
                apply_reaction_event(summaries, event);
            }
        }
    }
}

pub(super) fn add(
    out: &mut Vec<ReactionSummary>,
    r_type: Option<i32>,
    emoji: String,
    n: u64,
    lower: bool,
    user: Option<&str>,
) {
    let index = out
        .iter()
        .position(|r| r.r_type == r_type && r.emoji == emoji);
    let i = index.unwrap_or_else(|| {
        out.push(ReactionSummary {
            emoji,
            r_type,
            ..Default::default()
        });
        out.len() - 1
    });
    let summary = &mut out[i];
    summary.count = summary.count.saturating_add(n);
    summary.count_is_lower_bound |= lower;
    if let Some(user) = user.filter(|s| !s.is_empty()) {
        if !summary.reactor_ids.iter().any(|s| s == user) {
            summary.reactor_ids.push(user.into());
        }
        let c = summary.reactor_counts.entry(user.into()).or_default();
        *c = c.saturating_add(n);
    }
}

/// Merge snapshot reactors that have no local event ledger; never rewind tracked reactors.
pub fn merge_untracked_snapshot(
    summaries: &mut Vec<ReactionSummary>,
    incoming: &[ReactionSummary],
    tracked: &BTreeMap<String, ReactionVersion>,
    replace_missing: bool,
) {
    let users: std::collections::BTreeSet<_> = incoming
        .iter()
        .chain(summaries.iter().filter(|_| replace_missing))
        .flat_map(|s| s.reactor_counts.keys())
        .filter(|user| !tracked.contains_key(*user))
        .cloned()
        .collect();
    for user in users {
        apply_reaction_event(
            summaries,
            &ReactionEvent {
                sender_id: user.clone(),
                r_type: -1,
                ..Default::default()
            },
        );
        for summary in incoming {
            if let Some(n) = summary.reactor_counts.get(&user) {
                add(
                    summaries,
                    summary.r_type,
                    summary.emoji.clone(),
                    *n,
                    summary.count_is_lower_bound,
                    Some(&user),
                );
            }
        }
    }
}

pub fn legacy_emojis(summaries: &[ReactionSummary]) -> Vec<String> {
    summaries
        .iter()
        .filter(|s| s.count > 0)
        .map(|s| s.emoji.clone())
        .collect()
}

/// Apply one deduplicated incremental event. The caller owns replay/order handling.
pub fn apply_reaction_event(summaries: &mut Vec<ReactionSummary>, event: &ReactionEvent) {
    if event.r_type == -1 {
        for summary in summaries.iter_mut() {
            if let Some(n) = summary.reactor_counts.remove(&event.sender_id) {
                summary.count = summary.count.saturating_sub(n);
                summary.reactor_ids.retain(|id| id != &event.sender_id);
            }
        }
        summaries.retain(|s| s.count > 0);
    } else {
        add(
            summaries,
            Some(event.r_type),
            event.emoji.clone(),
            1,
            false,
            Some(&event.sender_id),
        );
    }
}

impl ReactionSnapshotProvenance {
    /// A stale baseline cannot erase a newer live event or a clear tombstone.
    pub fn accepts_snapshot(
        &self,
        incoming: &Self,
        versions: &BTreeMap<String, ReactionVersion>,
        network_fresh: bool,
    ) -> bool {
        if !network_fresh && !versions.is_empty() {
            return false;
        }
        if self.captured_at_ms > 0 && incoming.captured_at_ms <= self.captured_at_ms {
            return false;
        }
        let latest_live = versions
            .values()
            .flat_map(|v| v.events.iter().chain(&v.covered_events))
            .filter(|e| !e.historical)
            .map(|e| alolite_common::clock::normalize_ts_ms(e.ts))
            .max()
            .unwrap_or(0);
        latest_live == 0 || incoming.captured_at_ms >= latest_live
    }
}

impl ReactionCoverage {
    pub fn record_unresolved(&mut self, event: &ReactionEvent) {
        if !self.unresolved.iter().any(|old| {
            old.thread_id == event.thread_id
                && old.message_id == event.message_id
                && old.client_message_id == event.client_message_id
                && old.sender_id == event.sender_id
                && same_event(old, event)
        }) {
            self.unresolved.push(event.clone());
        }
    }

    pub fn is_complete(&self) -> bool {
        self.unresolved.is_empty()
    }
}
