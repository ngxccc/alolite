use std::collections::HashMap;

use base64::Engine as _;
use serde::Serialize;

use crate::core::settings::AppSettings;
use alolite_common::logger::{LogEntry, ScanFinding};
use alolite_protocol::messaging::{ConversationLabelsSnapshot, StickerItem, Thread};
use alolite_services::account_manager::AccountProfile;

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct PinnedPackMeta {
    pub cate_id: u64,
    pub name: String,
    pub items: Vec<StickerItem>,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct ImportSummaryDto {
    pub threads_imported: usize,
    pub messages_imported: usize,
    pub source_path: String,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct DevCryptoInfo {
    pub zpw_ver: &'static str,
    pub zpw_type: &'static str,
    pub cipher_algo: &'static str,
    pub sign_key_formula: &'static str,
    pub param_cipher_key_len: usize,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct DevDiagnosticsSnapshot {
    pub dev_mode: bool,
    pub logs: Vec<LogEntry>,
    pub findings: Vec<ScanFinding>,
    pub crypto: DevCryptoInfo,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct CoreBootstrapSnapshot {
    pub app_version: &'static str,
    pub dev_mode: bool,
    pub logged_in: bool,
    pub uin: String,
    pub display_name: String,
    pub avatar: Option<String>,
    pub threads: Vec<Thread>,
    pub contact_aliases: HashMap<String, String>,
    pub conversation_labels: ConversationLabelsSnapshot,
    pub quick_messages: alolite_protocol::business::QuickMessagesSnapshot,
    pub settings: AppSettings,
    pub saved_accounts: Vec<AccountProfile>,
    pub popular_stickers: Vec<StickerItem>,
    pub onion_stickers: Vec<StickerItem>,
    pub pinned_packs: Vec<PinnedPackMeta>,
    pub app_logo_data_url: String,
    pub active_db_path: String,
    pub sync_running: bool,
    pub phone_sync_running: bool,
    pub inline_video_supported: bool,
    pub inline_video_reason: Option<String>,
    pub voice_call_supported: bool,
    pub voice_call_reason: Option<String>,
}

fn encode_png_asset(bytes: &[u8]) -> String {
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    format!("data:image/png;base64,{b64}")
}

pub fn embedded_app_logo_data_url() -> String {
    encode_png_asset(crate::APP_ICON_PNG)
}

/// Probes host GStreamer elements so `WebKitWebProcess` never crashes on missing codecs.
pub fn detect_inline_video_support() -> (bool, Option<String>) {
    #[cfg(target_os = "linux")]
    {
        let has_element = |name: &str| -> Option<bool> {
            std::process::Command::new("gst-inspect-1.0")
                .args(["--exists", name])
                .status()
                .ok()
                .map(|st| st.success())
        };
        let has_so = |file: &str| -> bool {
            [
                "/usr/lib/gstreamer-1.0",
                "/usr/lib/x86_64-linux-gnu/gstreamer-1.0",
                "/usr/lib/aarch64-linux-gnu/gstreamer-1.0",
                "/usr/lib64/gstreamer-1.0",
            ]
            .iter()
            .any(|dir| std::path::Path::new(dir).join(file).exists())
        };
        let has_auto =
            has_element("autoaudiosink").unwrap_or_else(|| has_so("libgstautodetect.so"));
        let has_mp4 = has_element("qtdemux").unwrap_or_else(|| has_so("libgstisomp4.so"));
        if !has_auto || !has_mp4 {
            return (
                false,
                Some(
                    "Thiếu GStreamer (gst-plugins-base, gst-plugins-good, gst-libav) — hãy cài để phát video trực tiếp hoặc mở bằng trình phát ngoài."
                        .to_string(),
                ),
            );
        }
    }
    (true, None)
}
