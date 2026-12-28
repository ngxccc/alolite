//! Local storage usage breakdown and cache clearing helpers (Refs #334).

use std::path::Path;

use serde::{Deserialize, Serialize};

/// Byte-size breakdown of AloLite's local storage directories.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageUsageBreakdown {
    pub database_bytes: u64,
    pub media_cache_bytes: u64,
    pub logs_bytes: u64,
}

impl StorageUsageBreakdown {
    pub fn total_bytes(&self) -> u64 {
        self.database_bytes
            .saturating_add(self.media_cache_bytes)
            .saturating_add(self.logs_bytes)
    }
}

/// Computes the total size in bytes of a file or directory tree.
/// Missing or unreadable entries are treated as `0` bytes.
pub fn path_size_bytes(path: &Path) -> u64 {
    let Ok(meta) = std::fs::metadata(path) else {
        return 0;
    };
    if meta.is_file() {
        return meta.len();
    }
    if !meta.is_dir() {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| path_size_bytes(&entry.path()))
        .fold(0u64, u64::saturating_add)
}

/// Computes storage usage across database, media cache, and logs paths.
pub fn compute_storage_usage(
    db_path: &Path,
    media_cache_dir: &Path,
    logs_dir: &Path,
) -> StorageUsageBreakdown {
    StorageUsageBreakdown {
        database_bytes: path_size_bytes(db_path),
        media_cache_bytes: path_size_bytes(media_cache_dir),
        logs_bytes: path_size_bytes(logs_dir),
    }
}

/// Removes all files and subdirectories inside `cache_dir` without removing `cache_dir` itself.
/// Returns the number of bytes reclaimed.
pub fn clear_cache_dir(cache_dir: &Path) -> u64 {
    let before = path_size_bytes(cache_dir);
    if let Ok(entries) = std::fs::read_dir(cache_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                #[allow(
                    clippy::let_underscore_must_use,
                    reason = "best-effort cache directory cleanup"
                )]
                let _ = std::fs::remove_dir_all(&p);
            } else {
                #[allow(
                    clippy::let_underscore_must_use,
                    reason = "best-effort cache file cleanup"
                )]
                let _ = std::fs::remove_file(&p);
            }
        }
    }
    before.saturating_sub(path_size_bytes(cache_dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_usage_and_clear_cache_dir() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("messages.db");
        let cache = dir.path().join("media_cache");
        let logs = dir.path().join("logs");
        let nested = cache.join("sub");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::create_dir_all(&logs).unwrap();

        std::fs::write(&db, vec![1u8; 100]).unwrap();
        std::fs::write(cache.join("a.bin"), vec![2u8; 250]).unwrap();
        std::fs::write(nested.join("b.bin"), vec![3u8; 150]).unwrap();
        std::fs::write(logs.join("app.log"), vec![4u8; 50]).unwrap();

        let usage = compute_storage_usage(&db, &cache, &logs);
        assert_eq!(usage.database_bytes, 100);
        assert_eq!(usage.media_cache_bytes, 400);
        assert_eq!(usage.logs_bytes, 50);
        assert_eq!(usage.total_bytes(), 550);

        let freed = clear_cache_dir(&cache);
        assert_eq!(freed, 400);
        assert_eq!(path_size_bytes(&cache), 0);
        assert!(cache.is_dir());
    }

    #[test]
    fn missing_paths_return_zero_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("does-not-exist");
        assert_eq!(path_size_bytes(&missing), 0);
        assert_eq!(clear_cache_dir(&missing), 0);
    }
}
