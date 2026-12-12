use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Domains {
    pub auth: String,
    pub wpa_chat: String,
    pub chat: String,
    pub conversation: String,
    #[serde(default = "default_lp_chat")]
    pub lp_chat: String,
    #[serde(default = "default_lp_control")]
    pub lp_control: String,
    pub friend: String,
    pub convers_api: String,
    pub profile: String,
    pub group: String,
    pub file: String,
    #[serde(default = "default_cloud_msg")]
    pub cloud_msg: String,
    #[serde(default = "default_voice_call")]
    pub voice_call: String,
    #[serde(default = "default_sticker")]
    pub sticker: String,
    #[serde(default = "default_ws")]
    pub ws: Vec<String>,
    /// Candidate hosts returned by `zpw_service_map_v3` for each endpoint (#27).
    #[serde(skip)]
    pub service_map_candidates: BTreeMap<String, Vec<String>>,
    /// Candidate hosts read from `session.json` before `heal_from_verified` replaced primary slots (#27).
    #[serde(skip)]
    pub saved_candidates: BTreeMap<String, String>,
    #[serde(skip)]
    pub preferred_host: Arc<Mutex<BTreeMap<String, String>>>,
    // Restricts `candidates()` to explicit test slots so loopback tests never hit live hosts.
    #[cfg(any(test, feature = "test-utils"))]
    #[serde(skip)]
    pub skip_builtin_candidates: bool,
}

pub(super) fn default_lp_chat() -> String {
    crate::endpoints::LP_CHAT_DEFAULT.into()
}

pub(super) fn default_lp_control() -> String {
    crate::endpoints::LP_CONTROL_DEFAULT.into()
}

pub(super) fn default_cloud_msg() -> String {
    crate::endpoints::GROUP_CLOUD_CANDIDATES[1].into()
}

pub(super) fn default_voice_call() -> String {
    crate::endpoints::service("voice_call")
        .unwrap_or_default()
        .into()
}

pub(super) fn default_sticker() -> String {
    crate::endpoints::service("sticker")
        .unwrap_or_default()
        .into()
}

pub(super) fn default_ws() -> Vec<String> {
    crate::endpoints::default_ws_endpoints()
}

impl Default for Domains {
    fn default() -> Self {
        let mut domains = Self {
            auth: crate::endpoints::AUTH.into(),
            wpa_chat: crate::endpoints::WPA_CHAT.into(),
            chat: crate::endpoints::MSG_CHAT.into(),
            conversation: crate::endpoints::CONVERS_CTL.into(),
            lp_chat: default_lp_chat(),
            lp_control: default_lp_control(),
            friend: crate::endpoints::service("friend")
                .unwrap_or_default()
                .into(),
            convers_api: crate::endpoints::service("conversation")
                .unwrap_or_default()
                .into(),
            profile: crate::endpoints::service("profile")
                .unwrap_or_default()
                .into(),
            group: crate::endpoints::service("group")
                .unwrap_or_default()
                .into(),
            file: crate::endpoints::service("file").unwrap_or_default().into(),
            cloud_msg: default_cloud_msg(),
            voice_call: default_voice_call(),
            sticker: default_sticker(),
            ws: default_ws(),
            service_map_candidates: BTreeMap::new(),
            saved_candidates: BTreeMap::new(),
            preferred_host: Arc::new(Mutex::new(BTreeMap::new())),
            #[cfg(any(test, feature = "test-utils"))]
            skip_builtin_candidates: false,
        };
        domains.heal_from_verified();
        domains
    }
}

pub(super) fn first_url(v: &Value) -> Option<String> {
    all_urls(v).into_iter().next()
}

fn is_allowed_service_host(url: &str) -> bool {
    url.starts_with("https://") && crate::endpoints::is_zalo_cookie_host(url)
}

fn all_urls(v: &Value) -> Vec<String> {
    if let Some(arr) = v.as_array() {
        arr.iter()
            .filter_map(Value::as_str)
            .map(|s| s.trim().trim_end_matches('/').to_string())
            .filter(|s| is_allowed_service_host(s))
            .collect()
    } else if let Some(s) = v.as_str() {
        let trimmed = s.trim().trim_end_matches('/').to_string();
        if is_allowed_service_host(&trimmed) {
            vec![trimmed]
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    }
}

fn push_unique_host(out: &mut Vec<String>, candidate: &str) {
    let trimmed = candidate.trim().trim_end_matches('/');
    if !trimmed.is_empty() && !out.iter().any(|existing| existing == trimmed) {
        out.push(trimmed.to_string());
    }
}

impl Domains {
    /// Restores verified [`crate::endpoints::SERVICE_MAP_V3`] primaries while preserving prior hosts in `saved_candidates`.
    pub fn heal_from_verified(&mut self) {
        use crate::endpoints::service;

        if let Some(v) = service("chat") {
            let prev = self.chat.trim_end_matches('/').to_string();
            if !prev.is_empty() && !prev.contains("-msg-chat.") {
                self.saved_candidates.insert("chat".into(), prev);
            }
            self.chat = v.into();
        }
        if let Some(v) = service("conversation") {
            let prev = self.convers_api.trim_end_matches('/').to_string();
            if !prev.is_empty() && !prev.contains("-ctl-chat.") {
                self.saved_candidates.insert("conversation".into(), prev);
            }
            self.conversation = v.into();
            self.convers_api = v.into();
        }
        for (key, slot) in [
            ("friend", &mut self.friend),
            ("profile", &mut self.profile),
            ("group", &mut self.group),
            ("file", &mut self.file),
            ("voice_call", &mut self.voice_call),
            ("sticker", &mut self.sticker),
        ] {
            if let Some(v) = service(key) {
                let prev = slot.trim_end_matches('/').to_string();
                if !prev.is_empty() {
                    self.saved_candidates.insert(key.into(), prev);
                }
                *slot = v.into();
            }
        }
    }

    /// Records server hosts in `service_map_candidates` without overriding verified primary slots.
    pub fn apply_service_map(&mut self, map: &Value) {
        if let Some(obj) = map.as_object() {
            for (k, val) in obj {
                let urls = all_urls(val);
                if !urls.is_empty() {
                    self.service_map_candidates.insert(k.clone(), urls);
                }
            }
        }
        for (key, slot) in [
            ("chat", &mut self.chat),
            ("friend", &mut self.friend),
            ("conversation", &mut self.convers_api),
            ("profile", &mut self.profile),
            ("group", &mut self.group),
            ("file", &mut self.file),
            ("group_cloud_message", &mut self.cloud_msg),
            ("voice_call", &mut self.voice_call),
            ("sticker", &mut self.sticker),
        ] {
            let urls = map.get(key).map(all_urls).unwrap_or_default();
            if !urls.is_empty() {
                self.service_map_candidates.insert(key.into(), urls.clone());
            }
            let Some(v) = urls.into_iter().next() else {
                continue;
            };
            let verified = crate::endpoints::service(key).is_some();
            if !verified || slot.is_empty() {
                *slot = v;
            }
        }
        if crate::endpoints::service("conversation").is_none() {
            if let Some(v) = map.get("conversation").and_then(first_url) {
                self.conversation = v;
            }
        }
    }

    fn slot_for(&self, endpoint: &str) -> &str {
        match endpoint {
            "chat" => &self.chat,
            "friend" => &self.friend,
            "conversation" | "convers_api" => &self.convers_api,
            "profile" => &self.profile,
            "group" => &self.group,
            "file" => &self.file,
            "group_cloud_message" | "cloud_msg" => &self.cloud_msg,
            "voice_call" => &self.voice_call,
            "sticker" => &self.sticker,
            "auth" => &self.auth,
            "wpa_chat" => &self.wpa_chat,
            _ => "",
        }
    }

    pub fn candidates(&self, endpoint: &str) -> Vec<String> {
        let canonical = if endpoint == "convers_api" {
            "conversation"
        } else if endpoint == "cloud_msg" {
            "group_cloud_message"
        } else {
            endpoint
        };
        let mut list = Vec::new();
        if let Ok(pref) = self.preferred_host.lock() {
            if let Some(winner) = pref.get(canonical) {
                push_unique_host(&mut list, winner);
            }
        }
        push_unique_host(&mut list, self.slot_for(canonical));
        #[cfg(any(test, feature = "test-utils"))]
        let skip_builtin = self.skip_builtin_candidates;
        #[cfg(not(any(test, feature = "test-utils")))]
        let skip_builtin = false;
        if !skip_builtin {
            if let Some(v) = crate::endpoints::service(canonical) {
                push_unique_host(&mut list, v);
            }
        }
        if let Some(mapped) = self.service_map_candidates.get(canonical) {
            for u in mapped {
                push_unique_host(&mut list, u);
            }
        }
        if let Some(saved) = self.saved_candidates.get(canonical) {
            push_unique_host(&mut list, saved);
        }
        if !skip_builtin {
            if canonical == "group_cloud_message" {
                for &host in crate::endpoints::GROUP_CLOUD_CANDIDATES {
                    push_unique_host(&mut list, host);
                }
            }
            if canonical == "reaction" {
                push_unique_host(&mut list, crate::endpoints::REACTION_API);
            }
            if canonical == "sticker" {
                push_unique_host(&mut list, crate::endpoints::STICKER_LEGACY_HOST);
            }
            if canonical == "file" {
                push_unique_host(&mut list, crate::endpoints::FILE_FALLBACK_HOST);
            }
            if canonical == "friend" {
                push_unique_host(&mut list, &self.profile);
            }
            if let Some(fb) = crate::endpoints::fallback_host(canonical) {
                push_unique_host(&mut list, fb);
            }
        }
        list
    }

    pub fn remember_winner(&self, endpoint: &str, host: &str) {
        let canonical = if endpoint == "convers_api" {
            "conversation"
        } else if endpoint == "cloud_msg" {
            "group_cloud_message"
        } else {
            endpoint
        };
        let trimmed = host.trim().trim_end_matches('/');
        if !trimmed.is_empty() {
            if let Ok(mut pref) = self.preferred_host.lock() {
                pref.insert(canonical.to_string(), trimmed.to_string());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_map_cannot_override_verified_endpoints() {
        let mut domains = Domains::default();
        domains.apply_service_map(&serde_json::json!({
            "friend": ["https://tt-friend-wpa.zaloapp.com"],
            "profile": "https://tt-profile-wpa.zaloapp.com",
            "chat": "https://tt-chat9-wpa.api.zaloapp.com",
        }));

        assert_eq!(domains.friend, "https://tt-friend-wpa.chat.zalo.me");
        assert_eq!(domains.profile, "https://tt-profile-wpa.chat.zalo.me");
        assert_eq!(domains.chat, crate::endpoints::service("chat").unwrap());
    }

    #[test]
    fn server_map_fills_endpoints_without_a_verified_constant() {
        let mut domains = Domains::default();
        domains.apply_service_map(&serde_json::json!({
            "group_cloud_message": "https://tt-group-cm.zaloapp.com/",
        }));

        assert_eq!(domains.cloud_msg, "https://tt-group-cm.zaloapp.com");
    }

    #[test]
    fn server_map_fills_an_empty_verified_slot() {
        let mut domains = Domains::default();
        domains.sticker.clear();
        domains
            .apply_service_map(&serde_json::json!({"sticker": "https://from-server.zaloapp.com"}));

        assert_eq!(domains.sticker, "https://from-server.zaloapp.com");
    }

    #[test]
    fn server_map_rejects_non_zalo_and_insecure_hosts() {
        let mut domains = Domains::default();
        let orig_cloud = domains.cloud_msg.clone();
        domains.sticker.clear();
        domains.apply_service_map(&serde_json::json!({
            "group_cloud_message": ["https://evil.example.test", "http://tt-group-cm.zaloapp.com"],
            "sticker": "https://attacker-zalo.me",
            "chat": ["http://tt-chat9-wpa.chat.zalo.me", "https://tt-chat9-wpa.chat.zalo.me"]
        }));

        assert_eq!(domains.cloud_msg, orig_cloud);
        assert!(domains.sticker.is_empty());
        assert_eq!(
            domains.service_map_candidates.get("chat"),
            Some(&vec!["https://tt-chat9-wpa.chat.zalo.me".to_string()])
        );
    }

    #[test]
    fn heal_restores_every_verified_domain() {
        let mut domains = Domains {
            chat: "https://p4-msg-chat.zaloapp.com".into(),
            conversation: "https://p4-ctl-chat.zaloapp.com".into(),
            convers_api: "https://tt-convers-wpa.zaloapp.com/".into(),
            friend: "https://tt-friend-wpa.zaloapp.com".into(),
            profile: "https://tt-profile-wpa.zaloapp.com".into(),
            group: String::new(),
            file: "https://wrong.example/".into(),
            voice_call: String::new(),
            sticker: String::new(),
            ..Default::default()
        };

        domains.heal_from_verified();

        for (key, actual) in [
            ("friend", &domains.friend),
            ("profile", &domains.profile),
            ("group", &domains.group),
            ("file", &domains.file),
            ("voice_call", &domains.voice_call),
            ("sticker", &domains.sticker),
            ("chat", &domains.chat),
            ("conversation", &domains.conversation),
            ("conversation", &domains.convers_api),
        ] {
            assert_eq!(
                actual.as_str(),
                crate::endpoints::service(key).unwrap(),
                "endpoint {key} was not healed"
            );
        }
    }

    #[test]
    fn heal_leaves_server_owned_endpoints_untouched() {
        let mut domains = Domains {
            lp_chat: "https://p9-msg-chat.zaloapp.com".into(),
            lp_control: "https://p9-ctl-chat.zaloapp.com".into(),
            cloud_msg: "https://tt-group-cm.example.test".into(),
            ws: vec!["wss://ws99-msg.chat.zalo.me".into()],
            ..Default::default()
        };

        domains.heal_from_verified();

        assert_eq!(domains.lp_chat, "https://p9-msg-chat.zaloapp.com");
        assert_eq!(domains.lp_control, "https://p9-ctl-chat.zaloapp.com");
        assert_eq!(domains.cloud_msg, "https://tt-group-cm.example.test");
        assert_eq!(domains.ws, vec!["wss://ws99-msg.chat.zalo.me"]);
    }

    #[test]
    fn candidates_preserve_priority_order_verified_then_service_map_then_saved() {
        let mut domains = Domains {
            chat: "https://legacy-saved-chat.zaloapp.com/".into(),
            ..Default::default()
        };
        domains.heal_from_verified();
        domains.apply_service_map(&serde_json::json!({
            "chat": [
                "https://tt-chat4-wpa.api.zaloapp.com/",
                "https://tt-chat5-wpa.api.zaloapp.com"
            ]
        }));

        let list = domains.candidates("chat");
        assert_eq!(
            list,
            vec![
                "https://tt-chat3-wpa.chat.zalo.me",
                "https://tt-chat4-wpa.api.zaloapp.com",
                "https://tt-chat5-wpa.api.zaloapp.com",
                "https://legacy-saved-chat.zaloapp.com",
            ]
        );
    }

    #[test]
    fn quick_message_candidates_use_verified_host() {
        let domains = Domains::default();
        let list = domains.candidates("quick_message");
        assert_eq!(
            list.first().map(String::as_str),
            Some("https://quickmessage.chat.zalo.me")
        );
        assert!(list.iter().all(|h| !h.contains("quickmsg-wpa")));
    }

    #[test]
    fn file_candidates_include_fallback_host_when_primary_fails() {
        let domains = Domains::default();
        let list = domains.candidates("file");
        assert_eq!(
            list,
            vec![
                "https://tt-files-wpa.chat.zalo.me",
                "https://tt-files-wpa.zaloapp.com",
            ]
        );
    }
}
