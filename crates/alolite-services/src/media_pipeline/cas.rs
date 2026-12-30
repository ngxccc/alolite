use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex as StdMutex;
use std::time::SystemTime;

use sha2::{Digest, Sha256};

use super::fs_helpers::{
    ensure_private_dir_tree, is_regular_non_symlink, is_valid_sha256_hex,
    read_private_regular_bytes, read_private_regular_string, remove_file_best_effort,
    write_atomic_if_absent, write_atomic_replace,
};
use crate::media_resources::{MediaError, DISK_BUDGET};

const MAX_REF_BYTES: u64 = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CasStoreOutcome {
    pub hash: String,
    pub path: PathBuf,
    pub written_blob: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CasFetchResult {
    pub bytes: Vec<u8>,
    pub hash: String,
    pub from_cache: bool,
    pub written_blob: bool,
}

/// Hash-based Content-Addressable Storage (CAS) disk cache.
///
/// Layout under `root`:
/// - `blobs/<2-hex-prefix>/<sha256>.blob`
/// - `urls/<sha256(url)>.ref` -> `<content_sha256>`
#[derive(Debug, Clone)]
struct CasLruEntry {
    path: PathBuf,
    size: u64,
    last_used: u64,
}

#[derive(Debug, Default)]
struct CasLruIndex {
    entries: HashMap<String, CasLruEntry>,
    total_bytes: u64,
    tick: u64,
}

impl CasLruIndex {
    fn next_tick(&mut self) -> u64 {
        self.tick = self.tick.saturating_add(1);
        self.tick
    }

    fn touch(&mut self, hash: &str) {
        let now = self.next_tick();
        if let Some(entry) = self.entries.get_mut(hash) {
            entry.last_used = now;
        }
    }

    fn insert(&mut self, hash: String, path: PathBuf, size: u64) {
        let now = self.next_tick();
        if let Some(prev) = self.entries.insert(
            hash,
            CasLruEntry {
                path,
                size,
                last_used: now,
            },
        ) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.size);
        }
        self.total_bytes = self.total_bytes.saturating_add(size);
    }

    fn remove(&mut self, hash: &str) {
        if let Some(prev) = self.entries.remove(hash) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.size);
        }
    }
}

pub struct CasDiskCache {
    root: PathBuf,
    budget_bytes: u64,
    index: StdMutex<Option<CasLruIndex>>,
}

impl CasDiskCache {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            budget_bytes: DISK_BUDGET,
            index: StdMutex::new(None),
        }
    }

    pub fn with_budget(root: impl Into<PathBuf>, budget_bytes: u64) -> Self {
        Self {
            root: root.into(),
            budget_bytes: budget_bytes.max(1),
            index: StdMutex::new(None),
        }
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    #[must_use]
    pub fn content_hash(bytes: &[u8]) -> String {
        alolite_common::hex_lower(&Sha256::digest(bytes))
    }

    #[must_use]
    pub fn blob_path(&self, content_hash: &str) -> PathBuf {
        if let Some(path) = self.try_blob_path(content_hash) {
            return path;
        }
        self.root.join("blobs").join("00").join("invalid.blob")
    }

    fn try_blob_path(&self, content_hash: &str) -> Option<PathBuf> {
        if !is_valid_sha256_hex(content_hash) {
            return None;
        }
        let prefix = content_hash.get(..2)?;
        Some(
            self.root
                .join("blobs")
                .join(prefix)
                .join(format!("{content_hash}.blob")),
        )
    }

    #[must_use]
    pub fn url_ref_path(&self, url: &str) -> PathBuf {
        let url_hash = Self::content_hash(url.as_bytes());
        self.root.join("urls").join(format!("{url_hash}.ref"))
    }

    pub fn get_by_url(&self, url: &str) -> Option<(String, Vec<u8>)> {
        self.get_by_url_bounded(url, usize::MAX)
    }

    pub fn get_by_url_bounded(&self, url: &str, max_bytes: usize) -> Option<(String, Vec<u8>)> {
        let ref_path = self.url_ref_path(url);
        let raw_hash = read_private_regular_string(&ref_path, MAX_REF_BYTES).ok()?;
        let hash = raw_hash.trim();
        let Some(blob_path) = self.try_blob_path(hash) else {
            remove_file_best_effort(&ref_path);
            return None;
        };
        let Ok(bytes) = read_private_regular_bytes(&blob_path, max_bytes as u64) else {
            remove_file_best_effort(&ref_path);
            return None;
        };
        if Self::content_hash(&bytes) != hash {
            remove_file_best_effort(&blob_path);
            remove_file_best_effort(&ref_path);
            self.remove_from_index_if_loaded(hash);
            return None;
        }
        self.touch_in_index_if_loaded(hash);
        Some((hash.to_owned(), bytes))
    }

    pub fn remove_by_url(&self, url: &str) {
        let ref_path = self.url_ref_path(url);
        remove_file_best_effort(&ref_path);
    }

    pub fn put_bytes(&self, bytes: &[u8]) -> Result<CasStoreOutcome, MediaError> {
        let hash = Self::content_hash(bytes);
        let blob_path = self.try_blob_path(&hash).ok_or(MediaError::Io)?;
        if is_regular_non_symlink(&blob_path) {
            self.touch_in_index_if_loaded(&hash);
            return Ok(CasStoreOutcome {
                hash,
                path: blob_path,
                written_blob: false,
            });
        }

        if let Some(parent) = blob_path.parent() {
            ensure_private_dir_tree(&self.root, parent)?;
        }

        let written_blob = write_atomic_if_absent(&blob_path, bytes)?;
        if written_blob {
            self.record_and_enforce_budget_best_effort(&hash, &blob_path, bytes.len() as u64);
        } else {
            self.touch_in_index_if_loaded(&hash);
        }
        Ok(CasStoreOutcome {
            hash,
            path: blob_path,
            written_blob,
        })
    }

    pub fn put_for_url(&self, url: &str, bytes: &[u8]) -> Result<CasStoreOutcome, MediaError> {
        let outcome = self.put_bytes(bytes)?;
        self.link_url_to_hash(url, &outcome.hash)?;
        Ok(outcome)
    }

    /// Associates a remote URL with an existing CAS content hash without rewriting the blob.
    pub fn link_url_to_hash(&self, url: &str, content_hash: &str) -> Result<(), MediaError> {
        if !is_valid_sha256_hex(content_hash) {
            return Err(MediaError::Io);
        }
        let ref_path = self.url_ref_path(url);
        if let Some(parent) = ref_path.parent() {
            ensure_private_dir_tree(&self.root, parent)?;
        }
        write_atomic_replace(&ref_path, content_hash.as_bytes())
    }

    pub fn clear(&self) {
        if self.root.exists() {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort CAS directory wipe"
            )]
            let _ = std::fs::remove_dir_all(&self.root);
        }
        let mut guard = self
            .index
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = None;
    }

    fn touch_in_index_if_loaded(&self, hash: &str) {
        let mut guard = self
            .index
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(idx) = guard.as_mut() {
            idx.touch(hash);
        }
    }

    fn remove_from_index_if_loaded(&self, hash: &str) {
        let mut guard = self
            .index
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(idx) = guard.as_mut() {
            idx.remove(hash);
        }
    }

    fn scan_disk_index(&self) -> CasLruIndex {
        let mut idx = CasLruIndex::default();
        let blobs_dir = self.root.join("blobs");
        let Ok(prefixes) = std::fs::read_dir(&blobs_dir) else {
            return idx;
        };
        let mut scanned: Vec<(String, PathBuf, u64, SystemTime)> = Vec::new();
        for prefix_entry in prefixes.flatten() {
            let prefix_path = prefix_entry.path();
            let Ok(files) = std::fs::read_dir(&prefix_path) else {
                continue;
            };
            for file_entry in files.flatten() {
                let path = file_entry.path();
                let Ok(meta) = std::fs::symlink_metadata(&path) else {
                    continue;
                };
                if meta.file_type().is_symlink() || !meta.is_file() {
                    continue;
                }
                let Some(hash) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                if !is_valid_sha256_hex(hash) {
                    continue;
                }
                let size = meta.len();
                let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                scanned.push((hash.to_owned(), path, size, modified));
            }
        }
        // Seed initial LRU recency order from on-disk mtime (oldest first -> lowest tick).
        scanned.sort_by_key(|entry| entry.3);
        for (hash, path, size, _) in scanned {
            idx.insert(hash, path, size);
        }
        idx
    }

    fn record_and_enforce_budget_best_effort(&self, hash: &str, blob_path: &Path, size: u64) {
        let evicted_hashes = {
            let mut guard = self
                .index
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let idx = guard.get_or_insert_with(|| self.scan_disk_index());
            idx.insert(hash.to_owned(), blob_path.to_path_buf(), size);

            if idx.total_bytes <= self.budget_bytes {
                return;
            }

            let mut candidates: Vec<(u64, String, PathBuf)> = idx
                .entries
                .iter()
                .filter(|(h, _)| h.as_str() != hash)
                .map(|(h, e)| (e.last_used, h.clone(), e.path.clone()))
                .collect();
            candidates.sort_by_key(|c| c.0);

            let mut evicted = Vec::new();
            for (_, cand_hash, cand_path) in candidates {
                if idx.total_bytes <= self.budget_bytes {
                    break;
                }
                match std::fs::remove_file(&cand_path) {
                    Ok(()) => {
                        idx.remove(&cand_hash);
                        evicted.push(cand_hash);
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                        idx.remove(&cand_hash);
                        evicted.push(cand_hash);
                    }
                    Err(_) => {}
                }
            }
            evicted
        };

        if !evicted_hashes.is_empty() {
            self.prune_dangling_refs(&evicted_hashes);
        }
    }

    fn prune_dangling_refs(&self, evicted_hashes: &[String]) {
        let urls_dir = self.root.join("urls");
        let Ok(refs) = std::fs::read_dir(&urls_dir) else {
            return;
        };
        for entry in refs.flatten() {
            let path = entry.path();
            let Ok(content) = read_private_regular_string(&path, MAX_REF_BYTES) else {
                continue;
            };
            let target = content.trim();
            if evicted_hashes.iter().any(|h| h == target) {
                remove_file_best_effort(&path);
            }
        }
    }
}
