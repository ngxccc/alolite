//! Clean-room `.zl.zip` / `.zip` Zalo PC backup container decryption, TAR streaming, and NDJSON parsing (`INV-5`).
//! Strictly protocol/crypto only: zero `rusqlite` or `Session`/HTTP imports.

mod crypto;
mod ndjson;
mod tar;
#[cfg(test)]
mod tests;
pub mod types;

pub use crypto::{derive_from_login_config, derive_zl_zip_key_iv, Aes256CbcReader};
pub use ndjson::{
    deduplicate_message_records, parse_zconversation_line, parse_zmessage_line,
    xor_decode_zb_message,
};
pub use tar::{classify_tar_entry_path, sanitize_tar_path, stream_tar_entries};
pub use types::*;

use std::fmt;
use std::io;
use std::path::Path;

pub const MAX_TAR_ENTRIES: usize = 500_000;
pub const MAX_DB_DUMP_BYTES: u64 = 256 * 1024 * 1024;
pub const MAX_MEDIA_ENTRY_BYTES: u64 = 128 * 1024 * 1024;

impl ZlZipVersion {
    #[must_use]
    pub fn from_path(path: &Path) -> Self {
        let lower = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if lower.ends_with(".zl.zip") {
            Self::V2
        } else {
            Self::V1
        }
    }
}

impl ZlZipMediaKind {
    pub(crate) fn from_segment(seg: &str) -> Option<Self> {
        match seg {
            "picture" => Some(Self::Picture),
            "video" => Some(Self::Video),
            "file" => Some(Self::File),
            "fileNoise" => Some(Self::FileNoise),
            "Cache" => Some(Self::Cache),
            _ => None,
        }
    }
}

impl ZlZipError {
    /// Numeric error code aligned with Zalo PC restore error taxonomy.
    #[must_use]
    pub const fn error_no(&self) -> u8 {
        match self {
            Self::NoSpace => 3,
            Self::InvalidPassphrase | Self::DecryptionFailed | Self::InvalidArchive(_) => 8,
            Self::WrongUserId { .. } => 9,
            Self::DatabaseImport(_) => 10,
            Self::MediaNotCompatible => 11,
            Self::Io(_) => 8,
        }
    }
}

impl fmt::Display for ZlZipError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPassphrase => {
                f.write_str("Thiếu hoặc sai định dạng khóa giải mã từ phiên đăng nhập (error 8)")
            }
            Self::DecryptionFailed => f.write_str(
                "Không thể giải mã tệp sao lưu .zl.zip: sai khóa tài khoản hoặc tệp bị hỏng (error 8)",
            ),
            Self::InvalidArchive(msg) => {
                write!(f, "Tệp sao lưu .zl.zip không hợp lệ: {msg} (error 8)")
            }
            Self::NoSpace => {
                f.write_str("Không đủ dung lượng ổ đĩa để giải nén bản sao lưu (error 3)")
            }
            Self::WrongUserId { expected, found } => match found {
                Some(other) => write!(
                    f,
                    "Bản sao lưu thuộc tài khoản khác ({other}), không khớp tài khoản hiện tại ({expected}) (error 9)"
                ),
                None => write!(
                    f,
                    "Không tìm thấy dữ liệu của tài khoản hiện tại ({expected}) trong bản sao lưu (error 9)"
                ),
            },
            Self::MediaNotCompatible => f.write_str(
                "Cấu trúc thư mục media trong bản sao lưu không tương thích (error 11)",
            ),
            Self::DatabaseImport(msg) => {
                write!(f, "Lỗi nhập cơ sở dữ liệu lịch sử: {msg} (error 10)")
            }
            Self::Io(err) => write!(f, "Lỗi đọc/ghi tệp sao lưu: {err}"),
        }
    }
}

impl std::error::Error for ZlZipError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<io::Error> for ZlZipError {
    fn from(err: io::Error) -> Self {
        if err.kind() == io::ErrorKind::StorageFull || is_enospc(&err) {
            Self::NoSpace
        } else {
            Self::Io(err)
        }
    }
}

fn is_enospc(err: &io::Error) -> bool {
    #[cfg(unix)]
    {
        err.raw_os_error() == Some(28)
    }
    #[cfg(windows)]
    {
        matches!(err.raw_os_error(), Some(112) | Some(39))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = err;
        false
    }
}
