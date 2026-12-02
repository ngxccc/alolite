//! Auto-reply rule domain model, persistence, and incoming-message matching.

use std::path::Path;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

/// User-configured auto-reply rule evaluated against incoming messages.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct AutoReplyRule {
    pub id: String,
    pub keyword: String,
    /// `"contains"` (default), `"exact"`, or `"prefix"`.
    #[serde(default = "default_match_mode")]
    pub match_mode: String,
    pub reply_text: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Optional filter: `"all"`, `"direct"`, or `"group"`.
    #[serde(default = "default_scope")]
    pub scope: String,
}

fn default_match_mode() -> String {
    "contains".into()
}

fn default_true() -> bool {
    true
}

fn default_scope() -> String {
    "all".into()
}

fn next_rule_seq(rules: &[AutoReplyRule]) -> u64 {
    let max_suffix = rules
        .iter()
        .filter_map(|r| r.id.strip_prefix("rule_")?.parse::<u64>().ok())
        .max()
        .unwrap_or(0);
    max_suffix.max(rules.len() as u64).saturating_add(1)
}

/// Collection of [`AutoReplyRule`] values with monotonic `rule_<n>` ID allocation.
#[derive(Debug, Clone)]
pub struct AutoReplyRuleSet {
    rules: Vec<AutoReplyRule>,
    next_id: u64,
}

impl Default for AutoReplyRuleSet {
    fn default() -> Self {
        Self {
            rules: Vec::new(),
            next_id: 1,
        }
    }
}

impl AutoReplyRuleSet {
    /// Construct a rule set from persisted rules, starting ID allocation past any existing `rule_<n>` ID.
    pub fn from_rules(rules: Vec<AutoReplyRule>) -> Self {
        let next_id = next_rule_seq(&rules);
        Self { rules, next_id }
    }

    /// Borrow the active rules in order.
    pub fn rules(&self) -> &[AutoReplyRule] {
        &self.rules
    }

    /// Validate and append a new rule with a monotonic `rule_<n>` ID.
    ///
    /// # Errors
    /// Returns an error when `keyword` or `reply_text` is empty after trimming.
    pub fn add(
        &mut self,
        keyword: &str,
        reply_text: &str,
        match_mode: &str,
    ) -> Result<AutoReplyRule> {
        let kw = keyword.trim();
        let reply = reply_text.trim();
        if kw.is_empty() || reply.is_empty() {
            bail!("Cần cung cấp cả keyword và reply_text");
        }
        let mode = match match_mode.trim() {
            "" => "contains",
            m => m,
        };
        let id = format!("rule_{}", self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        let rule = AutoReplyRule {
            id,
            keyword: kw.to_string(),
            match_mode: mode.to_string(),
            reply_text: reply.to_string(),
            enabled: true,
            scope: "all".into(),
        };
        self.rules.push(rule.clone());
        Ok(rule)
    }

    /// Remove the rule matching `id`, returning `true` if a rule was removed.
    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.rules.len();
        self.rules.retain(|r| r.id != id);
        self.rules.len() < before
    }

    /// Remove all rules while keeping the monotonic ID sequence advancing.
    pub fn clear(&mut self) {
        self.rules.clear();
    }

    /// Replace all rules while ensuring future IDs remain strictly greater than any existing rule.
    pub fn replace(&mut self, rules: Vec<AutoReplyRule>) {
        self.next_id = self.next_id.max(next_rule_seq(&rules));
        self.rules = rules;
    }
}

/// Load persisted auto-reply rules from `path`, returning an empty list if absent.
pub fn load_autoreply_rules(path: impl AsRef<Path>) -> Vec<AutoReplyRule> {
    std::fs::read_to_string(path.as_ref())
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<AutoReplyRule>>(&s).ok())
        .unwrap_or_default()
}

/// Atomically persist `rules` to `path` with private permissions.
///
/// # Errors
/// Returns an error if JSON serialization or atomic file write fails.
pub fn save_autoreply_rules(path: impl AsRef<Path>, rules: &[AutoReplyRule]) -> Result<()> {
    let text = serde_json::to_string_pretty(rules)?;
    crate::data_dir::write_private_atomic(path.as_ref(), text.as_bytes())?;
    Ok(())
}

/// Match an incoming message against active auto-reply rules.
pub fn match_autoreply_rule(
    rules: &[AutoReplyRule],
    incoming_text: &str,
    is_group: bool,
) -> Option<AutoReplyRule> {
    let msg_lower = incoming_text.trim().to_lowercase();
    if msg_lower.is_empty() {
        return None;
    }
    for rule in rules {
        if !rule.enabled {
            continue;
        }
        let kw = rule.keyword.trim().to_lowercase();
        if kw.is_empty() || rule.reply_text.trim().is_empty() {
            continue;
        }
        match rule.scope.as_str() {
            "direct" if is_group => continue,
            "group" if !is_group => continue,
            _ => {}
        }
        let matched = match rule.match_mode.as_str() {
            "exact" => msg_lower == kw,
            "prefix" => msg_lower.starts_with(&kw),
            _ => msg_lower.contains(&kw),
        };
        if matched {
            return Some(rule.clone());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autoreply_rules_match_contains_exact_prefix_and_scope() {
        let rules = vec![
            AutoReplyRule {
                id: "1".into(),
                keyword: "báo giá".into(),
                match_mode: "contains".into(),
                reply_text: "Chào bạn, bảng giá ở đây!".into(),
                enabled: true,
                scope: "direct".into(),
            },
            AutoReplyRule {
                id: "2".into(),
                keyword: "/ping".into(),
                match_mode: "prefix".into(),
                reply_text: "pong!".into(),
                enabled: true,
                scope: "all".into(),
            },
        ];

        assert!(match_autoreply_rule(&rules, "Cho mình xin BÁO GIÁ nhé", false).is_some());
        assert!(match_autoreply_rule(&rules, "Cho mình xin báo giá nhé", true).is_none());
        let hit = match_autoreply_rule(&rules, "/ping server", true).unwrap();
        assert_eq!(hit.reply_text, "pong!");
    }

    #[test]
    fn autoreply_rule_set_allocates_monotonic_ids_after_deletions_and_clear() {
        let mut set = AutoReplyRuleSet::default();
        let r1 = set.add("giá", "100k", "contains").unwrap();
        let r2 = set.add("ship", "free", "contains").unwrap();
        let r3 = set.add("hi", "hello", "exact").unwrap();
        assert_eq!(r1.id, "rule_1");
        assert_eq!(r2.id, "rule_2");
        assert_eq!(r3.id, "rule_3");

        // Deleting a middle rule and a tail rule must never allow ID reuse.
        assert!(set.remove("rule_2"));
        assert!(set.remove("rule_3"));
        let r4 = set.add("addr", "hcm", "prefix").unwrap();
        assert_eq!(r4.id, "rule_4");
        assert_eq!(
            set.rules()
                .iter()
                .map(|r| r.id.as_str())
                .collect::<Vec<_>>(),
            vec!["rule_1", "rule_4"]
        );

        // Clearing all rules also keeps the sequence monotonic.
        set.clear();
        assert!(set.rules().is_empty());
        let r5 = set.add("help", "ok", "contains").unwrap();
        assert_eq!(r5.id, "rule_5");
    }

    #[test]
    fn autoreply_rule_set_from_rules_starts_past_highest_existing_id() {
        let existing = vec![
            AutoReplyRule {
                id: "rule_1".into(),
                keyword: "a".into(),
                match_mode: "contains".into(),
                reply_text: "1".into(),
                enabled: true,
                scope: "all".into(),
            },
            AutoReplyRule {
                id: "rule_4".into(),
                keyword: "b".into(),
                match_mode: "exact".into(),
                reply_text: "2".into(),
                enabled: true,
                scope: "all".into(),
            },
        ];
        let mut set = AutoReplyRuleSet::from_rules(existing);
        let added = set.add("c", "3", "prefix").unwrap();
        assert_eq!(added.id, "rule_5");
    }

    #[test]
    fn autoreply_rule_set_rejects_empty_keyword_or_reply() {
        let mut set = AutoReplyRuleSet::default();
        assert!(set.add("   ", "reply", "contains").is_err());
        assert!(set.add("kw", "  ", "contains").is_err());
        assert!(set.rules().is_empty());
    }
}
