//! Local storage usage breakdown and cache clearing helpers (Refs #334).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Byte-size breakdown of AloLite's local storage directories.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageUsageBreakdown {
    pub database_bytes: u64,
    pub media_cache_bytes: u64,
    pub rendered_cache_bytes: u64,
    pub logs_bytes: u64,
}

impl StorageUsageBreakdown {
    pub fn total_bytes(&self) -> u64 {
        self.database_bytes
            .saturating_add(self.media_cache_bytes)
            .saturating_add(self.rendered_cache_bytes)
            .saturating_add(self.logs_bytes)
    }
}

/// Computes the total size in bytes of a file or directory tree iteratively without following symlinks.
/// Missing, symlinked, or unreadable entries are treated as `0` bytes.
pub fn path_size_bytes(path: &Path) -> u64 {
    let Ok(root_meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if root_meta.file_type().is_symlink() {
        return 0;
    }
    if root_meta.is_file() {
        return root_meta.len();
    }
    if !root_meta.is_dir() {
        return 0;
    }

    let mut total = 0u64;
    let mut stack: Vec<PathBuf> = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                stack.push(entry.path());
            } else if ft.is_file() {
                if let Ok(meta) = entry.metadata() {
                    total = total.saturating_add(meta.len());
                }
            }
        }
    }
    total
}

fn sqlite_sidecar_path(db_path: &Path, suffix: &str) -> PathBuf {
    let mut os = OsString::from(db_path.as_os_str());
    os.push(suffix);
    PathBuf::from(os)
}

/// Computes the total size in bytes of a SQLite database file plus its `-wal` and `-shm` sidecars.
pub fn database_size_bytes(db_path: &Path) -> u64 {
    path_size_bytes(db_path)
        .saturating_add(path_size_bytes(&sqlite_sidecar_path(db_path, "-wal")))
        .saturating_add(path_size_bytes(&sqlite_sidecar_path(db_path, "-shm")))
}

/// Computes storage usage across database (including WAL/SHM sidecars), media cache, rendered cache, and logs.
pub fn compute_storage_usage(
    db_path: &Path,
    media_cache_dir: &Path,
    rendered_cache_dir: &Path,
    logs_dir: &Path,
) -> StorageUsageBreakdown {
    StorageUsageBreakdown {
        database_bytes: database_size_bytes(db_path),
        media_cache_bytes: path_size_bytes(media_cache_dir),
        rendered_cache_bytes: path_size_bytes(rendered_cache_dir),
        logs_bytes: path_size_bytes(logs_dir),
    }
}

/// Removes all files and subdirectories inside `cache_dir` without removing `cache_dir` itself.
/// Never follows symlinks (symlinked entries are unlinked directly rather than traversed).
/// Returns the number of bytes reclaimed.
pub fn clear_cache_dir(cache_dir: &Path) -> u64 {
    let Ok(root_meta) = std::fs::symlink_metadata(cache_dir) else {
        return 0;
    };
    if root_meta.file_type().is_symlink() || !root_meta.is_dir() {
        return 0;
    }

    let before = path_size_bytes(cache_dir);
    if let Ok(entries) = std::fs::read_dir(cache_dir) {
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            let p = entry.path();
            if ft.is_dir() && !ft.is_symlink() {
                #[allow(
                    clippy::let_underscore_must_use,
                    reason = "best-effort cache directory cleanup"
                )]
                let _ = std::fs::remove_dir_all(&p);
            } else {
                #[allow(
                    clippy::let_underscore_must_use,
                    reason = "best-effort cache file or symlink cleanup"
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
    fn compute_usage_includes_wal_shm_rendered_cache_and_clears_cache_dir() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("messages.db");
        let db_wal = dir.path().join("messages.db-wal");
        let db_shm = dir.path().join("messages.db-shm");
        let cache = dir.path().join("media_cache");
        let rendered = dir.path().join("rendered_cache");
        let logs = dir.path().join("logs");
        let nested = cache.join("sub");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::create_dir_all(&rendered).unwrap();
        std::fs::create_dir_all(&logs).unwrap();

        std::fs::write(&db, vec![1u8; 100]).unwrap();
        std::fs::write(&db_wal, vec![1u8; 40]).unwrap();
        std::fs::write(&db_shm, vec![1u8; 10]).unwrap();
        std::fs::write(cache.join("a.bin"), vec![2u8; 250]).unwrap();
        std::fs::write(nested.join("b.bin"), vec![3u8; 150]).unwrap();
        std::fs::write(rendered.join("thumb.webp"), vec![5u8; 75]).unwrap();
        std::fs::write(logs.join("app.log"), vec![4u8; 50]).unwrap();

        let usage = compute_storage_usage(&db, &cache, &rendered, &logs);
        assert_eq!(usage.database_bytes, 150);
        assert_eq!(usage.media_cache_bytes, 400);
        assert_eq!(usage.rendered_cache_bytes, 75);
        assert_eq!(usage.logs_bytes, 50);
        assert_eq!(usage.total_bytes(), 675);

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

    #[cfg(unix)]
    #[test]
    fn symlinks_are_not_followed_during_sizing_or_cleanup() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside");
        let cache = dir.path().join("cache");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::create_dir_all(&cache).unwrap();

        let secret = outside.join("keep.bin");
        std::fs::write(&secret, vec![9u8; 300]).unwrap();
        std::fs::write(cache.join("real.bin"), vec![1u8; 64]).unwrap();

        let link_outside = cache.join("link_outside");
        let link_loop = cache.join("link_loop");
        symlink(&outside, &link_outside).unwrap();
        symlink(&cache, &link_loop).unwrap();

        assert_eq!(path_size_bytes(&cache), 64);

        let freed = clear_cache_dir(&cache);
        assert_eq!(freed, 64);
        assert!(!link_outside.exists());
        assert!(!link_loop.exists());
        assert!(
            secret.is_file(),
            "symlink target outside cache must stay intact"
        );
    }
}
