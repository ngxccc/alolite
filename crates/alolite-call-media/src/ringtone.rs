//! Validation and fallback resolution for custom call ringtone and ringback audio files.

use std::fmt;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

/// Supported audio container/codec extensions for custom ringtones and ringback tones.
pub const ALLOWED_RINGTONE_EXTENSIONS: &[&str] = &["wav", "mp3", "ogg", "flac", "opus"];

/// Hard upper bound (16 MiB) to prevent accidentally loading very large files as call tones.
pub const MAX_RINGTONE_FILE_BYTES: u64 = 16 * 1024 * 1024;

/// Which audio source to use for an incoming ringtone or outgoing ringback tone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RingtoneSource {
    /// Validated absolute path to a readable custom audio file.
    Custom(PathBuf),
    /// Fall back to the built-in synthesized tone, optionally carrying why the custom path failed.
    DefaultFallback {
        reason: Option<RingtoneValidationError>,
    },
}

/// Validation failure reasons for a user-selected custom ringtone or ringback file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RingtoneValidationError {
    EmptyPath,
    RelativePath,
    UnsupportedExtension(String),
    NotFound,
    SymlinkNotAllowed,
    NotRegularFile,
    TooLarge { size_bytes: u64, max_bytes: u64 },
    Unreadable(String),
}

impl fmt::Display for RingtoneValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyPath => f.write_str("Đường dẫn tệp âm thanh trống."),
            Self::RelativePath => f.write_str("Đường dẫn tệp âm thanh phải là đường dẫn tuyệt đối."),
            Self::UnsupportedExtension(ext) => write!(
                f,
                "Định dạng âm thanh '.{ext}' không được hỗ trợ (chỉ hỗ trợ WAV, MP3, OGG, FLAC, OPUS)."
            ),
            Self::NotFound => f.write_str("Không tìm thấy tệp âm thanh đã chọn."),
            Self::SymlinkNotAllowed => f.write_str("Không chấp nhận liên kết tượng trưng (symlink) làm nhạc chuông."),
            Self::NotRegularFile => f.write_str("Đường dẫn đã chọn không phải là tệp thông thường."),
            Self::TooLarge {
                size_bytes,
                max_bytes,
            } => write!(
                f,
                "Tệp âm thanh quá lớn ({size_bytes} byte; giới hạn {max_bytes} byte)."
            ),
            Self::Unreadable(detail) => write!(f, "Không thể đọc tệp âm thanh: {detail}"),
        }
    }
}

impl std::error::Error for RingtoneValidationError {}

/// Returns `true` when `path` ends with one of [`ALLOWED_RINGTONE_EXTENSIONS`] (case-insensitive).
pub fn is_supported_ringtone_extension(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    ALLOWED_RINGTONE_EXTENSIONS
        .iter()
        .any(|allowed| ext.eq_ignore_ascii_case(allowed))
}

/// Validates that `path` points to a readable, regular, non-symlink audio file within size limits.
pub fn validate_custom_audio_path(path: &Path) -> Result<PathBuf, RingtoneValidationError> {
    if path.as_os_str().is_empty() {
        return Err(RingtoneValidationError::EmptyPath);
    }
    if !path.is_absolute() {
        return Err(RingtoneValidationError::RelativePath);
    }
    if !is_supported_ringtone_extension(path) {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_string();
        return Err(RingtoneValidationError::UnsupportedExtension(ext));
    }

    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(RingtoneValidationError::NotFound);
        }
        Err(err) => return Err(RingtoneValidationError::Unreadable(err.to_string())),
    };
    if meta.file_type().is_symlink() {
        return Err(RingtoneValidationError::SymlinkNotAllowed);
    }
    if !meta.is_file() {
        return Err(RingtoneValidationError::NotRegularFile);
    }
    if meta.len() > MAX_RINGTONE_FILE_BYTES {
        return Err(RingtoneValidationError::TooLarge {
            size_bytes: meta.len(),
            max_bytes: MAX_RINGTONE_FILE_BYTES,
        });
    }

    let mut file =
        File::open(path).map_err(|err| RingtoneValidationError::Unreadable(err.to_string()))?;
    let mut probe = [0u8; 1];
    file.read(&mut probe)
        .map_err(|err| RingtoneValidationError::Unreadable(err.to_string()))?;

    Ok(path.to_path_buf())
}

/// Resolves an optional configured ringtone/ringback path, falling back cleanly when unset or invalid.
pub fn resolve_ringtone_source(custom_path: Option<&str>) -> RingtoneSource {
    let Some(raw) = custom_path.map(str::trim).filter(|s| !s.is_empty()) else {
        return RingtoneSource::DefaultFallback { reason: None };
    };
    match validate_custom_audio_path(Path::new(raw)) {
        Ok(path) => RingtoneSource::Custom(path),
        Err(err) => RingtoneSource::DefaultFallback { reason: Some(err) },
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TMP_COUNTER: AtomicU64 = AtomicU64::new(1);

    fn unique_temp_dir() -> PathBuf {
        let id = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("alolite-ringtone-test-{}-{id}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_sample(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        let p = dir.join(name);
        let mut f = File::create(&p).unwrap();
        f.write_all(bytes).unwrap();
        p
    }

    #[test]
    fn accepts_all_supported_extensions_case_insensitively() {
        let dir = unique_temp_dir();
        for name in ["a.wav", "b.MP3", "c.ogg", "d.Flac", "e.opus"] {
            let p = write_sample(&dir, name, b"RIFF");
            assert_eq!(validate_custom_audio_path(&p).unwrap(), p);
            assert_eq!(
                resolve_ringtone_source(p.to_str()),
                RingtoneSource::Custom(p.clone())
            );
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rejects_empty_relative_missing_and_unsupported_paths() {
        assert_eq!(
            validate_custom_audio_path(Path::new("")),
            Err(RingtoneValidationError::EmptyPath)
        );
        assert_eq!(
            validate_custom_audio_path(Path::new("tone.wav")),
            Err(RingtoneValidationError::RelativePath)
        );
        assert_eq!(
            resolve_ringtone_source(None),
            RingtoneSource::DefaultFallback { reason: None }
        );
        assert_eq!(
            resolve_ringtone_source(Some("   ")),
            RingtoneSource::DefaultFallback { reason: None }
        );

        let dir = unique_temp_dir();
        let bad_ext = write_sample(&dir, "note.txt", b"hello");
        assert_eq!(
            validate_custom_audio_path(&bad_ext),
            Err(RingtoneValidationError::UnsupportedExtension("txt".into()))
        );
        let missing = dir.join("missing.wav");
        assert_eq!(
            validate_custom_audio_path(&missing),
            Err(RingtoneValidationError::NotFound)
        );
        assert_eq!(
            resolve_ringtone_source(missing.to_str()),
            RingtoneSource::DefaultFallback {
                reason: Some(RingtoneValidationError::NotFound)
            }
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rejects_directory_and_oversized_file() {
        let dir = unique_temp_dir();
        let fake_dir = dir.join("folder.wav");
        fs::create_dir(&fake_dir).unwrap();
        assert_eq!(
            validate_custom_audio_path(&fake_dir),
            Err(RingtoneValidationError::NotRegularFile)
        );

        let big = dir.join("big.wav");
        let f = File::create(&big).unwrap();
        f.set_len(MAX_RINGTONE_FILE_BYTES + 1).unwrap();
        assert_eq!(
            validate_custom_audio_path(&big),
            Err(RingtoneValidationError::TooLarge {
                size_bytes: MAX_RINGTONE_FILE_BYTES + 1,
                max_bytes: MAX_RINGTONE_FILE_BYTES,
            })
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink() {
        let dir = unique_temp_dir();
        let real = write_sample(&dir, "real.wav", b"data");
        let link = dir.join("link.wav");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert_eq!(
            validate_custom_audio_path(&link),
            Err(RingtoneValidationError::SymlinkNotAllowed)
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
