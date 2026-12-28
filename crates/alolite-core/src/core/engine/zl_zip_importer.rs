//! SQLite and CAS media-cache ingestion for decrypted Zalo PC `.zl.zip` / `.zip` backups (`INV-4`, `INV-5`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use alolite_common::keyring_store::MasterKeyStore;
use alolite_protocol::sync::zl_zip::{
    classify_tar_entry_path, deduplicate_message_records, derive_zl_zip_key_iv,
    parse_zconversation_line, parse_zmessage_line, stream_tar_entries, Aes256CbcReader,
    ZlZipConversationRecord, ZlZipDumpFormat, ZlZipEntryKind, ZlZipError, ZlZipMediaKind,
    ZlZipMessageRecord, ZlZipVersion, MAX_DB_DUMP_BYTES, MAX_MEDIA_ENTRY_BYTES,
};
use alolite_services::media_pipeline::CasDiskCache;
use alolite_storage::models::{MessageStore, StoredMessage, StoredThread};

static TEMP_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone)]
pub struct ZlZipImportOptions {
    pub uid: String,
    pub dkey: String,
    pub media_cas_dir: PathBuf,
    /// Optional active group roster filter: when `Some`, group threads (`g*`) outside this set are skipped.
    pub allowed_group_ids: Option<HashSet<String>>,
    /// Override automatic `.zl.zip` (V2) vs `.zip` (V1) suffix detection.
    pub version_override: Option<ZlZipVersion>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZlZipImportReport {
    pub threads_imported: usize,
    pub messages_imported: usize,
    pub messages_skipped_existing: usize,
    pub media_restored: usize,
    pub media_linked: usize,
    pub sources_read: Vec<String>,
}

struct PrivateTempDir {
    path: PathBuf,
}

impl PrivateTempDir {
    fn new(uid: &str) -> Result<Self, ZlZipError> {
        let seq = TEMP_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let safe_uid: String = uid
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .take(32)
            .collect();
        let dir_name = format!(
            "alolite_zlzip_{}_{}_{}",
            if safe_uid.is_empty() {
                "acct"
            } else {
                &safe_uid
            },
            std::process::id(),
            seq
        );
        let path = std::env::temp_dir().join(dir_name);
        std::fs::create_dir_all(&path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))?;
        }
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for PrivateTempDir {
    fn drop(&mut self) {
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort temp directory cleanup on import completion or error"
        )]
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[derive(Debug, Clone)]
struct RestoredMediaEntry {
    hash: String,
    cas_path: PathBuf,
}

#[derive(Default)]
struct RestoredMediaIndex {
    entries: Vec<RestoredMediaEntry>,
    by_rel_path: HashMap<String, usize>,
    by_conv_and_name: HashMap<(String, String), usize>,
    by_conv_and_stem: HashMap<(String, String), usize>,
    by_name: HashMap<String, usize>,
}

impl RestoredMediaIndex {
    fn insert(
        &mut self,
        conv_id: Option<&str>,
        rel_path: &str,
        file_name: &str,
        _kind: ZlZipMediaKind,
        entry: RestoredMediaEntry,
    ) {
        let idx = self.entries.len();
        self.entries.push(entry);

        let rel_lower = rel_path.to_ascii_lowercase();
        self.by_rel_path.entry(rel_lower).or_insert(idx);

        let name_lower = file_name.to_ascii_lowercase();
        self.by_name.entry(name_lower.clone()).or_insert(idx);

        if let Some(cid) = conv_id {
            self.by_conv_and_name
                .entry((cid.to_string(), name_lower))
                .or_insert(idx);
            if let Some(stem) = Path::new(file_name)
                .file_stem()
                .and_then(|s| s.to_str())
                .filter(|s| !s.is_empty())
            {
                self.by_conv_and_stem
                    .entry((cid.to_string(), stem.to_ascii_lowercase()))
                    .or_insert(idx);
            }
        }
    }

    fn resolve(&self, thread_id: &str, rec: &ZlZipMessageRecord) -> Option<&RestoredMediaEntry> {
        if let Some(ref lp) = rec.local_path {
            let norm = lp.replace('\\', "/").to_ascii_lowercase();
            if let Some((_, suffix)) = norm.split_once("zalodownloads/") {
                if let Some(&idx) = self.by_rel_path.get(suffix) {
                    return self.entries.get(idx);
                }
            }
        }

        for hint in &rec.media_file_hints {
            let key = (thread_id.to_string(), hint.to_ascii_lowercase());
            if let Some(&idx) = self.by_conv_and_name.get(&key) {
                return self.entries.get(idx);
            }
        }

        if let Some(&idx) = self
            .by_conv_and_stem
            .get(&(thread_id.to_string(), rec.msg_id.to_ascii_lowercase()))
        {
            return self.entries.get(idx);
        }
        if let Some(ref cid) = rec.cli_msg_id {
            if let Some(&idx) = self
                .by_conv_and_stem
                .get(&(thread_id.to_string(), cid.to_ascii_lowercase()))
            {
                return self.entries.get(idx);
            }
        }

        for hint in &rec.media_file_hints {
            if let Some(&idx) = self.by_name.get(&hint.to_ascii_lowercase()) {
                return self.entries.get(idx);
            }
        }

        None
    }
}

#[derive(Default)]
struct StagedDumps {
    msg_zb: Option<(PathBuf, u64)>,
    msg_zdb: Option<(PathBuf, u64)>,
    conv_zb: Option<(PathBuf, u64)>,
    conv_zdb: Option<(PathBuf, u64)>,
}

impl StagedDumps {
    fn select_format(&self) -> Option<ZlZipDumpFormat> {
        // Spec probe order: prefer V0 `.zb` when non-empty; otherwise fall back to V4 `.zdb`.
        let zb_total = self.msg_zb.as_ref().map_or(0, |(_, s)| *s)
            + self.conv_zb.as_ref().map_or(0, |(_, s)| *s);
        if zb_total > 0 {
            return Some(ZlZipDumpFormat::V0Zb);
        }
        let zdb_total = self.msg_zdb.as_ref().map_or(0, |(_, s)| *s)
            + self.conv_zdb.as_ref().map_or(0, |(_, s)| *s);
        if zdb_total > 0 {
            return Some(ZlZipDumpFormat::V4Zdb);
        }
        None
    }
}

/// Imports a Zalo PC `.zl.zip` / `.zip` backup archive into the account's SQLite store and CAS cache.
pub fn import_zl_zip_backup(
    archive_path: &Path,
    dst_db_path: &Path,
    opts: &ZlZipImportOptions,
) -> Result<ZlZipImportReport, ZlZipError> {
    import_zl_zip_backup_with_keyring(archive_path, dst_db_path, &MasterKeyStore::default(), opts)
}

/// Imports a Zalo PC `.zl.zip` / `.zip` backup archive using an explicit `MasterKeyStore`.
pub fn import_zl_zip_backup_with_keyring(
    archive_path: &Path,
    dst_db_path: &Path,
    key_store: &MasterKeyStore,
    opts: &ZlZipImportOptions,
) -> Result<ZlZipImportReport, ZlZipError> {
    if opts.uid.trim().is_empty() || opts.dkey.is_empty() {
        return Err(ZlZipError::InvalidPassphrase);
    }

    let version = opts
        .version_override
        .unwrap_or_else(|| ZlZipVersion::from_path(archive_path));
    let cipher_params = derive_zl_zip_key_iv(&opts.dkey, version)?;

    let file = File::open(archive_path)?;
    let buf_reader = BufReader::with_capacity(64 * 1024, file);
    let dec_reader = Aes256CbcReader::new(buf_reader, &cipher_params)?;

    let temp_dir = PrivateTempDir::new(&opts.uid)?;
    let cas = CasDiskCache::new(&opts.media_cas_dir);

    let (staged, media_index, media_restored) =
        stage_zl_zip_archive(dec_reader, temp_dir.path(), &cas, opts)?;

    let Some(dump_format) = staged.select_format() else {
        return Ok(ZlZipImportReport {
            threads_imported: 0,
            messages_imported: 0,
            messages_skipped_existing: 0,
            media_restored,
            media_linked: 0,
            sources_read: vec![archive_label(archive_path)],
        });
    };

    let conv_path = match dump_format {
        ZlZipDumpFormat::V0Zb => staged.conv_zb.as_ref().map(|(p, _)| p.as_path()),
        ZlZipDumpFormat::V4Zdb => staged.conv_zdb.as_ref().map(|(p, _)| p.as_path()),
    };
    let msg_path = match dump_format {
        ZlZipDumpFormat::V0Zb => staged.msg_zb.as_ref().map(|(p, _)| p.as_path()),
        ZlZipDumpFormat::V4Zdb => staged.msg_zdb.as_ref().map(|(p, _)| p.as_path()),
    };

    let mut conversations: HashMap<String, ZlZipConversationRecord> = HashMap::new();
    if let Some(path) = conv_path {
        let reader = BufReader::new(File::open(path)?);
        for line in reader.lines() {
            let line = line?;
            if let Some(conv) = parse_zconversation_line(&line) {
                if is_group_allowed(
                    &conv.user_id,
                    conv.is_group,
                    opts.allowed_group_ids.as_ref(),
                ) {
                    conversations.insert(conv.user_id.clone(), conv);
                }
            }
        }
    }

    let mut raw_messages = Vec::new();
    if let Some(path) = msg_path {
        let reader = BufReader::new(File::open(path)?);
        for line in reader.lines() {
            let line = line?;
            if let Some(rec) = parse_zmessage_line(&line, dump_format, &opts.dkey) {
                raw_messages.push(rec);
            }
        }
    }
    let deduped = deduplicate_message_records(raw_messages);

    let (grouped, media_linked) =
        group_zl_zip_messages(deduped, &conversations, &media_index, &cas, opts);

    let mut dst = MessageStore::open_with_keyring(dst_db_path, key_store)
        .map_err(|err| ZlZipError::DatabaseImport(err.to_string()))?;

    let existing_names: HashMap<String, String> = dst
        .all_threads()
        .unwrap_or_default()
        .into_iter()
        .map(|t| (t.thread_id, t.name))
        .collect();

    let (threads_imported, messages_imported, messages_skipped_existing) = dst
        .with_immediate_tx(|store| {
            let mut thread_ids: HashSet<String> = conversations.keys().cloned().collect();
            thread_ids.extend(grouped.keys().cloned());

            let mut t_count = 0usize;
            let mut m_inserted = 0usize;
            let mut m_skipped = 0usize;

            for tid in thread_ids {
                let conv = conversations.get(&tid);
                let msgs = grouped.get(&tid);
                let last_ts = msgs
                    .and_then(|list| list.iter().map(|m| m.ts).max())
                    .unwrap_or(0);
                let is_group = tid.starts_with('g') || conv.is_some_and(|c| c.is_group);
                let name = existing_names
                    .get(&tid)
                    .filter(|n| !n.is_empty() && !n.starts_with("Người dùng "))
                    .cloned()
                    .or_else(|| conv.and_then(|c| c.display_name.clone()))
                    .unwrap_or_else(|| format!("Người dùng {tid}"));

                store.upsert_thread(&StoredThread {
                    thread_id: tid.clone(),
                    name,
                    is_group,
                    last_ts,
                })?;
                t_count += 1;

                if let Some(list) = msgs {
                    for sm in list {
                        if store.insert_message_if_absent(sm)? {
                            m_inserted += 1;
                        } else {
                            m_skipped += 1;
                        }
                    }
                }
            }
            Ok((t_count, m_inserted, m_skipped))
        })
        .map_err(|err| ZlZipError::DatabaseImport(err.to_string()))?;

    Ok(ZlZipImportReport {
        threads_imported,
        messages_imported,
        messages_skipped_existing,
        media_restored,
        media_linked,
        sources_read: vec![archive_label(archive_path)],
    })
}

fn stage_zl_zip_archive<R: Read>(
    dec_reader: R,
    temp_dir: &Path,
    cas: &CasDiskCache,
    opts: &ZlZipImportOptions,
) -> Result<(StagedDumps, RestoredMediaIndex, usize), ZlZipError> {
    let mut staged = StagedDumps::default();
    let mut media_index = RestoredMediaIndex::default();
    let mut media_restored: usize = 0;
    let mut seen_matching_uid = false;
    let mut first_other_uid: Option<String> = None;

    stream_tar_entries(dec_reader, |hdr, entry_reader| {
        let Some(kind) = classify_tar_entry_path(&hdr.path) else {
            return Ok(());
        };
        let entry_uid = match &kind {
            ZlZipEntryKind::MessageDump { uid, .. }
            | ZlZipEntryKind::ConversationDump { uid, .. }
            | ZlZipEntryKind::MediaV2 { uid, .. }
            | ZlZipEntryKind::MediaV1 { uid, .. }
            | ZlZipEntryKind::Other { uid, .. } => uid.as_str(),
        };

        if entry_uid == opts.uid {
            seen_matching_uid = true;
        } else {
            if first_other_uid.is_none() && !entry_uid.is_empty() {
                first_other_uid = Some(entry_uid.to_string());
            }
            return Ok(());
        }

        match kind {
            ZlZipEntryKind::MessageDump { format, .. } => {
                let name = match format {
                    ZlZipDumpFormat::V0Zb => "zmessage.zb",
                    ZlZipDumpFormat::V4Zdb => "zmessage.zdb",
                };
                let (path, size) =
                    stage_bounded_file(temp_dir, name, entry_reader, MAX_DB_DUMP_BYTES)?;
                match format {
                    ZlZipDumpFormat::V0Zb => staged.msg_zb = Some((path, size)),
                    ZlZipDumpFormat::V4Zdb => staged.msg_zdb = Some((path, size)),
                }
            }
            ZlZipEntryKind::ConversationDump { format, .. } => {
                let name = match format {
                    ZlZipDumpFormat::V0Zb => "zconversation.zb",
                    ZlZipDumpFormat::V4Zdb => "zconversation.zdb",
                };
                let (path, size) =
                    stage_bounded_file(temp_dir, name, entry_reader, MAX_DB_DUMP_BYTES)?;
                match format {
                    ZlZipDumpFormat::V0Zb => staged.conv_zb = Some((path, size)),
                    ZlZipDumpFormat::V4Zdb => staged.conv_zdb = Some((path, size)),
                }
            }
            ZlZipEntryKind::MediaV2 {
                conv_id,
                kind,
                rel_path,
                file_name,
                ..
            } => {
                if let Some(bytes) = read_media_bounded(entry_reader, hdr.size)? {
                    if let Ok(outcome) = cas.put_bytes(&bytes) {
                        media_restored += 1;
                        media_index.insert(
                            Some(&conv_id),
                            &rel_path,
                            &file_name,
                            kind,
                            RestoredMediaEntry {
                                hash: outcome.hash,
                                cas_path: outcome.path,
                            },
                        );
                    }
                }
            }
            ZlZipEntryKind::MediaV1 {
                kind,
                rel_path,
                file_name,
                ..
            } => {
                if let Some(bytes) = read_media_bounded(entry_reader, hdr.size)? {
                    if let Ok(outcome) = cas.put_bytes(&bytes) {
                        media_restored += 1;
                        media_index.insert(
                            None,
                            &rel_path,
                            &file_name,
                            kind,
                            RestoredMediaEntry {
                                hash: outcome.hash,
                                cas_path: outcome.path,
                            },
                        );
                    }
                }
            }
            ZlZipEntryKind::Other { .. } => {}
        }

        Ok(())
    })?;

    if !seen_matching_uid {
        return Err(ZlZipError::WrongUserId {
            expected: opts.uid.clone(),
            found: first_other_uid,
        });
    }
    Ok((staged, media_index, media_restored))
}

fn group_zl_zip_messages(
    deduped: Vec<ZlZipMessageRecord>,
    conversations: &HashMap<String, ZlZipConversationRecord>,
    media_index: &RestoredMediaIndex,
    cas: &CasDiskCache,
    opts: &ZlZipImportOptions,
) -> (BTreeMap<String, Vec<StoredMessage>>, usize) {
    let mut grouped: BTreeMap<String, Vec<StoredMessage>> = BTreeMap::new();
    let mut media_linked: usize = 0;

    for mut rec in deduped {
        let is_outgoing =
            rec.from_uid == "0" || rec.from_uid.is_empty() || rec.from_uid == opts.uid;
        let thread_id = if !rec.to_uid.is_empty() && rec.to_uid != opts.uid && rec.to_uid != "0" {
            rec.to_uid.clone()
        } else {
            rec.from_uid.clone()
        };
        if thread_id.is_empty() || thread_id == "0" {
            continue;
        }
        let is_group =
            thread_id.starts_with('g') || conversations.get(&thread_id).is_some_and(|c| c.is_group);
        if !is_group_allowed(&thread_id, is_group, opts.allowed_group_ids.as_ref()) {
            continue;
        }

        if let Some(media) = media_index.resolve(&thread_id, &rec) {
            for remote_url in &rec.remote_urls {
                if let Err(err) = cas.link_url_to_hash(remote_url, &media.hash) {
                    alolite_common::logger::log_tag(
                        "storage::importer",
                        alolite_common::logger::LogLevel::Warn,
                        &format!("failed to link CAS URL ref during .zl.zip import: {err:?}"),
                    );
                }
            }
            let local_uri = format!("local://{}", media.cas_path.display());
            rec.meta
                .insert("link_url".into(), Value::String(local_uri.clone()));
            if rec.msg_type == "chat.photo" {
                rec.meta
                    .insert("link_thumb".into(), Value::String(local_uri));
            }
            rec.meta
                .insert("cas_hash".into(), Value::String(media.hash.clone()));
            rec.meta.insert(
                "local_path".into(),
                Value::String(media.cas_path.to_string_lossy().into_owned()),
            );
            media_linked += 1;
        }

        let thread_label = conversations
            .get(&thread_id)
            .and_then(|c| c.display_name.clone())
            .unwrap_or_else(|| format!("Người dùng {thread_id}"));
        let sender_name = if !rec.sender_name.is_empty() {
            rec.sender_name
        } else if is_outgoing {
            "Tôi".to_string()
        } else {
            thread_label
        };

        let raw_json = if rec.meta.is_empty() {
            String::new()
        } else {
            Value::Object(rec.meta).to_string()
        };

        grouped
            .entry(thread_id.clone())
            .or_default()
            .push(StoredMessage {
                msg_id: rec.msg_id,
                thread_id,
                sender_id: if is_outgoing {
                    "0".into()
                } else {
                    rec.from_uid
                },
                sender_name,
                text: rec.text,
                msg_type: rec.msg_type,
                ts: rec.ts_ms,
                is_outgoing,
                raw_json,
                is_recalled: false,
            });
    }
    (grouped, media_linked)
}

fn is_group_allowed(thread_id: &str, is_group: bool, allowed: Option<&HashSet<String>>) -> bool {
    if !is_group && !thread_id.starts_with('g') {
        return true;
    }
    let Some(set) = allowed else {
        return true;
    };
    let bare = thread_id.trim_start_matches('g');
    set.contains(thread_id) || set.contains(bare)
}

fn archive_label(path: &Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("backup.zl.zip")
        .to_string()
}

fn stage_bounded_file<R: Read>(
    temp_dir: &Path,
    file_name: &str,
    reader: &mut R,
    max_bytes: u64,
) -> Result<(PathBuf, u64), ZlZipError> {
    let dest = temp_dir.join(file_name);
    let mut out = File::create(&dest)?;
    let mut total: u64 = 0;
    let mut buf = [0u8; 16 * 1024];
    loop {
        let n = reader.read(&mut buf).map_err(map_stream_io_err)?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        if total > max_bytes {
            return Err(ZlZipError::InvalidArchive(format!(
                "database dump {file_name} exceeds size limit ({max_bytes} bytes)"
            )));
        }
        out.write_all(&buf[..n])?;
    }
    out.flush()?;
    Ok((dest, total))
}

fn read_media_bounded<R: Read>(
    reader: &mut R,
    declared_size: u64,
) -> Result<Option<Vec<u8>>, ZlZipError> {
    if declared_size == 0 || declared_size > MAX_MEDIA_ENTRY_BYTES {
        return Ok(None);
    }
    let mut bytes = Vec::with_capacity((declared_size as usize).min(256 * 1024));
    let mut buf = [0u8; 16 * 1024];
    loop {
        let n = reader.read(&mut buf).map_err(map_stream_io_err)?;
        if n == 0 {
            break;
        }
        if (bytes.len() + n) as u64 > MAX_MEDIA_ENTRY_BYTES {
            return Ok(None);
        }
        bytes.extend_from_slice(&buf[..n]);
    }
    Ok(Some(bytes))
}

fn map_stream_io_err(err: io::Error) -> ZlZipError {
    if err.kind() == io::ErrorKind::InvalidData {
        ZlZipError::DecryptionFailed
    } else {
        ZlZipError::from(err)
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use aes::Aes256;
    use alolite_common::keyring_store::InMemoryKeyringBackend;
    use alolite_protocol::auth::login::LoginConfigWireData;
    use cbc::cipher::{block_padding::Pkcs7, BlockModeEncrypt, KeyIvInit};

    const TAR_BLOCK_SIZE: usize = 512;
    const AES_BLOCK_SIZE: usize = 16;

    fn tar_padding(size: u64) -> u64 {
        (TAR_BLOCK_SIZE as u64 - (size % TAR_BLOCK_SIZE as u64)) % TAR_BLOCK_SIZE as u64
    }

    fn make_tar_header(name: &str, size: u64, typeflag: u8) -> [u8; TAR_BLOCK_SIZE] {
        let mut h = [0u8; TAR_BLOCK_SIZE];
        let name_bytes = name.as_bytes();
        let copy_len = name_bytes.len().min(100);
        h[..copy_len].copy_from_slice(&name_bytes[..copy_len]);
        h[100..107].copy_from_slice(b"0000644");
        h[108..115].copy_from_slice(b"0000000");
        h[116..123].copy_from_slice(b"0000000");
        let size_oct = format!("{size:011o}");
        h[124..135].copy_from_slice(size_oct.as_bytes());
        h[136..147].copy_from_slice(b"00000000000");
        h[148..156].copy_from_slice(b"        ");
        h[156] = typeflag;
        h[257..263].copy_from_slice(b"ustar\0");
        h[263..265].copy_from_slice(b"00");
        let chksum: u64 = h.iter().map(|&b| u64::from(b)).sum();
        let chk_str = format!("{chksum:06o}\0 ");
        h[148..156].copy_from_slice(chk_str.as_bytes());
        h
    }

    fn build_tar_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        for &(path, data) in entries {
            if path.len() > 100 {
                let body = format!("path={path}\n");
                let mut rec = format!("{} {body}", body.len() + 3);
                loop {
                    let expected = format!("{} {body}", rec.len());
                    if expected.len() == rec.len() {
                        rec = expected;
                        break;
                    }
                    rec = expected;
                }
                let pax_hdr = make_tar_header("PaxHeaders/entry", rec.len() as u64, b'x');
                out.extend_from_slice(&pax_hdr);
                out.extend_from_slice(rec.as_bytes());
                let pad = tar_padding(rec.len() as u64) as usize;
                out.resize(out.len() + pad, 0);
            }
            let short_name: String = path.chars().take(99).collect();
            let hdr = make_tar_header(&short_name, data.len() as u64, b'0');
            out.extend_from_slice(&hdr);
            out.extend_from_slice(data);
            let pad = tar_padding(data.len() as u64) as usize;
            out.resize(out.len() + pad, 0);
        }
        out.resize(out.len() + TAR_BLOCK_SIZE * 2, 0);
        out
    }

    fn encrypt_zl_zip_tar(tar_bytes: &[u8], dkey: &str, version: ZlZipVersion) -> Vec<u8> {
        let params = derive_zl_zip_key_iv(dkey, version).unwrap();
        let mut buf = vec![0u8; tar_bytes.len() + AES_BLOCK_SIZE];
        buf[..tar_bytes.len()].copy_from_slice(tar_bytes);
        let enc = cbc::Encryptor::<Aes256>::new_from_slices(&params.key, &params.iv).unwrap();
        let ct = enc
            .encrypt_padded::<Pkcs7>(&mut buf, tar_bytes.len())
            .unwrap();
        ct.to_vec()
    }
    use alolite_protocol::sync::zl_zip::{derive_from_login_config, xor_decode_zb_message};
    use alolite_protocol::wire::WireData;
    use alolite_storage::models::stored_message_to_chat_message;

    fn make_synthetic_v2_archive(
        dir: &Path,
        uid: &str,
        dkey: &str,
        photo_bytes: &[u8],
        doc_bytes: &[u8],
    ) -> PathBuf {
        let conv_ndjson = [
            serde_json::json!({
                "userId": "200002",
                "displayName": "Alice Nguyen",
                "firstSmsLocalId": "1",
                "lastSmsLocalId": "3",
                "respondedByMe": true,
                "numMsg": 3
            })
            .to_string(),
            serde_json::json!({
                "userId": "g90001",
                "displayName": "Engineering Team",
                "isGroup": true,
                "numMsg": 1
            })
            .to_string(),
        ]
        .join("\n");

        let msg_ndjson = [
            serde_json::json!({
                "msgId": "m_text_1",
                "cliMsgId": "cli_1",
                "fromUid": "200002",
                "toUid": "200002",
                "dName": "Alice Nguyen",
                "msgType": "MSG_TEXT",
                "sendDttm": 1_700_000_001_000i64,
                "actionId": "strip_me",
                "zglobalMsgId": "strip_me_too",
                "message": "Chào từ bản sao lưu V2"
            })
            .to_string(),
            // Duplicate msgId in same batch should be deduplicated cleanly.
            serde_json::json!({
                "msgId": "m_text_1",
                "fromUid": "200002",
                "toUid": "200002",
                "msgType": "MSG_TEXT",
                "sendDttm": 1_700_000_001_000i64,
                "message": "Duplicate should be ignored"
            })
            .to_string(),
            serde_json::json!({
                "msgId": "m_photo_2",
                "cliMsgId": "cli_2",
                "fromUid": "200002",
                "toUid": "200002",
                "dName": "Alice Nguyen",
                "msgType": "MSG_PHOTO",
                "sendDttm": 1_700_000_002_000i64,
                "localPath": "C:\\Users\\demo\\ZaloDownloads\\resource\\200002\\picture\\sunset.jpg",
                "message": serde_json::json!({
                    "oriUrl": "https://cdn.example.test/sunset.jpg",
                    "thumbUrl": "https://cdn.example.test/sunset_thumb.jpg",
                    "title": "sunset.jpg"
                }).to_string()
            })
            .to_string(),
            serde_json::json!({
                "msgId": "m_file_3",
                "fromUid": "0",
                "toUid": "g90001",
                "msgType": "MSG_FILE",
                "sendDttm": 1_700_000_003_000i64,
                "staredDttm": 1_700_000_009_000i64,
                "message": serde_json::json!({
                    "href": "https://files.example.test/design.pdf",
                    "title": "design.pdf"
                }).to_string()
            })
            .to_string(),
        ]
        .join("\n");

        let msg_entry = format!("{uid}/ZaloDownloads/database/{uid}_zmessage.zdb");
        let conv_entry = format!("{uid}/ZaloDownloads/database/{uid}_zconversation.zdb");
        let photo_entry = format!("{uid}/ZaloDownloads/resource/200002/picture/sunset.jpg");
        let doc_entry = format!("{uid}/ZaloDownloads/resource/g90001/file/design.pdf");

        let tar = build_tar_bytes(&[
            (&conv_entry, conv_ndjson.as_bytes()),
            (&msg_entry, msg_ndjson.as_bytes()),
            (&photo_entry, photo_bytes),
            (&doc_entry, doc_bytes),
        ]);
        let encrypted = encrypt_zl_zip_tar(&tar, dkey, ZlZipVersion::V2);
        let archive_path = dir.join("backup_zalo_05_12_2026.zl.zip");
        std::fs::write(&archive_path, encrypted).unwrap();
        archive_path
    }

    #[test]
    fn import_v2_zl_zip_restores_messages_idempotently_and_links_cas_media() {
        let dir = tempfile::tempdir().unwrap();
        let login_cfg = LoginConfigWireData::from_value(&serde_json::json!({
            "uid": "100001",
            "dkey": "dkey_distinct_123456"
        }));
        let (uid, _params) = derive_from_login_config(&login_cfg, ZlZipVersion::V2).unwrap();
        let dkey = login_cfg.raw_dkey();
        assert_eq!(uid, "100001");
        assert_eq!(dkey, "dkey_distinct_123456");

        let photo_bytes = b"\xff\xd8\xff\xe0synthetic-jpeg-bytes";
        let doc_bytes = b"%PDF-1.7 synthetic pdf payload";
        let archive = make_synthetic_v2_archive(dir.path(), &uid, &dkey, photo_bytes, doc_bytes);

        let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
        let db_path = dir.path().join("history.db");
        let cas_dir = dir.path().join("media_cas");

        // Pre-seed one existing local message with same msgId to verify `replace = false` (INV-4).
        {
            let mut store = MessageStore::open_with_keyring(&db_path, &key_store).unwrap();
            store
                .upsert_thread(&StoredThread {
                    thread_id: "200002".into(),
                    name: "Alice Existing".into(),
                    is_group: false,
                    last_ts: 1_700_000_001_000,
                })
                .unwrap();
            store
                .upsert_message(&StoredMessage {
                    msg_id: "m_text_1".into(),
                    thread_id: "200002".into(),
                    sender_id: "200002".into(),
                    sender_name: "Alice Existing".into(),
                    text: "Existing local copy".into(),
                    msg_type: "chat.text".into(),
                    ts: 1_700_000_001_000,
                    is_outgoing: false,
                    raw_json: String::new(),
                    is_recalled: false,
                })
                .unwrap();
        }

        let opts = ZlZipImportOptions {
            uid: uid.clone(),
            dkey: dkey.clone(),
            media_cas_dir: cas_dir.clone(),
            allowed_group_ids: None,
            version_override: None,
        };

        let first =
            import_zl_zip_backup_with_keyring(&archive, &db_path, &key_store, &opts).unwrap();
        assert_eq!(first.threads_imported, 2);
        assert_eq!(first.messages_imported, 2);
        assert_eq!(first.messages_skipped_existing, 1);
        assert_eq!(first.media_restored, 2);
        assert_eq!(first.media_linked, 2);

        // Second import must be fully idempotent (INV-4).
        let second =
            import_zl_zip_backup_with_keyring(&archive, &db_path, &key_store, &opts).unwrap();
        assert_eq!(second.messages_imported, 0);
        assert_eq!(second.messages_skipped_existing, 3);

        // Verify SQLite contents and CAS media links.
        let store = MessageStore::open_with_keyring(&db_path, &key_store).unwrap();
        let dm_msgs = store.messages_for("200002", 10).unwrap();
        assert_eq!(dm_msgs.len(), 2);
        // Existing local copy was preserved verbatim (`replace = false`).
        assert_eq!(dm_msgs[0].msg_id, "m_text_1");
        assert_eq!(dm_msgs[0].text, "Existing local copy");

        let photo_chat = stored_message_to_chat_message(dm_msgs[1].clone());
        let cas = CasDiskCache::new(&cas_dir);
        let expected_photo_hash = CasDiskCache::content_hash(photo_bytes);
        let expected_photo_uri =
            format!("local://{}", cas.blob_path(&expected_photo_hash).display());
        assert_eq!(
            photo_chat.link_url.as_deref(),
            Some(expected_photo_uri.as_str())
        );
        assert_eq!(
            photo_chat.link_thumb.as_deref(),
            Some(expected_photo_uri.as_str())
        );
        // Remote URL is also bound in CAS for offline lookup.
        let (cached_hash, cached_bytes) = cas
            .get_by_url("https://cdn.example.test/sunset.jpg")
            .unwrap();
        assert_eq!(cached_hash, expected_photo_hash);
        assert_eq!(cached_bytes, photo_bytes);

        let group_msgs = store.messages_for("g90001", 10).unwrap();
        assert_eq!(group_msgs.len(), 1);
        let doc_chat = stored_message_to_chat_message(group_msgs[0].clone());
        assert!(doc_chat.is_starred);
        let expected_doc_hash = CasDiskCache::content_hash(doc_bytes);
        let expected_doc_uri = format!("local://{}", cas.blob_path(&expected_doc_hash).display());
        assert_eq!(
            doc_chat.link_url.as_deref(),
            Some(expected_doc_uri.as_str())
        );
    }

    #[test]
    fn import_v1_zip_with_zb_xor_and_v1_media_layout_succeeds() {
        let dir = tempfile::tempdir().unwrap();
        let uid = "555001";
        let dkey = "legacy_key_555001";
        let img_bytes = b"PNG-synthetic-v1-media";

        let raw_payload = serde_json::json!({
            "oriUrl": "https://cdn.example.test/legacy_pic.png",
            "title": "legacy_pic.png"
        })
        .to_string();
        let obf_payload = xor_decode_zb_message(&raw_payload, dkey);

        let msg_zb = serde_json::json!({
            "msgId": "v1_m1",
            "fromUid": "777001",
            "toUid": "777001",
            "dName": "Bob",
            "msgType": 2,
            "sendDttm": 1_650_000_000i64,
            "message": obf_payload
        })
        .to_string();

        let tar = build_tar_bytes(&[
            (
                "555001/ZaloDownloads/database/555001_zmessage.zb",
                msg_zb.as_bytes(),
            ),
            ("555001/ZaloDownloads/picture/legacy_pic.png", img_bytes),
        ]);
        let encrypted = encrypt_zl_zip_tar(&tar, dkey, ZlZipVersion::V1);
        let archive = dir.path().join("backup_zalo_01_01_2024.zip");
        std::fs::write(&archive, encrypted).unwrap();

        let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
        let db_path = dir.path().join("history_v1.db");
        let cas_dir = dir.path().join("media_cas_v1");

        let opts = ZlZipImportOptions {
            uid: uid.into(),
            dkey: dkey.into(),
            media_cas_dir: cas_dir.clone(),
            allowed_group_ids: None,
            version_override: None,
        };
        let rep = import_zl_zip_backup_with_keyring(&archive, &db_path, &key_store, &opts).unwrap();
        assert_eq!(rep.messages_imported, 1);
        assert_eq!(rep.media_restored, 1);
        assert_eq!(rep.media_linked, 1);

        let store = MessageStore::open_with_keyring(&db_path, &key_store).unwrap();
        let msgs = store.messages_for("777001", 10).unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].text, "legacy_pic.png");
    }

    #[test]
    fn import_rejects_wrong_account_uid_with_error_9() {
        let dir = tempfile::tempdir().unwrap();
        let dkey = "shared_dkey_123456";
        let archive = make_synthetic_v2_archive(dir.path(), "100001", dkey, b"img", b"doc");

        let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
        let db_path = dir.path().join("history_wrong_uid.db");
        let opts = ZlZipImportOptions {
            uid: "999999".into(),
            dkey: dkey.into(),
            media_cas_dir: dir.path().join("cas"),
            allowed_group_ids: None,
            version_override: None,
        };

        let err =
            import_zl_zip_backup_with_keyring(&archive, &db_path, &key_store, &opts).unwrap_err();
        assert_eq!(err.error_no(), 9);
    }

    #[test]
    fn import_respects_allowed_group_scope_filter() {
        let dir = tempfile::tempdir().unwrap();
        let uid = "100001";
        let dkey = "dkey_group_scope_1234";
        let archive = make_synthetic_v2_archive(dir.path(), uid, dkey, b"img", b"doc");

        let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
        let db_path = dir.path().join("history_scope.db");
        let opts = ZlZipImportOptions {
            uid: uid.into(),
            dkey: dkey.into(),
            media_cas_dir: dir.path().join("cas"),
            allowed_group_ids: Some(HashSet::new()),
            version_override: None,
        };

        let rep = import_zl_zip_backup_with_keyring(&archive, &db_path, &key_store, &opts).unwrap();
        assert_eq!(rep.threads_imported, 1);
        assert_eq!(rep.messages_imported, 2);

        let store = MessageStore::open_with_keyring(&db_path, &key_store).unwrap();
        assert!(store.messages_for("g90001", 10).unwrap().is_empty());
        assert_eq!(store.messages_for("200002", 10).unwrap().len(), 2);
    }

    #[tokio::test]
    async fn core_engine_import_history_from_path_handles_zl_zip_end_to_end() {
        let dir = tempfile::tempdir().unwrap();
        let uid = "100001";
        let dkey = "engine_dkey_123456789";
        let photo_bytes = b"\xff\xd8\xff\xe0engine-photo";
        let doc_bytes = b"%PDF-1.7 engine-doc";
        let archive = make_synthetic_v2_archive(dir.path(), uid, dkey, photo_bytes, doc_bytes);

        let paths = alolite_common::data_dir::AppPaths::new(dir.path().join("app_data"));
        let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
        let mut session =
            alolite_protocol::session::Session::new(paths.clone(), false, false).unwrap();
        let cfg = LoginConfigWireData::from_value(&serde_json::json!({
            "uid": uid,
            "dkey": dkey,
            "zpw_enk": "dGVzdF9lbmtfMzJfYnl0ZXNfbG9uZ19hZXNfa2V5IQ==",
            "zpw_sek": "sek_engine_zlzip",
            "display_name": "Engine Tester"
        }));
        alolite_protocol::auth::login::apply_login_config(&mut session, &cfg);
        assert_eq!(session.backup_dkey(), Some(dkey));

        let engine = crate::core::engine::CoreEngine::builder(session)
            .key_store(key_store)
            .build();

        let summary = engine.import_history_from_path(archive).await.unwrap();
        assert_eq!(summary.threads_imported, 2);
        assert_eq!(summary.messages_imported, 3);

        let cas = CasDiskCache::new(paths.media_cas_dir());
        let expected_hash = CasDiskCache::content_hash(photo_bytes);
        assert!(cas.blob_path(&expected_hash).is_file());
    }
}
