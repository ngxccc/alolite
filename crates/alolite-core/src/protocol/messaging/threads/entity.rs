use serde::{Deserialize, Serialize};

use super::message::ChatMessage;
use crate::clock;
use crate::protocol::messaging::unread::UnreadState;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct Thread {
    #[serde(default)]
    pub presentation: SidebarPresentation,
    pub id: String,
    pub name: String,
    pub preview: String,
    pub time: String,
    pub avatar: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phone: Option<String>,
    pub is_group: bool,
    pub messages: Vec<ChatMessage>,
    #[serde(default)]
    pub pinned_messages: Vec<ChatMessage>,
    #[serde(default)]
    pub unread: UnreadState,
}

/// Durable sidebar metadata, including metadata-only startup snapshots.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
#[serde(default)]
pub struct SidebarPresentation {
    pub members: Vec<SidebarMember>,
    /// Server `totalMember` only; never inferred from message senders or avatar samples.
    pub member_count: Option<u64>,
    pub last_message_ts: i64,
    pub last_message_id: String,
    pub last_sender: String,
    pub last_sender_id: String,
    pub last_outgoing: bool,
    pub pinned: bool,
    pub muted: bool,
    pub hidden: bool,
    pub archived: bool,
    pub creator_id: Option<String>,
    pub admin_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_settings: Option<GroupSettings>,
}

/// Group permission & behavior flags (`GroupInfo.setting`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
#[serde(default)]
pub struct GroupSettings {
    /// Restrict changing group name & avatar to owner/admins (`blockName` = 1).
    pub block_name: bool,
    /// Restrict pinning messages, notes & polls to owner/admins (`setTopicOnly` = 1).
    pub set_topic_only: bool,
    /// Restrict creating notes & reminders to owner/admins (`lockCreatePost` = 1).
    pub lock_create_post: bool,
    /// Restrict creating polls to owner/admins (`lockCreatePoll` = 1).
    pub lock_create_poll: bool,
    /// Restrict sending messages to owner/admins (`lockSendMsg` = 1).
    pub lock_send_msg: bool,
    /// Require owner/admin approval for new members (`joinAppr` = 1).
    pub join_appr: bool,
    /// Highlight messages from owner/admins (`signAdminMsg` = 1).
    pub sign_admin_msg: bool,
    /// Allow new members to read recent messages (`enableMsgHistory` = 1).
    pub enable_msg_history: bool,
    /// Hide member list from non-admins (`lockViewMember` = 1).
    pub lock_view_member: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
#[serde(default)]
pub struct SidebarMember {
    pub id: String,
    pub name: String,
    pub avatar: Option<String>,
}

impl Thread {
    pub const GROUP_ADMIN_DELETE_WINDOW_MS: i64 = 24 * 60 * 60 * 1000;

    pub fn can_admin_delete_message_at(
        &self,
        actor_uid: &str,
        msg: &ChatMessage,
        now_ms: i64,
    ) -> bool {
        let actor = actor_uid.trim();
        if !self.is_group
            || actor.is_empty()
            || actor == "0"
            || msg.is_recalled_message()
            || msg.id.is_empty()
            || msg.id.starts_with("out_")
            || msg.id.starts_with("local_")
        {
            return false;
        }
        let msg_ts = clock::normalize_ts_ms(msg.ts);
        if msg_ts > 0 && now_ms.saturating_sub(msg_ts) > Self::GROUP_ADMIN_DELETE_WINDOW_MS {
            return false;
        }
        let creator = self
            .presentation
            .creator_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "0");
        if creator == Some(actor) {
            return true;
        }
        let is_admin = self
            .presentation
            .admin_ids
            .iter()
            .any(|id| id.trim() == actor);
        if !is_admin {
            return false;
        }
        let sender = if msg.is_outgoing {
            Some(actor)
        } else {
            msg.sender_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty() && *s != "0")
        };
        match sender {
            Some(uid) if creator == Some(uid) => false,
            Some(uid)
                if uid != actor
                    && self
                        .presentation
                        .admin_ids
                        .iter()
                        .any(|id| id.trim() == uid) =>
            {
                false
            }
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::messaging::model::{DeliveryState, MessageKind};

    #[test]
    fn legacy_message_and_thread_defaults_roundtrip() {
        let message: ChatMessage = serde_json::from_value(serde_json::json!({
            "id": "msg-0001", "sender": "user-1", "text": "Hello",
            "time": "", "is_outgoing": false, "ts": 1
        }))
        .unwrap();
        assert_eq!(message.kind, MessageKind::Unknown);
        assert_eq!(message.delivery, DeliveryState::default());

        let thread: Thread = serde_json::from_value(serde_json::json!({
            "id": "thread-1", "name": "Example", "preview": "", "time": "",
            "avatar": null, "is_group": false, "messages": []
        }))
        .unwrap();
        assert_eq!(thread.presentation, SidebarPresentation::default());
        assert_eq!(thread.unread, UnreadState::default());
    }

    #[test]
    fn can_admin_delete_message_enforces_creator_and_admin_hierarchy() {
        let mut thread = Thread {
            id: "g555001".into(),
            is_group: true,
            presentation: SidebarPresentation {
                creator_id: Some("100".into()),
                admin_ids: vec!["200".into(), "201".into()],
                ..Default::default()
            },
            ..Default::default()
        };
        let now = 1_800_000_000_000i64;
        let recent_ts = now - 60_000;
        let expired_ts = now - Thread::GROUP_ADMIN_DELETE_WINDOW_MS - 1;
        let member_msg = ChatMessage {
            id: "9001".into(),
            sender_id: Some("300".into()),
            ts: recent_ts,
            ..Default::default()
        };
        let other_admin_msg = ChatMessage {
            id: "9002".into(),
            sender_id: Some("201".into()),
            ts: recent_ts,
            ..Default::default()
        };
        let creator_msg = ChatMessage {
            id: "9003".into(),
            sender_id: Some("100".into()),
            ts: recent_ts,
            ..Default::default()
        };
        let recalled_msg = ChatMessage {
            id: "9004".into(),
            sender_id: Some("300".into()),
            ts: recent_ts,
            kind: MessageKind::Recall,
            ..Default::default()
        };
        let expired_msg = ChatMessage {
            id: "9005".into(),
            sender_id: Some("300".into()),
            ts: expired_ts,
            ..Default::default()
        };

        assert!(thread.can_admin_delete_message_at("100", &member_msg, now));
        assert!(thread.can_admin_delete_message_at("100", &other_admin_msg, now));
        assert!(thread.can_admin_delete_message_at("200", &member_msg, now));
        assert!(!thread.can_admin_delete_message_at("200", &other_admin_msg, now));
        assert!(!thread.can_admin_delete_message_at("200", &creator_msg, now));
        assert!(!thread.can_admin_delete_message_at("300", &member_msg, now));
        assert!(!thread.can_admin_delete_message_at("100", &recalled_msg, now));
        assert!(!thread.can_admin_delete_message_at("100", &expired_msg, now));

        thread.is_group = false;
        assert!(!thread.can_admin_delete_message_at("100", &member_msg, now));
    }

    #[test]
    fn recall_policy_preserves_original_content_and_blocks_admin_delete() {
        use crate::protocol::messaging::threads::{RecallPolicy, RECALLED_PLACEHOLDER};

        let mut preserved = ChatMessage {
            id: "m10".into(),
            kind: MessageKind::Text,
            sender_id: Some("300".into()),
            text: "Original message".into(),
            ts: 1_000,
            time: "10:00".into(),
            link_url: Some("https://example.com".into()),
            ..Default::default()
        };
        let undo_pkt = ChatMessage {
            id: "m10".into(),
            kind: MessageKind::Recall,
            text: RECALLED_PLACEHOLDER.into(),
            ts: 5_000,
            time: "10:05".into(),
            is_recalled: true,
            ..Default::default()
        };

        preserved.reconcile_incoming_with_policy(undo_pkt.clone(), false, RecallPolicy::Preserve);
        assert!(preserved.is_recalled);
        assert_eq!(preserved.text, "Original message");
        assert_eq!(preserved.kind, MessageKind::Text);
        assert_eq!(preserved.ts, 1_000);
        assert_eq!(preserved.link_url.as_deref(), Some("https://example.com"));

        // QC-5: Preserved recalled message with Text kind is still blocked from admin delete (INV-R4).
        let thread = Thread {
            id: "group_1".into(),
            is_group: true,
            presentation: SidebarPresentation {
                creator_id: Some("100".into()),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(!thread.can_admin_delete_message_at("100", &preserved, 1_500));

        // Overwrite policy clears content and keeps original timestamp (INV-R2).
        let mut overwritten = ChatMessage {
            id: "m10".into(),
            kind: MessageKind::Text,
            text: "Original message".into(),
            ts: 1_000,
            link_url: Some("https://example.com".into()),
            ..Default::default()
        };
        overwritten.reconcile_incoming_with_policy(undo_pkt, false, RecallPolicy::Overwrite);
        assert!(overwritten.is_recalled);
        assert_eq!(overwritten.text, RECALLED_PLACEHOLDER);
        assert_eq!(overwritten.kind, MessageKind::Recall);
        assert_eq!(overwritten.ts, 1_000);
        assert!(overwritten.link_url.is_none());
    }
}
