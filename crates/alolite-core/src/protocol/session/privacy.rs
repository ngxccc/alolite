use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Default)]
pub struct PrivacyPolicy {
    block_typing: AtomicBool,
    block_delivered: AtomicBool,
    block_seen: AtomicBool,
}

impl PrivacyPolicy {
    #[must_use]
    pub fn new(block_typing: bool, block_delivered: bool, block_seen: bool) -> Self {
        Self {
            block_typing: AtomicBool::new(block_typing),
            block_delivered: AtomicBool::new(block_delivered),
            block_seen: AtomicBool::new(block_seen),
        }
    }

    pub fn set(&self, block_typing: bool, block_delivered: bool, block_seen: bool) {
        self.block_typing.store(block_typing, Ordering::Relaxed);
        self.block_delivered
            .store(block_delivered, Ordering::Relaxed);
        self.block_seen.store(block_seen, Ordering::Relaxed);
    }

    #[must_use]
    pub fn state(&self) -> (bool, bool, bool) {
        (
            self.block_typing.load(Ordering::Relaxed),
            self.block_delivered.load(Ordering::Relaxed),
            self.block_seen.load(Ordering::Relaxed),
        )
    }

    #[must_use]
    pub fn block_typing(&self) -> bool {
        self.block_typing.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn block_delivered(&self) -> bool {
        self.block_delivered.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn block_seen(&self) -> bool {
        self.block_seen.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn is_url_blocked(&self, url: &str) -> bool {
        if self.block_typing()
            && (url.contains("/api/message/typing") || url.contains("/api/group/typing"))
        {
            return true;
        }
        if self.block_delivered()
            && (url.contains("/api/message/delivered")
                || url.contains("/api/group/delivered")
                || url.contains("/api/e2ee/pc/t/message/delivered"))
        {
            return true;
        }
        if self.block_seen()
            && (url.contains("/api/message/seen")
                || url.contains("/api/group/seen")
                || url.contains("/api/e2ee/pc/t/message/seen")
                || url.contains("/api/e2ee/pc/t/group/seen"))
        {
            return true;
        }
        false
    }
}

pub fn redact_url(url: &str) -> String {
    const SENSITIVE: &[&str] = &[
        "password", "passw", "zpw_sek", "zpw_enk", "cookie", "token", "signkey", "params", "imei",
    ];
    let Some((base, query)) = url.split_once('?') else {
        return url.to_string();
    };
    let cleaned: Vec<String> = query
        .split('&')
        .map(|kv| {
            let key = kv.split('=').next().unwrap_or("").to_ascii_lowercase();
            if SENSITIVE.iter().any(|s| key.contains(s)) {
                format!("{}=<redacted>", kv.split('=').next().unwrap_or(""))
            } else {
                kv.to_string()
            }
        })
        .collect();
    format!("{base}?{}", cleaned.join("&"))
}

pub fn redact_secret(s: &str) -> String {
    let prefix: String = s.chars().take(8).collect();
    format!("{prefix}…<redacted>")
}

pub(crate) fn push_urlencoded(out: &mut String, s: &str) {
    const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                out.push('%');
                out.push(HEX_UPPER[(b >> 4) as usize] as char);
                out.push(HEX_UPPER[(b & 0x0F) as usize] as char);
            }
        }
    }
}

pub fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + s.len() / 2);
    push_urlencoded(&mut out, s);
    out
}

pub fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let t: String = s.chars().take(n).collect();
        format!("{t}…")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_secret_truncates_to_eight_chars() {
        assert_eq!(redact_secret("1234567890abcdef"), "12345678…<redacted>");
        assert_eq!(redact_secret("short"), "short…<redacted>");
        assert_eq!(redact_secret(""), "…<redacted>");
    }

    #[test]
    fn privacy_blocker_intercepts_typing_delivered_and_seen_endpoints() {
        let policy = PrivacyPolicy::default();
        assert_eq!(policy.state(), (false, false, false));
        assert!(!policy
            .is_url_blocked("https://tt-chat1-wpa.chat.zalo.me/api/message/typing?zpw_ver=694"));
        assert!(!policy
            .is_url_blocked("https://tt-chat1-wpa.chat.zalo.me/api/message/seenv2?zpw_ver=694"));

        policy.set(true, false, true);
        assert!(policy
            .is_url_blocked("https://tt-chat1-wpa.chat.zalo.me/api/message/typing?zpw_ver=694"));
        assert!(
            policy.is_url_blocked("https://tt-group-wpa.chat.zalo.me/api/group/typing?zpw_ver=694")
        );
        assert!(policy
            .is_url_blocked("https://tt-chat1-wpa.chat.zalo.me/api/message/seenv2?zpw_ver=694"));
        assert!(
            policy.is_url_blocked("https://tt-group-wpa.chat.zalo.me/api/group/seenv2?zpw_ver=694")
        );
        assert!(!policy.is_url_blocked(
            "https://tt-chat1-wpa.chat.zalo.me/api/message/deliveredv2?zpw_ver=694"
        ));
        assert!(
            !policy.is_url_blocked("https://tt-chat1-wpa.chat.zalo.me/api/message/sms?zpw_ver=694")
        );
    }

    #[test]
    fn privacy_policies_are_isolated_per_instance() {
        let policy_a = PrivacyPolicy::default();
        let policy_b = PrivacyPolicy::default();

        policy_a.set(true, true, true);
        assert_eq!(policy_a.state(), (true, true, true));
        assert_eq!(policy_b.state(), (false, false, false));
        assert!(policy_a
            .is_url_blocked("https://tt-chat1-wpa.chat.zalo.me/api/message/typing?zpw_ver=694"));
        assert!(!policy_b
            .is_url_blocked("https://tt-chat1-wpa.chat.zalo.me/api/message/typing?zpw_ver=694"));
    }
}
