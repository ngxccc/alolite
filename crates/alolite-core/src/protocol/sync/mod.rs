//! Pure mobile/cloud sync protocol, binary container crypto, and wire decoders (`INV-5`).
//! SQLite archive persistence lives in `crate::storage::sync_ingest`, composed by `CoreEngine`.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

use crate::protocol::messaging::Thread;

pub mod bin_net;
pub mod container;
pub mod controls;
pub mod history;
pub mod phone;
pub mod v2_proto;
pub mod zdb4;
pub mod zl_zip;
pub use bin_net::{
    build_synced_message_content, is_excluded_archive_msg_type, parse_bin_net_tlv, BinNetAttach,
    BinNetData, BinNetMention, BinNetQuote,
};
pub use container::{
    fetch_mobile_backup_container, fetch_sync_v2_messages, fetch_sync_v2_meta, DownloadedBackup,
};
pub use controls::{
    cancel_phone_sync, clean_sync, extract_mobile_sync_controls, request_phone_sync,
    request_phone_sync_v2, request_phone_sync_with_temp_key, request_sync_v2_message_chunks,
    resolve_znoise_ids, MobileSyncControlEvent,
};
pub use history::{fetch_thread_history, MAX_PAGES, PAGE, PAUSE};
pub use phone::{fetch_phone_messages, format_phone_sync_final_message, PhoneFetchOutcome};
pub use v2_proto::{
    generate_sync_v2_ed25519_public_key, generate_sync_v2_keys, parse_sync_chunk, ParsedProtoMsg,
    ParsedProtoPartition, SyncV2Keys,
};
pub use zdb4::decrypt_and_unpack_zdb4_container;
pub use zl_zip::{
    classify_tar_entry_path, deduplicate_message_records, derive_from_login_config,
    derive_zl_zip_key_iv, parse_zconversation_line, parse_zmessage_line, sanitize_tar_path,
    stream_tar_entries, xor_decode_zb_message, Aes256CbcReader, TarEntryHeader, ZlZipCipherParams,
    ZlZipConversationRecord, ZlZipDumpFormat, ZlZipEntryKind, ZlZipError, ZlZipMediaKind,
    ZlZipMessageRecord, ZlZipVersion,
};

#[derive(
    Default, Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type,
)]
#[serde(rename_all = "snake_case")]
pub enum PhoneSyncStage {
    #[default]
    WaitingConfirmation,
    Confirmed,
    Compressing,
    Uploading,
    Downloading,
    Decrypting,
    FetchingQueue,
    SyncingThreads,
    SavingHistory,
    Completed,
    Rejected,
    Failed,
}

impl PhoneSyncStage {
    pub fn classify(status: &str) -> Self {
        let lower = status.to_lowercase();
        if lower.contains("từ chối") || lower.contains("reject") {
            Self::Rejected
        } else if lower.contains("lỗi")
            || lower.contains("thất bại")
            || lower.contains("fail")
            || lower.contains("không thể")
        {
            Self::Failed
        } else if lower.contains("hoàn tất")
            || lower.contains("thành công")
            || lower.contains("xong")
            || lower.contains("complete")
        {
            Self::Completed
        } else if lower.contains("lưu lịch sử") || lower.contains("đang lưu") {
            Self::SavingHistory
        } else if lower.contains("hàng đợi") {
            Self::FetchingQueue
        } else if lower.contains("đồng bộ hội thoại") || lower.contains("đang đồng bộ:")
        {
            Self::SyncingThreads
        } else if lower.contains("giải mã") || lower.contains("decrypt") {
            Self::Decrypting
        } else if lower.contains("tải dữ liệu lên") || lower.contains("upload") {
            Self::Uploading
        } else if lower.contains("tải") || lower.contains("download") {
            Self::Downloading
        } else if lower.contains("nén") || lower.contains("compress") {
            Self::Compressing
        } else if lower.contains("đã xác nhận") || lower.contains("confirmed") {
            Self::Confirmed
        } else {
            Self::WaitingConfirmation
        }
    }
}

#[derive(Debug, Default)]
pub struct SyncState {
    pub cloud_cancel: AtomicBool,
    pub cloud_running: AtomicBool,
    pub phone_cancel: AtomicBool,
    pub phone_running: AtomicBool,
    pub pending_auto_phone_sync: AtomicBool,
    mobile_imported_count: AtomicUsize,
    mobile_temp_key: Mutex<String>,
    mobile_sync_status: Mutex<Option<String>>,
    mobile_sync_stage: Mutex<Option<PhoneSyncStage>>,
    pub(crate) rsa_keys: Mutex<Option<(rsa::PrivateKey, String)>>,
}

impl SyncState {
    pub fn set_latest_mobile_temp_key(&self, temp_key: &str) {
        if let Ok(mut g) = self.mobile_temp_key.lock() {
            *g = temp_key.trim().to_string();
        }
    }

    pub fn latest_mobile_temp_key(&self) -> String {
        self.mobile_temp_key
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn set_last_mobile_sync_status(&self, status: Option<String>) {
        if let Ok(mut g) = self.mobile_sync_status.lock() {
            *g = status;
        }
    }

    pub fn set_last_mobile_sync_stage(&self, stage: Option<PhoneSyncStage>) {
        if let Ok(mut g) = self.mobile_sync_stage.lock() {
            *g = stage;
        }
    }

    pub fn last_mobile_sync_stage(&self) -> Option<PhoneSyncStage> {
        self.mobile_sync_stage.lock().ok().and_then(|g| *g)
    }

    pub fn last_mobile_sync_status(&self) -> Option<String> {
        self.mobile_sync_status.lock().ok().and_then(|g| g.clone())
    }

    pub fn arm_auto_phone_sync(&self) {
        self.pending_auto_phone_sync.store(true, Ordering::SeqCst);
    }

    pub fn disarm_auto_phone_sync(&self) {
        self.pending_auto_phone_sync.store(false, Ordering::SeqCst);
    }

    pub fn take_pending_auto_phone_sync(&self) -> bool {
        self.pending_auto_phone_sync.swap(false, Ordering::SeqCst)
    }

    pub fn reset_mobile_imported_count(&self) {
        self.mobile_imported_count.store(0, Ordering::SeqCst);
    }

    pub fn add_mobile_imported_count(&self, count: usize) {
        self.mobile_imported_count
            .fetch_add(count, Ordering::SeqCst);
    }

    pub fn take_mobile_imported_count(&self) -> usize {
        self.mobile_imported_count.swap(0, Ordering::SeqCst)
    }
}

/// Returns the oldest numeric server message ID in `t` if different from `current`, skipping `out_*` echoes.
pub fn next_cursor(t: &Thread, current: &str) -> Option<String> {
    let oldest = t
        .messages
        .iter()
        .map(|m| m.id.as_str())
        .find(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))?;
    (oldest != current).then(|| oldest.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::messaging::ChatMessage;

    fn thread_with(ids: &[&str]) -> Thread {
        Thread {
            id: "g1".into(),
            name: "Nhóm".into(),
            is_group: true,
            messages: ids
                .iter()
                .map(|id| ChatMessage {
                    id: (*id).into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn cursor_moves_to_the_oldest_server_message() {
        assert_eq!(
            next_cursor(&thread_with(&["5", "9"]), "9").as_deref(),
            Some("5")
        );
        assert_eq!(
            next_cursor(&thread_with(&["out_1", "7", "9"]), "9").as_deref(),
            Some("7")
        );
    }

    #[test]
    fn cursor_stops_when_page_brought_nothing_older() {
        assert_eq!(next_cursor(&thread_with(&["5", "9"]), "5"), None);
        assert_eq!(next_cursor(&thread_with(&[]), "5"), None);
        assert_eq!(next_cursor(&thread_with(&["", "out_2"]), "5"), None);
    }

    #[test]
    fn mobile_imported_count_accumulates_and_resets_cleanly() {
        let state = SyncState::default();
        assert_eq!(state.take_mobile_imported_count(), 0);

        state.add_mobile_imported_count(120);
        state.add_mobile_imported_count(30);
        assert_eq!(state.take_mobile_imported_count(), 150);
        assert_eq!(state.take_mobile_imported_count(), 0);

        state.add_mobile_imported_count(42);
        state.reset_mobile_imported_count();
        assert_eq!(state.take_mobile_imported_count(), 0);
    }

    #[test]
    fn phone_sync_stage_classifies_all_progress_messages_accurately() {
        assert_eq!(
            PhoneSyncStage::classify("Đang gửi yêu cầu tới Zalo điện thoại…"),
            PhoneSyncStage::WaitingConfirmation
        );
        assert_eq!(
            PhoneSyncStage::classify("Đang nhận tin nhắn hàng đợi…"),
            PhoneSyncStage::FetchingQueue
        );
        assert_eq!(
            PhoneSyncStage::classify("Đang nhận lô hàng đợi #2…"),
            PhoneSyncStage::FetchingQueue
        );
        assert_eq!(
            PhoneSyncStage::classify("Đang đồng bộ hội thoại (1/4)…"),
            PhoneSyncStage::SyncingThreads
        );
        assert_eq!(
            PhoneSyncStage::classify("Đang đồng bộ: Cloud của tôi (1/2)…"),
            PhoneSyncStage::SyncingThreads
        );
        assert_eq!(
            PhoneSyncStage::classify("Đang lưu lịch sử tin nhắn…"),
            PhoneSyncStage::SavingHistory
        );
        assert_eq!(
            PhoneSyncStage::classify(
                "Điện thoại đã xác nhận đồng bộ — đang nén và đóng gói tin nhắn…"
            ),
            PhoneSyncStage::Compressing
        );
    }
}
