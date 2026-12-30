//! Tier 1 Rust E2E tests for custom ringtone and ringback validation against real filesystem paths.

#![allow(clippy::unwrap_used, reason = "E2E test assertions")]

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use alolite_call_media::ringtone::{
    is_supported_ringtone_extension, resolve_ringtone_source, validate_custom_audio_path,
    RingtoneSource, RingtoneValidationError, ALLOWED_RINGTONE_EXTENSIONS, MAX_RINGTONE_FILE_BYTES,
};

static TMP_COUNTER: AtomicU64 = AtomicU64::new(1);

fn unique_temp_dir() -> PathBuf {
    let id = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("alolite-ringtone-e2e-{}-{id}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_sample(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    let mut file = File::create(&path).unwrap();
    file.write_all(bytes).unwrap();
    path
}

#[test]
fn validates_supported_audio_files_and_resolves_custom_source() {
    let dir = unique_temp_dir();

    for ext in ALLOWED_RINGTONE_EXTENSIONS {
        let lower = write_sample(&dir, &format!("tone.{ext}"), b"RIFF");
        assert!(is_supported_ringtone_extension(&lower));
        assert_eq!(validate_custom_audio_path(&lower), Ok(lower.clone()));
        assert_eq!(
            resolve_ringtone_source(lower.to_str()),
            RingtoneSource::Custom(lower)
        );

        let upper = write_sample(&dir, &format!("ALT.{}", ext.to_uppercase()), b"RIFF");
        assert!(is_supported_ringtone_extension(&upper));
        assert_eq!(validate_custom_audio_path(&upper), Ok(upper));
    }

    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn rejects_invalid_paths_directories_oversized_files_and_symlinks() {
    let dir = unique_temp_dir();

    assert_eq!(
        resolve_ringtone_source(None),
        RingtoneSource::DefaultFallback { reason: None }
    );
    assert_eq!(
        resolve_ringtone_source(Some("   ")),
        RingtoneSource::DefaultFallback { reason: None }
    );

    assert_eq!(
        validate_custom_audio_path(Path::new("")),
        Err(RingtoneValidationError::EmptyPath)
    );
    assert_eq!(
        validate_custom_audio_path(Path::new("ring.wav")),
        Err(RingtoneValidationError::RelativePath)
    );

    let unsupported = write_sample(&dir, "note.txt", b"hello");
    let unsupported_err = validate_custom_audio_path(&unsupported).unwrap_err();
    assert_eq!(
        unsupported_err,
        RingtoneValidationError::UnsupportedExtension("txt".to_string())
    );
    assert!(unsupported_err.to_string().contains(".txt"));

    let missing = dir.join("missing.ogg");
    assert_eq!(
        resolve_ringtone_source(missing.to_str()),
        RingtoneSource::DefaultFallback {
            reason: Some(RingtoneValidationError::NotFound),
        }
    );

    let subdir = dir.join("folder.wav");
    fs::create_dir_all(&subdir).unwrap();
    assert_eq!(
        validate_custom_audio_path(&subdir),
        Err(RingtoneValidationError::NotRegularFile)
    );

    let oversized = dir.join("huge.flac");
    let file = File::create(&oversized).unwrap();
    file.set_len(MAX_RINGTONE_FILE_BYTES + 1).unwrap();
    drop(file);
    assert_eq!(
        validate_custom_audio_path(&oversized),
        Err(RingtoneValidationError::TooLarge {
            size_bytes: MAX_RINGTONE_FILE_BYTES + 1,
            max_bytes: MAX_RINGTONE_FILE_BYTES,
        })
    );

    #[cfg(unix)]
    {
        let target = write_sample(&dir, "real.opus", b"OggS");
        let link = dir.join("link.opus");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert_eq!(
            validate_custom_audio_path(&link),
            Err(RingtoneValidationError::SymlinkNotAllowed)
        );
    }

    fs::remove_dir_all(&dir).unwrap();
}
