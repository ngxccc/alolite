use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::message::ChatMessage;
use crate::clock;
use crate::protocol::messaging::unread::UnreadState;
use crate::protocol::wire::{field_str, WireData};

#[derive(Debug, Clone, Default, Serialize, Deserialize, specta::Type)]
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
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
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
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(default)]
pub struct SidebarMember {
    pub id: String,
    pub name: String,
    pub avatar: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarFontStyle {
    Regular,
    Semibold,
}

/// Group roster payload (`getmg-v2`); rebuilds `presentation.members` with leaders first.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GroupSidebarWireData {
    #[serde(rename = "totalMember")]
    pub total_member: Option<Value>,
    #[serde(rename = "memVerList")]
    pub mem_ver_list: Option<Value>,
    #[serde(rename = "memberVerMap")]
    pub member_ver_map: Option<Value>,
    #[serde(rename = "creatorId")]
    pub creator_id: Option<Value>,
    #[serde(rename = "adminIds")]
    pub admin_ids: Option<Value>,
    #[serde(rename = "topMember")]
    pub top_member: Option<Vec<Value>>,
}

impl GroupSidebarWireData {
    pub fn total_member(&self) -> Option<u64> {
        self.total_member.as_ref().and_then(Value::as_u64)
    }

    pub fn roster_ids(&self) -> Vec<String> {
        if let Some(list) = self.mem_ver_list.as_ref().and_then(Value::as_array) {
            let mut ids = Vec::new();
            for item in list.iter().filter_map(Value::as_str) {
                let id = item.split('_').next().unwrap_or_default();
                if !id.is_empty() && !ids.iter().any(|s| s == id) {
                    ids.push(id.to_owned());
                }
            }
            ids
        } else if let Some(map) = self.member_ver_map.as_ref().and_then(Value::as_object) {
            map.keys().cloned().collect()
        } else {
            Vec::new()
        }
    }

    pub fn creator_uid(&self) -> Option<String> {
        field_str(self.creator_id.as_ref())
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty() && s != "0")
    }

    pub fn admin_uids(&self) -> Vec<String> {
        let mut admins = Vec::new();
        if let Some(list) = self.admin_ids.as_ref().and_then(Value::as_array) {
            for item in list {
                if let Some(uid) = field_str(Some(item))
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty() && s != "0")
                {
                    if !admins.contains(&uid) {
                        admins.push(uid);
                    }
                }
            }
        }
        for profile in self.top_members() {
            let is_admin = profile.get("isAdmin").is_some_and(|v| {
                v.as_bool()
                    .or_else(|| v.as_i64().map(|n| n != 0))
                    .unwrap_or(false)
            });
            if is_admin {
                if let Some(uid) = SidebarProfileWireData::from_value(profile)
                    .id()
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty() && s != "0")
                {
                    if !admins.contains(&uid) {
                        admins.push(uid);
                    }
                }
            }
        }
        admins
    }

    pub fn leader_ids(&self) -> Vec<String> {
        let mut leaders = Vec::new();
        if let Some(creator) = self.creator_uid() {
            leaders.push(creator);
        }
        for admin in self.admin_uids() {
            if !leaders.contains(&admin) {
                leaders.push(admin);
            }
        }
        leaders
    }

    pub fn top_members(&self) -> &[Value] {
        self.top_member.as_deref().unwrap_or_default()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SidebarProfileWireData {
    #[serde(rename = "id")]
    pub id: Option<Value>,
    #[serde(rename = "userId")]
    pub user_id: Option<Value>,
    #[serde(rename = "uid")]
    pub uid: Option<Value>,
    #[serde(rename = "displayName")]
    pub display_name: Option<Value>,
    #[serde(rename = "zaloName")]
    pub zalo_name: Option<Value>,
    #[serde(rename = "name")]
    pub name: Option<Value>,
    #[serde(rename = "avatar")]
    pub avatar_url: Option<Value>,
    #[serde(rename = "avt")]
    pub avt: Option<Value>,
}

impl SidebarProfileWireData {
    pub fn id(&self) -> Option<String> {
        field_str(self.id.as_ref())
            .or_else(|| field_str(self.user_id.as_ref()))
            .or_else(|| field_str(self.uid.as_ref()))
    }

    pub fn display_name(&self) -> Option<String> {
        field_str(self.display_name.as_ref())
            .or_else(|| field_str(self.zalo_name.as_ref()))
            .or_else(|| field_str(self.name.as_ref()))
    }

    pub fn avatar(&self) -> Option<String> {
        field_str(self.avatar_url.as_ref()).or_else(|| field_str(self.avt.as_ref()))
    }
}

impl Thread {
    pub fn sidebar_font_style(&self) -> SidebarFontStyle {
        if self.unread.has_badge() {
            SidebarFontStyle::Semibold
        } else {
            SidebarFontStyle::Regular
        }
    }

    pub fn refresh_sidebar_presentation(&mut self) {
        if let Some(message) = self
            .messages
            .iter()
            .max_by_key(|m| clock::normalize_ts_ms(m.ts))
        {
            let ts = clock::normalize_ts_ms(message.ts);
            if ts >= clock::normalize_ts_ms(self.presentation.last_message_ts) {
                let sender_id = sidebar_sender_id(message)
                    .or_else(|| {
                        (message.id == self.presentation.last_message_id
                            && ts == clock::normalize_ts_ms(self.presentation.last_message_ts))
                        .then(|| self.presentation.last_sender_id.clone())
                    })
                    .unwrap_or_default();
                let keep_resolved = message.id == self.presentation.last_message_id
                    && ts == clock::normalize_ts_ms(self.presentation.last_message_ts)
                    && sender_id == self.presentation.last_sender_id
                    && !self.presentation.last_sender.is_empty()
                    && !self
                        .presentation
                        .last_sender
                        .bytes()
                        .all(|b| b.is_ascii_digit())
                    && message.sender.bytes().all(|b| b.is_ascii_digit());
                self.presentation.last_message_ts = message.ts;
                self.presentation.last_message_id = message.id.clone();
                if !keep_resolved {
                    self.presentation.last_sender = message.sender.clone();
                }
                self.presentation.last_sender_id = sender_id;
                self.presentation.last_outgoing = message.is_outgoing;
            }
        }
    }

    pub fn sidebar_preview(&self) -> String {
        let latest = self
            .messages
            .iter()
            .max_by_key(|m| clock::normalize_ts_ms(m.ts))
            .filter(|m| {
                clock::normalize_ts_ms(m.ts)
                    > clock::normalize_ts_ms(self.presentation.last_message_ts)
                    || self.presentation.last_sender.is_empty()
            });
        let (sender, outgoing) = latest
            .map(|m| (m.sender.as_str(), m.is_outgoing))
            .unwrap_or((
                &self.presentation.last_sender,
                self.presentation.last_outgoing,
            ));
        let sender = self
            .presentation
            .members
            .iter()
            .find(|member| member.id == sender && !member.name.trim().is_empty())
            .map(|member| member.name.as_str())
            .unwrap_or(sender);
        let text = self.preview.replace('\n', " ");
        if text.is_empty() {
            return text;
        }
        if outgoing {
            if text.starts_with("Bạn: ") {
                text
            } else {
                format!("Bạn: {text}")
            }
        } else if self.is_group
            && !sender.trim().is_empty()
            && !sender.trim().chars().all(|c| c.is_ascii_digit())
        {
            let prefix = format!("{}: ", sender.trim());
            if text.starts_with(&prefix) {
                text
            } else {
                format!("{prefix}{text}")
            }
        } else {
            text
        }
    }

    pub fn sidebar_activity_ts(&self) -> i64 {
        self.messages
            .iter()
            .map(|m| clock::normalize_ts_ms(m.ts))
            .chain(std::iter::once(clock::normalize_ts_ms(
                self.presentation.last_message_ts,
            )))
            .max()
            .unwrap_or(0)
    }

    pub fn sidebar_timestamp(&self, now_ms: i64) -> String {
        let ts = self.sidebar_activity_ts();
        if ts > 0 {
            clock::sidebar_time_at(ts, now_ms)
        } else {
            self.time.clone()
        }
    }

    pub fn apply_group_sidebar_metadata(&mut self, info: &Value) {
        let wire = GroupSidebarWireData::from_value(info);
        if let Some(count) = wire.total_member() {
            self.presentation.member_count = Some(count);
        }
        if let Some(creator) = wire.creator_uid() {
            self.presentation.creator_id = Some(creator);
        }
        let admins = wire.admin_uids();
        if !admins.is_empty() {
            self.presentation.admin_ids = admins;
        }
        let mut ids = wire.roster_ids();
        let mut ordered = Vec::new();
        for id in wire.leader_ids().into_iter().chain(ids.iter().cloned()) {
            if ids.contains(&id) && !ordered.contains(&id) {
                ordered.push(id);
            }
        }
        ids = ordered;
        let top = wire.top_members();
        for profile in top {
            if let Some(id) = SidebarProfileWireData::from_value(profile).id() {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
        if !ids.is_empty() {
            let previous = std::mem::take(&mut self.presentation.members);
            self.presentation.members =
                ids.into_iter()
                    .map(|id| {
                        let profile = top.iter().find(|p| {
                            SidebarProfileWireData::from_value(p).id().as_ref() == Some(&id)
                        });
                        let mut member = previous.iter().find(|m| m.id == id).cloned().unwrap_or(
                            SidebarMember {
                                id,
                                ..Default::default()
                            },
                        );
                        if let Some(profile) = profile {
                            let profile = SidebarProfileWireData::from_value(profile);
                            if let Some(name) = profile.display_name() {
                                member.name = name;
                            }
                            if let Some(avatar) = profile.avatar() {
                                member.avatar = Some(avatar);
                            }
                        }
                        member
                    })
                    .collect();
        }
    }

    pub const GROUP_ADMIN_DELETE_WINDOW_MS: i64 = 24 * 60 * 60 * 1000;

    pub fn can_admin_delete_message(&self, actor_uid: &str, msg: &ChatMessage) -> bool {
        self.can_admin_delete_message_at(
            actor_uid,
            msg,
            i64::try_from(clock::now_ms()).unwrap_or(i64::MAX),
        )
    }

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

pub fn sidebar_sender_id(message: &ChatMessage) -> Option<String> {
    let raw = message.wire_ref.sender.as_ref().or_else(|| {
        message
            .history_source
            .as_ref()
            .and_then(|v| v.get("senderId"))
    })?;
    let id = match raw {
        Value::String(v) => v.clone(),
        Value::Number(v) if v.is_u64() => v.to_string(),
        _ => return None,
    };
    (!id.is_empty() && id != "0" && id.bytes().all(|b| b.is_ascii_digit())).then_some(id)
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
