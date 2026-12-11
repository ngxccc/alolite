use std::sync::Mutex;

use alolite_core::logger;
use tauri::{AppHandle, Emitter, Manager};
use url::Url;

/// Desktop-host-owned deep-link event payload (`ADR-0004`: `FocusOnly` is a
/// window-host concern and intentionally stays out of `alolite-core`).
/// Wire shape is verified by `deep_link_action_serializes_exact_wire_contract`
/// and `scripts/checks/frontend-hygiene.ts` against `apps/desktop/src/shared/api/ipc.ts`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DeepLinkAction {
    FocusOnly,
    OpenThread { thread_id: String, is_group: bool },
    LookupPhone { phone: String },
    Unsupported { raw_url: String, reason: String },
}

#[derive(Default)]
struct PendingInner {
    frontend_ready: bool,
    pending: Option<DeepLinkAction>,
}

#[derive(Default)]
pub struct PendingDeepLinkState {
    inner: Mutex<PendingInner>,
}

impl PendingDeepLinkState {
    /// Buffers `action` while the frontend is booting; once `take_pending` has run,
    /// returns `Some(action)` so the caller emits it immediately outside the lock.
    fn queue_or_ready(&self, action: DeepLinkAction) -> Option<DeepLinkAction> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.frontend_ready {
            Some(action)
        } else {
            guard.pending = Some(action);
            None
        }
    }

    pub fn record_or_emit(&self, app: &AppHandle, action: DeepLinkAction) {
        if let Some(ready_action) = self.queue_or_ready(action) {
            if let Err(err) = app.emit("deep-link", ready_action) {
                logger::log_error("deep-link", &format!("emit deep-link event: {err}"));
            }
        }
    }

    pub fn take_pending(&self) -> Option<DeepLinkAction> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.frontend_ready = true;
        guard.pending.take()
    }

    /// Marks the main WebView as unloaded (e.g. tray unload) so subsequent
    /// deep links buffer again until the recreated WebView calls `take_pending`.
    pub fn mark_frontend_unloaded(&self) {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.frontend_ready = false;
    }
}

pub fn focus_main_window(app: &AppHandle) {
    if let Some(state) = app.try_state::<crate::commands::AppCoreState>() {
        if let Some(tray) = &state.tray {
            tray.show_main_window();
            return;
        }
    }
    if let Some(win) = app.get_webview_window("main") {
        if let Err(err) = win.unminimize() {
            logger::log_tag(
                "deep-link",
                logger::LogLevel::Warn,
                &format!("unminimize main window: {err}"),
            );
        }
        if let Err(err) = win.show() {
            logger::log_tag(
                "deep-link",
                logger::LogLevel::Warn,
                &format!("show main window: {err}"),
            );
        }
        if let Err(err) = win.set_focus() {
            logger::log_tag(
                "deep-link",
                logger::LogLevel::Warn,
                &format!("focus main window: {err}"),
            );
        }
    }
    if let Some(state) = app.try_state::<crate::commands::AppCoreState>() {
        state.notifications.on_window_shown();
    }
}

#[must_use = "returns false when the URL is not a recognized zalo:// deep link"]
pub fn dispatch_deep_link_url(app: &AppHandle, raw_url: &str) -> bool {
    let Some(action) = parse_zalo_deep_link(raw_url) else {
        return false;
    };
    focus_main_window(app);
    if let Some(state) = app.try_state::<PendingDeepLinkState>() {
        state.record_or_emit(app, action);
    } else if let Err(err) = app.emit("deep-link", action) {
        logger::log_error("deep-link", &format!("emit deep-link event: {err}"));
    }
    true
}

pub fn extract_first_zalo_url_from_args<'a>(
    args: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    args.into_iter().find(|arg| is_zalo_uri(arg))
}

pub(crate) fn is_zalo_uri(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed.len() >= 7
        && trimmed
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("zalo://"))
}

/// Decodes `%XX` sequences without converting `+` into spaces, preserving `+84...` phone prefixes.
fn percent_decode_preserve_plus(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if let (Some(&h1), Some(&h2)) = (bytes.get(i + 1), bytes.get(i + 2)) {
                if let (Some(d1), Some(d2)) = (hex_val(h1), hex_val(h2)) {
                    out.push((d1 << 4) | d2);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn raw_query_param(url: &Url, keys: &[&str]) -> Option<String> {
    let query = url.query()?;
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (raw_k, raw_v) = pair.split_once('=').unwrap_or((pair, ""));
        let key = percent_decode_preserve_plus(raw_k);
        if keys.iter().any(|target| key.eq_ignore_ascii_case(target)) {
            let val = percent_decode_preserve_plus(raw_v);
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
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
    url.path_segments().and_then(|mut segs| {
        segs.find_map(|s| {
            let decoded = percent_decode_preserve_plus(s);
            let trimmed = decoded.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        })
    })
}

fn is_numeric_or_group_id(id: &str) -> bool {
    let clean = id
        .strip_prefix("group_")
        .or_else(|| id.strip_prefix('g'))
        .unwrap_or(id);
    !clean.is_empty() && clean.chars().all(|c| c.is_ascii_digit())
}

fn parse_conversation_like(url: &Url, raw_url: &str, path_seg: Option<String>) -> DeepLinkAction {
    if let Some(phone_raw) = raw_query_param(url, &["phone", "sdt"]) {
        return match normalize_phone(&phone_raw) {
            Some(phone) => DeepLinkAction::LookupPhone { phone },
            None => DeepLinkAction::Unsupported {
                raw_url: raw_url.to_string(),
                reason: "Số điện thoại trong liên kết zalo:// không hợp lệ.".to_string(),
            },
        };
    }
    if let Some(gid) = raw_query_param(url, &["gid", "group_id", "groupId"]) {
        if is_numeric_or_group_id(&gid) {
            return DeepLinkAction::OpenThread {
                thread_id: gid,
                is_group: true,
            };
        }
        return DeepLinkAction::Unsupported {
            raw_url: raw_url.to_string(),
            reason: "ID nhóm trong liên kết zalo:// không hợp lệ.".to_string(),
        };
    }
    if let Some(uid) = raw_query_param(url, &["uid", "id", "user_id", "userId"]) {
        let is_group = uid.starts_with('g') || uid.starts_with("group_");
        if is_numeric_or_group_id(&uid) {
            return DeepLinkAction::OpenThread {
                thread_id: uid,
                is_group,
            };
        }
        return DeepLinkAction::Unsupported {
            raw_url: raw_url.to_string(),
            reason: "ID hội thoại trong liên kết zalo:// không hợp lệ.".to_string(),
        };
    }
    if let Some(seg) = path_seg {
        let is_group = seg.starts_with('g') || seg.starts_with("group_");
        if is_numeric_or_group_id(&seg) {
            return DeepLinkAction::OpenThread {
                thread_id: seg,
                is_group,
            };
        }
        return DeepLinkAction::Unsupported {
            raw_url: raw_url.to_string(),
            reason: "Định danh hội thoại trong liên kết zalo:// không hợp lệ.".to_string(),
        };
    }
    DeepLinkAction::FocusOnly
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

    if host.is_empty() || host == "open" {
        if raw_query_param(
            &url,
            &[
                "phone", "sdt", "gid", "group_id", "groupId", "uid", "id", "user_id", "userId",
            ],
        )
        .is_some()
        {
            return Some(parse_conversation_like(&url, trimmed, None));
        }
        if let Some(seg) = path_seg {
            if matches!(
                seg.to_ascii_lowercase().as_str(),
                "conversation" | "chat" | "profile" | "user" | "p"
            ) {
                return Some(DeepLinkAction::FocusOnly);
            }
            return Some(DeepLinkAction::Unsupported {
                raw_url: trimmed.to_string(),
                reason: "Định dạng liên kết zalo:// này chưa được hỗ trợ.".to_string(),
            });
        }
        return Some(DeepLinkAction::FocusOnly);
    }

    if matches!(
        host.as_str(),
        "conversation" | "chat" | "profile" | "user" | "p"
    ) {
        return Some(parse_conversation_like(&url, trimmed, path_seg));
    }

    if matches!(host.as_str(), "group" | "g") {
        if let Some(gid) = raw_query_param(&url, &["gid", "group_id", "groupId", "id"]) {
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
        if let Some(phone_raw) = raw_query_param(&url, &["phone", "sdt"]) {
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
        assert_eq!(
            extract_first_zalo_url_from_args(["alolite-desktop", "--profile", "work"]),
            None
        );
    }

    #[test]
    fn parses_focus_and_conversation_deep_links() {
        assert_eq!(
            parse_zalo_deep_link("zalo://"),
            Some(DeepLinkAction::FocusOnly)
        );
        assert_eq!(
            parse_zalo_deep_link("zalo://?"),
            Some(DeepLinkAction::FocusOnly)
        );
        assert_eq!(
            parse_zalo_deep_link("ZALO://open/"),
            Some(DeepLinkAction::FocusOnly)
        );
        assert_eq!(
            parse_zalo_deep_link("zalo://?uid=100200300"),
            Some(DeepLinkAction::OpenThread {
                thread_id: "100200300".to_string(),
                is_group: false
            })
        );
        assert_eq!(
            parse_zalo_deep_link("zalo://open?phone=0912345678"),
            Some(DeepLinkAction::LookupPhone {
                phone: "0912345678".to_string()
            })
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
            parse_zalo_deep_link("zalo://chat?sdt=%2B84912345678"),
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
            parse_zalo_deep_link("zalo://chat?groupId=123456"),
            Some(DeepLinkAction::OpenThread {
                thread_id: "123456".to_string(),
                is_group: true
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
            parse_zalo_deep_link("zalo://group/g%31%32%33"),
            Some(DeepLinkAction::OpenThread {
                thread_id: "g123".to_string(),
                is_group: true
            })
        );
    }

    #[test]
    fn rejects_invalid_phone_or_short_invite_and_qr_links() {
        assert!(matches!(
            parse_zalo_deep_link("zalo://conversation?phone=123"),
            Some(DeepLinkAction::Unsupported { .. })
        ));
        assert!(matches!(
            parse_zalo_deep_link("zalo://g/zkfgeb641"),
            Some(DeepLinkAction::Unsupported { .. })
        ));
        assert!(matches!(
            parse_zalo_deep_link("zalo://qr/p/abc123"),
            Some(DeepLinkAction::Unsupported { .. })
        ));
        assert_eq!(
            parse_zalo_deep_link("zalo://zalo.me/?phone=0912345678"),
            Some(DeepLinkAction::LookupPhone {
                phone: "0912345678".to_string()
            })
        );
        assert!(matches!(
            parse_zalo_deep_link("zalo://[::1"),
            Some(DeepLinkAction::Unsupported { .. })
        ));
    }

    #[test]
    fn pending_deep_link_state_buffers_until_taken_then_transitions_to_ready() {
        let state = PendingDeepLinkState::default();
        assert_eq!(
            state.queue_or_ready(DeepLinkAction::OpenThread {
                thread_id: "1".into(),
                is_group: false
            }),
            None
        );
        assert_eq!(
            state.queue_or_ready(DeepLinkAction::OpenThread {
                thread_id: "2".into(),
                is_group: false
            }),
            None
        );
        assert_eq!(
            state.take_pending(),
            Some(DeepLinkAction::OpenThread {
                thread_id: "2".into(),
                is_group: false
            })
        );
        assert_eq!(state.take_pending(), None);
        assert_eq!(
            state.queue_or_ready(DeepLinkAction::FocusOnly),
            Some(DeepLinkAction::FocusOnly)
        );
        state.mark_frontend_unloaded();
        assert_eq!(
            state.queue_or_ready(DeepLinkAction::OpenThread {
                thread_id: "3".into(),
                is_group: true,
            }),
            None
        );
        assert_eq!(
            state.take_pending(),
            Some(DeepLinkAction::OpenThread {
                thread_id: "3".into(),
                is_group: true,
            })
        );
    }

    #[test]
    fn deep_link_action_serializes_exact_wire_contract() {
        assert_eq!(
            serde_json::to_value(DeepLinkAction::FocusOnly).unwrap(),
            serde_json::json!({ "kind": "focus_only" })
        );
        assert_eq!(
            serde_json::to_value(DeepLinkAction::OpenThread {
                thread_id: "100200300".into(),
                is_group: true,
            })
            .unwrap(),
            serde_json::json!({
                "kind": "open_thread",
                "thread_id": "100200300",
                "is_group": true,
            })
        );
        assert_eq!(
            serde_json::to_value(DeepLinkAction::LookupPhone {
                phone: "+84912345678".into(),
            })
            .unwrap(),
            serde_json::json!({
                "kind": "lookup_phone",
                "phone": "+84912345678",
            })
        );
        assert_eq!(
            serde_json::to_value(DeepLinkAction::Unsupported {
                raw_url: "zalo://bad".into(),
                reason: "invalid".into(),
            })
            .unwrap(),
            serde_json::json!({
                "kind": "unsupported",
                "raw_url": "zalo://bad",
                "reason": "invalid",
            })
        );
    }
}
