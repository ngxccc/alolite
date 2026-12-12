use serde_json::{Map, Value};
use std::io::{self};
use zeroize::{Zeroize, ZeroizeOnDrop};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZlZipVersion {
    /// Current `.zl.zip` container (SHA-256 key, `"zie" + dkey[0..13]` IV).
    V2,
    /// Legacy `.zip` container (OpenSSL `EVP_BytesToKey` MD5 over SHA-256(dkey)).
    V1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZlZipDumpFormat {
    /// Legacy `.zb` NDJSON with per-message UTF-16 XOR obfuscation.
    V0Zb,
    /// Current `.zdb` plaintext UTF-8 NDJSON inside AES-256-CBC container.
    V4Zdb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZlZipMediaKind {
    Picture,
    Video,
    File,
    FileNoise,
    Cache,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZlZipEntryKind {
    MessageDump {
        uid: String,
        format: ZlZipDumpFormat,
    },
    ConversationDump {
        uid: String,
        format: ZlZipDumpFormat,
    },
    MediaV2 {
        uid: String,
        conv_id: String,
        kind: ZlZipMediaKind,
        rel_path: String,
        file_name: String,
    },
    MediaV1 {
        uid: String,
        kind: ZlZipMediaKind,
        rel_path: String,
        file_name: String,
    },
    Other {
        uid: String,
        rel_path: String,
    },
}

/// Typed error taxonomy matching Zalo PC backup restore error codes (`IMPORT_*`).
#[derive(Debug)]
pub enum ZlZipError {
    InvalidPassphrase,
    DecryptionFailed,
    InvalidArchive(String),
    NoSpace,
    WrongUserId {
        expected: String,
        found: Option<String>,
    },
    MediaNotCompatible,
    DatabaseImport(String),
    Io(io::Error),
}

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct ZlZipCipherParams {
    pub key: [u8; 32],
    pub iv: [u8; 16],
}

#[derive(Debug, Clone)]
pub struct TarEntryHeader {
    pub path: String,
    pub size: u64,
    pub is_dir: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZlZipConversationRecord {
    pub user_id: String,
    pub display_name: Option<String>,
    pub is_group: bool,
    pub first_sms_local_id: Option<String>,
    pub last_sms_local_id: Option<String>,
    pub responded_by_me: bool,
    pub num_msg: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZlZipMessageRecord {
    pub msg_id: String,
    pub cli_msg_id: Option<String>,
    pub from_uid: String,
    pub to_uid: String,
    pub sender_name: String,
    pub msg_type: String,
    pub ts_ms: i64,
    pub text: String,
    pub is_starred: bool,
    pub local_path: Option<String>,
    pub remote_urls: Vec<String>,
    pub media_file_hints: Vec<String>,
    pub meta: Map<String, Value>,
}
