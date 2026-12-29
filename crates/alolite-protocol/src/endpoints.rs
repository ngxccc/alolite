/// Verified `*.chat.zalo.me` service map; `*.zaloapp.com` defaults are stale for web/QR sessions.
pub const SERVICE_MAP_V3: &[(&str, &str)] = &[
    ("profile", "https://tt-profile-wpa.chat.zalo.me"),
    ("friend", "https://tt-friend-wpa.chat.zalo.me"),
    ("conversation", "https://tt-convers-wpa.chat.zalo.me"),
    ("chat", "https://tt-chat3-wpa.chat.zalo.me"),
    ("group", "https://tt-group-wpa.chat.zalo.me"),
    ("sticker", "https://tt-sticker-wpa.chat.zalo.me"),
    ("alias", "https://tt-alias-wpa.chat.zalo.me"),
    ("label", "https://label-wpa.chat.zalo.me"),
    ("reaction", "https://reaction.chat.zalo.me"),
    ("emoji_status", "https://emoji-status.chat.zalo.me"),
    ("zcloud", "https://zcld.chat.zalo.me"),
    ("file", "https://tt-files-wpa.chat.zalo.me"),
    ("voice_call", "https://voicecall-wpa.chat.zalo.me"),
    ("quick_message", "https://quickmessage.chat.zalo.me"),
];

pub const CONVERS_CTL: &str = "https://p5-ctl-chat.zaloapp.com";
pub const MSG_CHAT: &str = "https://p5-msg-chat.zaloapp.com";
pub const AUTH: &str = "https://wpa.chat.zalo.me";
pub const WPA_CHAT: &str = "https://wpa.chat.zalo.me";
pub const ZWID: &str = "https://zwid.api.zalo.me";
pub const REACTION_API: &str = "https://reaction.api.zaloapp.com";
pub const CHAT_ORIGIN: &str = "https://chat.zalo.me";
pub const CHAT_REFERER: &str = "https://chat.zalo.me/";
pub const LP_CHAT_DEFAULT: &str = "https://p4-msg-chat.zaloapp.com";
pub const LP_CONTROL_DEFAULT: &str = "https://p4-ctl-chat.zaloapp.com";
pub const WS_DEFAULT: &str = "wss://ws1-msg.chat.zalo.me";
pub const FILE_FALLBACK_HOST: &str = "https://tt-files-wpa.zaloapp.com";
pub const STICKER_LEGACY_HOST: &str = "https://tt-sticker-wpa.zaloapp.com";
pub const STICKER_CDN_ALL_CATE: &str = "https://zalo-api.zadn.vn/api/emoticon/pcweb/getAllCate";

pub const COOKIE_SEED_HOSTS: &[&str] = &[
    "https://chat.zalo.me",
    "https://wpa.zaloapp.com",
    "https://wpa.chat.zalo.me",
    "https://tt-sticker-wpa.chat.zalo.me",
    "https://tt-sticker-wpa.zaloapp.com",
    "https://sticker-wpa.chat.zalo.me",
];

pub const GROUP_CLOUD_CANDIDATES: &[&str] = &[
    "https://tt-group-cm.chat.zalo.me",
    "https://tt-group-cm.api.zaloapp.com",
];

pub const EXTENDED_FALLBACK_MAP: &[(&str, &str)] = &[
    ("auth", AUTH),
    ("wpa_chat", WPA_CHAT),
    ("zwid", ZWID),
    ("group_cloud_message", "https://tt-group-cm.chat.zalo.me"),
    ("chat_e2e", "https://tt-e2ee-wpa.chat.zalo.me"),
    ("group_e2e", "https://tt-group-e2ee-wpa.chat.zalo.me"),
    ("group_board", "https://groupboard-wpa.chat.zalo.me"),
    ("group_poll", "https://tt-group-wpa.chat.zalo.me"),
    ("boards", "https://board-wpa.chat.zalo.me"),
    ("up_file", "https://tt-files-wpa.chat.zalo.me"),
    ("zcloud_up_file", "https://zcld.chat.zalo.me"),
    ("media_store", "https://tt-mediastore-wpa.chat.zalo.me"),
    (
        "media_store_send2me",
        "https://tt-mediastore-wpa.chat.zalo.me",
    ),
    ("quick_message", "https://quickmessage.chat.zalo.me"),
    ("auto_reply", "https://autoreply-wpa.chat.zalo.me"),
    ("recent_search", "https://recentsearch.chat.zalo.me"),
    ("catalog", "https://catalog-wpa.chat.zalo.me"),
    ("friend_board", "https://friendboard-wpa.chat.zalo.me"),
    ("friendLan", "https://tt-friend-wpa.chat.zalo.me"),
    ("emoji_stt", "https://emoji-status.chat.zalo.me"),
    ("ai_features", "https://aifeatures-wpa.chat.zalo.me"),
    ("backuppcmobile", "https://bkpc2mb.zaloapp.com"),
    ("zimsg", "https://zimsg-wpa.chat.zalo.me"),
    ("banner", "https://banner-wpa.chat.zalo.me"),
    ("sync_action", "https://tt-convers-wpa.chat.zalo.me"),
    ("fallback_LP", "https://wpa.chat.zalo.me"),
    ("qr_code", "https://qr.id.zalo.me"),
    ("aext", "https://aextra-wpa.chat.zalo.me"),
    ("consent", "https://consent.zalo.me"),
    ("zfamily", "https://zfml.chat.zalo.me"),
    ("maintenance", "https://maint.chat.zalo.me"),
];
pub fn service(key: &str) -> Option<&'static str> {
    SERVICE_MAP_V3
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| *v)
}

pub fn fallback_host(key: &str) -> Option<&'static str> {
    service(key).or_else(|| {
        EXTENDED_FALLBACK_MAP
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| *v)
    })
}

pub fn default_ws_endpoints() -> Vec<String> {
    (1..=8)
        .map(|n| format!("wss://ws{n}-msg.chat.zalo.me"))
        .collect()
}

pub fn is_zalo_cookie_host(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    if !matches!(parsed.scheme(), "https" | "wss") {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let h = host.to_ascii_lowercase();
    let h = h.trim_end_matches('.');
    h == "zalo.me" || h.ends_with(".zalo.me") || h == "zaloapp.com" || h.ends_with(".zaloapp.com")
}

#[cfg(test)]
mod tests {
    use super::is_zalo_cookie_host;

    #[test]
    fn zalo_cookie_host_requires_https_or_wss_and_exact_domain_suffix() {
        assert!(is_zalo_cookie_host("https://chat.zalo.me/api"));
        assert!(is_zalo_cookie_host("wss://ws.zaloapp.com./socket"));
        assert!(!is_zalo_cookie_host("http://chat.zalo.me/api"));
        assert!(!is_zalo_cookie_host("https://evilzalo.me/api"));
        assert!(!is_zalo_cookie_host("https://zalo.me.evil.com/api"));
        assert!(!is_zalo_cookie_host("not-a-url"));
    }
}
