use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
#[serde(default)]
pub struct AppSettings {
    pub show_all_contacts: bool,
    pub language: String,
    pub autostart_on_boot: bool,
    pub minimize_to_tray: bool,
    /// Destroy the main WebView window while hidden in the system tray to release renderer RAM.
    #[serde(default)]
    pub unload_webview_in_tray: bool,
    pub remember_login: bool,
    pub download_dir: String,
    pub show_birthday: String,
    pub show_online_status: bool,
    pub show_seen_status: bool,
    pub allow_message_from: String,
    pub block_typing: bool,
    pub block_delivered: bool,
    pub block_seen: bool,
    pub allow_call_from: String,
    pub allow_search_by_phone: bool,
    pub friend_src_qr: bool,
    pub friend_src_group: bool,
    pub friend_src_card: bool,
    pub theme_mode: String,
    pub font_size: String,
    pub use_avatar_as_wallpaper: bool,
    pub enable_notifications: bool,
    pub play_notification_sound: bool,
    #[serde(default = "default_true")]
    pub notification_show_avatar: bool,
    pub quick_messages_enabled: bool,
    pub hidden_chat_pin_enabled: bool,
    #[serde(default)]
    pub hidden_chat_pin_configured: bool,
    pub split_priority_inbox: bool,
    pub excel_paste_mode: String,
    pub show_typing_indicator: bool,
    pub send_message_key: String,
    pub suggest_stickers_while_typing: bool,
    pub suggest_mentions: bool,
    pub enable_gif_search: bool,
    pub enable_sticker_keyword_search: bool,
    pub selected_mic_device: String,
    pub selected_speaker_device: String,
    pub selected_camera_device: String,
    pub mic_gain_percent: u32,
    pub speaker_gain_percent: u32,
    pub auto_mic_agc: bool,
    pub auto_speaker_agc: bool,
    #[serde(default)]
    pub ai_noise_suppression: bool,
    pub call_ringtone_enabled: bool,
    pub call_ringtone_volume_percent: u32,
    pub pinned_threads: Vec<String>,
    pub muted_threads: HashMap<String, i64>,
    pub hidden_threads: HashSet<String>,
    #[serde(default)]
    pub archived_threads: HashSet<String>,
    pub thread_labels: HashMap<String, String>,
    pub auto_check_updates: bool,
    #[serde(default)]
    pub auto_install_updates: bool,
    pub skipped_update_version: String,
    pub multi_profile_name: String,
    pub info_drawer_open: bool,
    #[serde(default)]
    pub archived_chat_status: bool,
    #[serde(default = "default_true")]
    pub display_on_recommend_friend: bool,
    #[serde(default = "default_true")]
    pub show_stranger_msg_directly: bool,
    #[serde(default = "default_true")]
    pub preserve_recalled_messages: bool,
    #[serde(default)]
    pub clean_outgoing_links: bool,
    /// Replace original attachment filenames with a random hex name (preserving extension) before upload.
    #[serde(default)]
    pub anonymise_file_names: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        let default_dl = std::env::var("USERPROFILE")
            .ok()
            .map(|p| format!(r"{p}\Downloads\Zalo Received Files"))
            .or_else(|| {
                std::env::var("HOME")
                    .ok()
                    .map(|h| format!("{h}/Downloads/Zalo Received Files"))
            })
            .unwrap_or_else(|| "Downloads/Zalo Received Files".into());
        Self {
            show_all_contacts: false,
            language: "Tiếng Việt".into(),
            autostart_on_boot: true,
            minimize_to_tray: true,
            unload_webview_in_tray: false,
            remember_login: true,
            download_dir: default_dl,
            show_birthday: "Không hiện".into(),
            show_online_status: true,
            show_seen_status: true,
            block_typing: false,
            block_delivered: false,
            block_seen: false,
            allow_message_from: "Tất cả mọi người".into(),
            allow_call_from: "Bạn bè và người lạ từng liên hệ".into(),
            allow_search_by_phone: true,
            friend_src_qr: true,
            friend_src_group: true,
            friend_src_card: true,
            theme_mode: "dark".into(),
            font_size: "medium".into(),
            use_avatar_as_wallpaper: false,
            enable_notifications: true,
            play_notification_sound: false,
            notification_show_avatar: true,
            quick_messages_enabled: true,
            hidden_chat_pin_enabled: true,
            hidden_chat_pin_configured: false,
            split_priority_inbox: false,
            excel_paste_mode: "ask".into(),
            show_typing_indicator: true,
            send_message_key: "enter".into(),
            suggest_stickers_while_typing: true,
            suggest_mentions: true,
            enable_gif_search: true,
            enable_sticker_keyword_search: true,
            selected_mic_device: String::new(),
            selected_speaker_device: String::new(),
            selected_camera_device: String::new(),
            mic_gain_percent: 100,
            speaker_gain_percent: 100,
            auto_mic_agc: true,
            auto_speaker_agc: true,
            ai_noise_suppression: false,
            call_ringtone_enabled: true,
            call_ringtone_volume_percent: 80,
            pinned_threads: Vec::new(),
            muted_threads: HashMap::new(),
            hidden_threads: HashSet::new(),
            archived_threads: HashSet::new(),
            thread_labels: HashMap::new(),
            auto_check_updates: true,
            auto_install_updates: false,
            skipped_update_version: String::new(),
            multi_profile_name: "acc2".into(),
            info_drawer_open: false,
            archived_chat_status: false,
            display_on_recommend_friend: true,
            show_stranger_msg_directly: true,
            preserve_recalled_messages: true,
            clean_outgoing_links: false,
            anonymise_file_names: false,
        }
    }
}

impl AppSettings {
    pub fn load(path: impl AsRef<Path>) -> Self {
        std::fs::read_to_string(path.as_ref())
            .ok()
            .and_then(|s| serde_json::from_str::<Self>(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: impl AsRef<Path>) {
        let path = path.as_ref();
        if let Ok(json) = serde_json::to_string_pretty(self) {
            if let Err(err) = alolite_common::data_dir::ensure_parent_dir(path).and_then(|()| {
                alolite_common::data_dir::write_private_atomic(path, json.as_bytes())
            }) {
                alolite_common::logger::log_error("settings", &format!("save settings: {err}"));
            }
        }
    }

    pub fn apply_privacy_blockers(&self, policy: &alolite_protocol::session::PrivacyPolicy) {
        policy.set(
            self.block_typing,
            self.block_delivered,
            self.block_seen || !self.show_seen_status,
        );
    }

    pub fn apply_account_privacy_settings(
        &mut self,
        remote: &alolite_protocol::session::AccountPrivacySettings,
    ) -> bool {
        let mut changed = false;
        if let Some(v) = remote.show_online_status {
            if self.show_online_status != v {
                self.show_online_status = v;
                changed = true;
            }
        }
        if let Some(v) = remote.show_seen_status {
            if self.show_seen_status != v {
                self.show_seen_status = v;
                changed = true;
            }
        }
        if let Some(v) = remote.show_birthday {
            let mapped = birthday_code_to_label(v);
            if self.show_birthday != mapped {
                self.show_birthday = mapped.into();
                changed = true;
            }
        }
        if let Some(v) = remote.allow_stranger_message {
            let mapped = stranger_message_to_label(v);
            if self.allow_message_from != mapped {
                self.allow_message_from = mapped.into();
                changed = true;
            }
        }
        if let Some(v) = remote.allow_stranger_call {
            let mapped = stranger_call_code_to_label(v);
            if self.allow_call_from != mapped {
                self.allow_call_from = mapped.into();
                changed = true;
            }
        }
        if let Some(v) = remote.allow_search_by_phone {
            if self.allow_search_by_phone != v {
                self.allow_search_by_phone = v;
                changed = true;
            }
        }
        if let Some(v) = remote.friend_src_qr {
            if self.friend_src_qr != v {
                self.friend_src_qr = v;
                changed = true;
            }
        }
        if let Some(v) = remote.friend_src_group {
            if self.friend_src_group != v {
                self.friend_src_group = v;
                changed = true;
            }
        }
        if let Some(v) = remote.friend_src_card {
            if self.friend_src_card != v {
                self.friend_src_card = v;
                changed = true;
            }
        }
        if let Some(v) = remote.archived_chat_status {
            if self.archived_chat_status != v {
                self.archived_chat_status = v;
                changed = true;
            }
        }
        if let Some(v) = remote.display_on_recommend_friend {
            if self.display_on_recommend_friend != v {
                self.display_on_recommend_friend = v;
                changed = true;
            }
        }
        if let Some(v) = remote.show_stranger_msg_directly {
            if self.show_stranger_msg_directly != v {
                self.show_stranger_msg_directly = v;
                changed = true;
            }
        }
        if let Some(v) = remote.quick_message_status {
            if self.quick_messages_enabled != v {
                self.quick_messages_enabled = v;
                changed = true;
            }
        }
        changed
    }

    pub fn apply_account_privacy_patch(
        &mut self,
        patch: &alolite_protocol::session::AccountPrivacyPatch,
    ) -> bool {
        let remote = alolite_protocol::session::AccountPrivacySettings {
            show_online_status: patch.show_online_status,
            show_seen_status: patch.show_seen_status,
            show_birthday: patch.show_birthday,
            allow_stranger_message: patch.allow_stranger_message,
            allow_stranger_call: patch.allow_stranger_call,
            allow_search_by_phone: patch.allow_search_by_phone,
            friend_src_qr: patch.friend_src_qr,
            friend_src_group: patch.friend_src_group,
            friend_src_card: patch.friend_src_card,
            archived_chat_status: patch.archived_chat_status,
            display_on_recommend_friend: patch.display_on_recommend_friend,
            show_stranger_msg_directly: patch.show_stranger_msg_directly,
            quick_message_status: patch.quick_message_status,
            two_factor_enabled: None,
        };
        self.apply_account_privacy_settings(&remote)
    }
}

fn birthday_code_to_label(code: u8) -> &'static str {
    match code {
        1 => "Hiện đầy đủ ngày, tháng, năm",
        2 => "Chỉ hiện ngày, tháng",
        _ => "Không hiện",
    }
}

fn stranger_message_to_label(allow: bool) -> &'static str {
    if allow {
        "Tất cả mọi người"
    } else {
        "Chỉ bạn bè"
    }
}

fn stranger_call_code_to_label(code: u8) -> &'static str {
    match code {
        0 | 2 => "Chỉ bạn bè",
        4 => "Tất cả mọi người",
        _ => "Bạn bè và người lạ từng liên hệ",
    }
}

fn default_true() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use alolite_protocol::session::{AccountPrivacyPatch, AccountPrivacySettings};

    #[test]
    fn apply_account_privacy_settings_syncs_archived_chat_and_labels() {
        let mut settings = AppSettings::default();
        assert!(!settings.archived_chat_status);

        let remote = AccountPrivacySettings {
            show_online_status: Some(false),
            show_seen_status: Some(false),
            show_birthday: Some(2),
            allow_stranger_message: Some(false),
            allow_stranger_call: Some(0),
            allow_search_by_phone: Some(false),
            friend_src_qr: Some(false),
            friend_src_group: Some(false),
            friend_src_card: Some(false),
            archived_chat_status: Some(true),
            display_on_recommend_friend: Some(false),
            show_stranger_msg_directly: Some(false),
            quick_message_status: Some(false),
            two_factor_enabled: Some(true),
        };
        assert!(settings.apply_account_privacy_settings(&remote));
        assert!(!settings.show_online_status);
        assert!(!settings.show_seen_status);
        assert_eq!(settings.show_birthday, "Chỉ hiện ngày, tháng");
        assert_eq!(settings.allow_message_from, "Chỉ bạn bè");
        assert_eq!(settings.allow_call_from, "Chỉ bạn bè");
        assert!(!settings.allow_search_by_phone);
        assert!(!settings.friend_src_qr);
        assert!(!settings.friend_src_group);
        assert!(!settings.friend_src_card);
        assert!(settings.archived_chat_status);
        assert!(!settings.display_on_recommend_friend);
        assert!(!settings.show_stranger_msg_directly);
        assert!(!settings.quick_messages_enabled);
        assert!(!settings.apply_account_privacy_settings(&remote));
    }

    #[test]
    fn apply_account_privacy_patch_preserves_local_block_seen_config() {
        let mut settings = AppSettings {
            block_seen: false,
            ..Default::default()
        };
        let patch = AccountPrivacyPatch {
            show_seen_status: Some(false),
            archived_chat_status: Some(true),
            ..Default::default()
        };
        assert!(settings.apply_account_privacy_patch(&patch));
        assert!(!settings.show_seen_status);
        assert!(!settings.block_seen);
        assert!(settings.archived_chat_status);

        let policy = alolite_protocol::session::PrivacyPolicy::default();
        settings.apply_privacy_blockers(&policy);
        assert!(policy.block_seen());
    }

    #[test]
    fn preserve_recalled_messages_defaults_true_and_roundtrips() {
        let defaults = AppSettings::default();
        assert!(defaults.preserve_recalled_messages);

        let parsed: AppSettings = serde_json::from_str("{}").unwrap();
        assert!(parsed.preserve_recalled_messages);

        let disabled: AppSettings =
            serde_json::from_str(r#"{"preserve_recalled_messages":false}"#).unwrap();
        assert!(!disabled.preserve_recalled_messages);
    }
}
