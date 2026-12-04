use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use tauri::{AppHandle, Emitter, Manager};
use url::Url;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DeepLinkAction {
    FocusOnly,
    OpenThread { thread_id: String, is_group: bool },
    LookupPhone { phone: String },
    Unsupported { raw_url: String, reason: String },
}

#[derive(Default)]
pub struct PendingDeepLinkState {
    frontend_ready: AtomicBool,
    pending: Mutex<Option<DeepLinkAction>>,
}

impl PendingDeepLinkState {
    pub fn record_or_emit(&self, app: &AppHandle, action: DeepLinkAction) {
        if self.frontend_ready.load(Ordering::Acquire) {
            drop(app.emit("deep-link", action));
            return;
        }
        if let Ok(mut guard) = self.pending.lock() {
            *guard = Some(action);
        }
    }

    pub fn take_pending(&self) -> Option<DeepLinkAction> {
        self.frontend_ready.store(true, Ordering::Release);
        self.pending.lock().ok().and_then(|mut g| g.take())
    }
}

pub fn focus_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        drop(win.unminimize());
        drop(win.show());
        drop(win.set_focus());
    }
}

pub fn dispatch_deep_link_url(app: &AppHandle, raw_url: &str) -> bool {
    let Some(action) = parse_zalo_deep_link(raw_url) else {
        return false;
    };
    focus_main_window(app);
    if let Some(state) = app.try_state::<PendingDeepLinkState>() {
        state.record_or_emit(app, action);
    } else {
        drop(app.emit("deep-link", action));
    }
    true
}

pub fn extract_first_zalo_url_from_args<'a>(
    args: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    args.into_iter().find(|arg| is_zalo_uri(arg))
}

fn is_zalo_uri(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed.len() >= 7
        && trimmed
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("zalo://"))
}

fn query_param(url: &Url, keys: &[&str]) -> Option<String> {
    url.query_pairs().find_map(|(k, v)| {
        let matched = keys.iter().any(|target| k.eq_ignore_ascii_case(target));
        if matched {
            let trimmed = v.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        } else {
            None
        }
    })
}

fn normalize_phone(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let has_plus = trimmed.starts_with('+');
    let digits: String = trimmed.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() < 6 {
        return None;
    }
    Some(if has_plus {
        format!("+{digits}")
    } else {
        digits
    })
}

fn first_path_segment(url: &Url) -> Option<String> {
    url.path_segments()
        .and_then(|mut segs| segs.find(|s| !s.trim().is_empty()))
        .map(|s| s.trim().to_string())
}

fn is_numeric_or_group_id(id: &str) -> bool {
    let clean = id
        .strip_prefix("group_")
        .or_else(|| id.strip_prefix('g'))
        .unwrap_or(id);
    !clean.is_empty() && clean.chars().all(|c| c.is_ascii_digit())
}

pub fn parse_zalo_deep_link(raw: &str) -> Option<DeepLinkAction> {
    let trimmed = raw.trim();
    if !is_zalo_uri(trimmed) {
        return None;
    }
    let Ok(url) = Url::parse(trimmed) else {
        return Some(DeepLinkAction::Unsupported {
            raw_url: trimmed.to_string(),
            reason: "Liên kết zalo:// không hợp lệ.".to_string(),
        });
    };
    if !url.scheme().eq_ignore_ascii_case("zalo") {
        return None;
    }

    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    let path_seg = first_path_segment(&url);

    if (host.is_empty() || host == "open") && path_seg.is_none() && url.query().is_none() {
        return Some(DeepLinkAction::FocusOnly);
    }

    if matches!(
        host.as_str(),
        "conversation" | "chat" | "profile" | "user" | "p"
    ) {
        if let Some(phone_raw) = query_param(&url, &["phone", "sdt"]) {
            return Some(match normalize_phone(&phone_raw) {
                Some(phone) => DeepLinkAction::LookupPhone { phone },
                None => DeepLinkAction::Unsupported {
                    raw_url: trimmed.to_string(),
                    reason: "Số điện thoại trong liên kết zalo:// không hợp lệ.".to_string(),
                },
            });
        }
        if let Some(gid) = query_param(&url, &["gid", "group_id", "groupId"]) {
            return Some(DeepLinkAction::OpenThread {
                thread_id: gid,
                is_group: true,
            });
        }
        if let Some(uid) = query_param(&url, &["uid", "id", "user_id", "userId"]) {
            let is_group = uid.starts_with('g') || uid.starts_with("group_");
            return Some(DeepLinkAction::OpenThread {
                thread_id: uid,
                is_group,
            });
        }
        if let Some(seg) = path_seg {
            let is_group = seg.starts_with('g') || seg.starts_with("group_");
            return Some(DeepLinkAction::OpenThread {
                thread_id: seg,
                is_group,
            });
        }
        return Some(DeepLinkAction::FocusOnly);
    }

    if matches!(host.as_str(), "group" | "g") {
        if let Some(gid) = query_param(&url, &["gid", "group_id", "groupId", "id"]) {
            if is_numeric_or_group_id(&gid) {
                return Some(DeepLinkAction::OpenThread {
                    thread_id: gid,
                    is_group: true,
                });
            }
        }
        if let Some(seg) = path_seg {
            if is_numeric_or_group_id(&seg) {
                return Some(DeepLinkAction::OpenThread {
                    thread_id: seg,
                    is_group: true,
                });
            }
        }
        return Some(DeepLinkAction::Unsupported {
            raw_url: trimmed.to_string(),
            reason: "Liên kết mời nhóm qua mã rút gọn chưa được hỗ trợ mở trực tiếp.".to_string(),
        });
    }

    if matches!(host.as_str(), "qr" | "zaloapp.com" | "zalo.me") {
        if let Some(phone_raw) = query_param(&url, &["phone", "sdt"]) {
            if let Some(phone) = normalize_phone(&phone_raw) {
                return Some(DeepLinkAction::LookupPhone { phone });
            }
        }
        return Some(DeepLinkAction::Unsupported {
            raw_url: trimmed.to_string(),
            reason: "Liên kết QR/Zalo.me dạng này chưa được hỗ trợ mở trực tiếp trên AloLite."
                .to_string(),
        });
    }

    Some(DeepLinkAction::Unsupported {
        raw_url: trimmed.to_string(),
        reason: "Định dạng liên kết zalo:// này chưa được hỗ trợ.".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_non_zalo_arguments() {
        assert_eq!(parse_zalo_deep_link("--profile"), None);
        assert_eq!(parse_zalo_deep_link("https://zalo.me/0912345678"), None);
        assert_eq!(
            extract_first_zalo_url_from_args(["alolite-desktop", "--foo", "zalo://open"]),
            Some("zalo://open")
        );
    }

    #[test]
    fn parses_focus_and_conversation_deep_links() {
        assert_eq!(
            parse_zalo_deep_link("zalo://"),
            Some(DeepLinkAction::FocusOnly)
        );
        assert_eq!(
            parse_zalo_deep_link("ZALO://open"),
            Some(DeepLinkAction::FocusOnly)
        );
        assert_eq!(
            parse_zalo_deep_link("zalo://conversation?phone=0912%20345%20678"),
            Some(DeepLinkAction::LookupPhone {
                phone: "0912345678".to_string()
            })
        );
        assert_eq!(
            parse_zalo_deep_link("zalo://chat?phone=+84912345678"),
            Some(DeepLinkAction::LookupPhone {
                phone: "+84912345678".to_string()
            })
        );
        assert_eq!(
            parse_zalo_deep_link("zalo://conversation?uid=100200300"),
            Some(DeepLinkAction::OpenThread {
                thread_id: "100200300".to_string(),
                is_group: false
            })
        );
        assert_eq!(
            parse_zalo_deep_link("zalo://chat/987654321"),
            Some(DeepLinkAction::OpenThread {
                thread_id: "987654321".to_string(),
                is_group: false
            })
        );
        assert_eq!(
            parse_zalo_deep_link("zalo://group/123456789"),
            Some(DeepLinkAction::OpenThread {
                thread_id: "123456789".to_string(),
                is_group: true
            })
        );
    }

    #[test]
    fn marks_short_invite_and_qr_links_as_unsupported_with_clear_reason() {
        assert!(matches!(
            parse_zalo_deep_link("zalo://g/zkfgeb641"),
            Some(DeepLinkAction::Unsupported { .. })
        ));
        assert!(matches!(
            parse_zalo_deep_link("zalo://qr/p/abc123"),
            Some(DeepLinkAction::Unsupported { .. })
        ));
    }
}
