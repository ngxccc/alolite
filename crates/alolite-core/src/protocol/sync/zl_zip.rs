//! Clean-room `.zl.zip` / `.zip` Zalo PC backup container decryption, TAR streaming, and NDJSON parsing (`INV-5`).
//! Strictly protocol/crypto only: zero `rusqlite` or `Session`/HTTP imports.

use std::collections::HashMap;
use std::fmt;
use std::io::{self, Read};
use std::path::Path;

use aes::Aes256;
use cbc::cipher::{BlockModeDecrypt, KeyIvInit};
use md5::Md5;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::protocol::auth::login::LoginConfigWireData;
use crate::protocol::messaging::attachments::jxl_to_jpg_url;
use crate::protocol::wire::val_i64;

pub const MAX_TAR_ENTRIES: usize = 500_000;
pub const MAX_DB_DUMP_BYTES: u64 = 256 * 1024 * 1024;
pub const MAX_MEDIA_ENTRY_BYTES: u64 = 128 * 1024 * 1024;
const MAX_EXTENDED_HEADER_BYTES: u64 = 64 * 1024;
const TAR_BLOCK_SIZE: usize = 512;
const AES_BLOCK_SIZE: usize = 16;
const STREAM_CHUNK_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZlZipVersion {
    /// Current `.zl.zip` container (SHA-256 key, `"zie" + dkey[0..13]` IV).
    V2,
    /// Legacy `.zip` container (OpenSSL `EVP_BytesToKey` MD5 over SHA-256(dkey)).
    V1,
}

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

impl ZlZipMediaKind {
    fn from_segment(seg: &str) -> Option<Self> {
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

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct ZlZipCipherParams {
    pub key: [u8; 32],
    pub iv: [u8; 16],
}

impl fmt::Debug for ZlZipCipherParams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ZlZipCipherParams")
            .field("key", &"[REDACTED]")
            .field("iv", &"[REDACTED]")
            .finish()
    }
}

/// Derives the AES-256-CBC key and IV for `.zl.zip` (V2) or legacy `.zip` (V1) from `dkey`.
pub fn derive_zl_zip_key_iv(
    dkey: &str,
    version: ZlZipVersion,
) -> Result<ZlZipCipherParams, ZlZipError> {
    if dkey.is_empty() {
        return Err(ZlZipError::InvalidPassphrase);
    }

    let mut k_sha = [0u8; 32];
    k_sha.copy_from_slice(&Sha256::digest(dkey.as_bytes()));

    let result = match version {
        ZlZipVersion::V2 => {
            let mut iv_str = String::with_capacity(16);
            iv_str.push_str("zie");
            for ch in dkey.chars().take(13) {
                iv_str.push(ch);
            }
            let iv_bytes = iv_str.as_bytes();
            if iv_bytes.len() != 16 {
                iv_str.zeroize();
                k_sha.zeroize();
                return Err(ZlZipError::InvalidPassphrase);
            }
            let mut iv = [0u8; 16];
            iv.copy_from_slice(iv_bytes);
            iv_str.zeroize();
            Ok(ZlZipCipherParams { key: k_sha, iv })
        }
        ZlZipVersion::V1 => {
            // OpenSSL EVP_BytesToKey with MD5, empty salt, 1 iteration over K_sha.
            let mut d1 = [0u8; 16];
            d1.copy_from_slice(&Md5::digest(k_sha));

            let mut d2_hasher = Md5::new();
            d2_hasher.update(d1);
            d2_hasher.update(k_sha);
            let mut d2 = [0u8; 16];
            d2.copy_from_slice(&d2_hasher.finalize());

            let mut d3_hasher = Md5::new();
            d3_hasher.update(d2);
            d3_hasher.update(k_sha);
            let mut d3 = [0u8; 16];
            d3.copy_from_slice(&d3_hasher.finalize());

            let mut key = [0u8; 32];
            key[..16].copy_from_slice(&d1);
            key[16..].copy_from_slice(&d2);
            let iv = d3;

            d1.zeroize();
            d2.zeroize();
            d3.zeroize();
            Ok(ZlZipCipherParams { key, iv })
        }
    };

    k_sha.zeroize();
    result
}

/// Extracts `(uid, cipher_params)` from `getLoginInfo`'s `data`, preserving raw `data.dkey` over `uid`.
pub fn derive_from_login_config(
    cfg: &LoginConfigWireData,
    version: ZlZipVersion,
) -> Result<(String, ZlZipCipherParams), ZlZipError> {
    let uid = cfg.dkey();
    let raw_dkey = cfg.raw_dkey();
    let passphrase = if !raw_dkey.is_empty() {
        raw_dkey
    } else {
        uid.clone()
    };
    if uid.is_empty() || passphrase.is_empty() {
        return Err(ZlZipError::InvalidPassphrase);
    }
    let params = derive_zl_zip_key_iv(&passphrase, version)?;
    Ok((uid, params))
}

/// Streaming AES-256-CBC decryptor with strict PKCS#7 unpadding on EOF.
pub struct Aes256CbcReader<R: Read> {
    inner: R,
    decryptor: cbc::Decryptor<Aes256>,
    cipher_buf: Vec<u8>,
    plain_buf: Vec<u8>,
    plain_pos: usize,
    inner_eof: bool,
    finished: bool,
    decrypted_any: bool,
}

impl<R: Read> Aes256CbcReader<R> {
    pub fn new(inner: R, params: &ZlZipCipherParams) -> Result<Self, ZlZipError> {
        let decryptor = cbc::Decryptor::<Aes256>::new_from_slices(&params.key, &params.iv)
            .map_err(|_err| ZlZipError::InvalidPassphrase)?;
        Ok(Self {
            inner,
            decryptor,
            cipher_buf: Vec::with_capacity(STREAM_CHUNK_BYTES + AES_BLOCK_SIZE),
            plain_buf: Vec::with_capacity(STREAM_CHUNK_BYTES),
            plain_pos: 0,
            inner_eof: false,
            finished: false,
            decrypted_any: false,
        })
    }

    fn fill_plain_buf(&mut self) -> io::Result<()> {
        self.plain_buf.clear();
        self.plain_pos = 0;

        while !self.inner_eof && self.cipher_buf.len() < STREAM_CHUNK_BYTES + AES_BLOCK_SIZE {
            let old_len = self.cipher_buf.len();
            self.cipher_buf.resize(old_len + STREAM_CHUNK_BYTES, 0);
            match self.inner.read(&mut self.cipher_buf[old_len..]) {
                Ok(0) => {
                    self.cipher_buf.truncate(old_len);
                    self.inner_eof = true;
                }
                Ok(n) => {
                    self.cipher_buf.truncate(old_len + n);
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {
                    self.cipher_buf.truncate(old_len);
                }
                Err(err) => {
                    self.cipher_buf.truncate(old_len);
                    return Err(err);
                }
            }
        }

        if !self.inner_eof {
            // Keep at least one full 16-byte block buffered so PKCS#7 unpadding runs only on EOF.
            let available = self.cipher_buf.len();
            if available <= AES_BLOCK_SIZE {
                return Ok(());
            }
            let processable = ((available - 1) / AES_BLOCK_SIZE) * AES_BLOCK_SIZE;
            self.decrypt_prefix_into_plain(processable);
            return Ok(());
        }

        if self.finished {
            return Ok(());
        }
        self.finished = true;

        let remaining = self.cipher_buf.len();
        if remaining == 0 {
            if !self.decrypted_any {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "empty encrypted backup stream",
                ));
            }
            return Ok(());
        }
        if !remaining.is_multiple_of(AES_BLOCK_SIZE) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "truncated AES-256-CBC ciphertext",
            ));
        }

        self.decrypt_prefix_into_plain(remaining);
        let pad_len = validate_pkcs7_padding(&self.plain_buf)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid PKCS#7 padding"))?;
        let unpadded_len = self.plain_buf.len() - pad_len;
        self.plain_buf.truncate(unpadded_len);
        Ok(())
    }

    fn decrypt_prefix_into_plain(&mut self, len: usize) {
        self.plain_buf.clear();
        self.plain_buf.extend_from_slice(&self.cipher_buf[..len]);
        self.cipher_buf.drain(..len);
        for chunk in self.plain_buf.as_chunks_mut::<AES_BLOCK_SIZE>().0 {
            let mut block = cbc::cipher::Block::<cbc::Decryptor<Aes256>>::default();
            block.copy_from_slice(chunk);
            self.decryptor.decrypt_block(&mut block);
            chunk.copy_from_slice(&block);
        }
        if len > 0 {
            self.decrypted_any = true;
        }
    }
}

impl<R: Read> Read for Aes256CbcReader<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        while self.plain_pos >= self.plain_buf.len() {
            if self.finished {
                return Ok(0);
            }
            self.fill_plain_buf()?;
        }
        let avail = self.plain_buf.len() - self.plain_pos;
        let to_copy = avail.min(out.len());
        out[..to_copy].copy_from_slice(&self.plain_buf[self.plain_pos..self.plain_pos + to_copy]);
        self.plain_pos += to_copy;
        Ok(to_copy)
    }
}

fn validate_pkcs7_padding(data: &[u8]) -> Option<usize> {
    let &pad_byte = data.last()?;
    let pad_len = pad_byte as usize;
    if pad_len == 0 || pad_len > AES_BLOCK_SIZE || pad_len > data.len() {
        return None;
    }
    let start = data.len() - pad_len;
    let mut diff = 0u8;
    for &b in &data[start..] {
        diff |= b ^ pad_byte;
    }
    if diff == 0 {
        Some(pad_len)
    } else {
        None
    }
}

#[derive(Debug, Clone)]
pub struct TarEntryHeader {
    pub path: String,
    pub size: u64,
    pub is_dir: bool,
}

/// Streams a POSIX/USTAR/PAX/GNU TAR archive, invoking `on_entry` for each regular file.
/// Validates header checksums, rejects path traversal, and bounds entry counts.
pub fn stream_tar_entries<R: Read, F>(mut reader: R, mut on_entry: F) -> Result<(), ZlZipError>
where
    F: FnMut(&TarEntryHeader, &mut io::Take<&mut R>) -> Result<(), ZlZipError>,
{
    let mut header_buf = [0u8; TAR_BLOCK_SIZE];
    let mut pax_path: Option<String> = None;
    let mut pax_size: Option<u64> = None;
    let mut gnu_long_name: Option<String> = None;
    let mut entries_seen: usize = 0;

    loop {
        match read_tar_block(&mut reader, &mut header_buf)? {
            TarBlockRead::Eof => break,
            TarBlockRead::ZeroBlock => {
                // Consume optional second zero block; treat any zero block as end-of-archive.
                // Best-effort read of the optional second trailing zero block.
                if let Err(err) = read_tar_block(&mut reader, &mut header_buf) {
                    let _ = err;
                }
                break;
            }
            TarBlockRead::Block => {}
        }

        verify_tar_checksum(&header_buf)?;
        entries_seen += 1;
        if entries_seen > MAX_TAR_ENTRIES {
            return Err(ZlZipError::InvalidArchive(format!(
                "archive exceeds maximum entry limit ({MAX_TAR_ENTRIES})"
            )));
        }

        let typeflag = header_buf[156];
        let raw_size = parse_tar_size(&header_buf[124..136])?;
        let pad_bytes = tar_padding(raw_size);

        match typeflag {
            b'x' => {
                let data = read_bounded_bytes(&mut reader, raw_size, MAX_EXTENDED_HEADER_BYTES)?;
                skip_exact(&mut reader, pad_bytes)?;
                let (p, s) = parse_pax_records(&data);
                if p.is_some() {
                    pax_path = p;
                }
                if s.is_some() {
                    pax_size = s;
                }
                continue;
            }
            b'g' => {
                skip_exact(&mut reader, raw_size + pad_bytes)?;
                continue;
            }
            b'L' => {
                let data = read_bounded_bytes(&mut reader, raw_size, MAX_EXTENDED_HEADER_BYTES)?;
                skip_exact(&mut reader, pad_bytes)?;
                let trimmed = trim_nul_bytes(&data);
                gnu_long_name = Some(String::from_utf8_lossy(trimmed).into_owned());
                continue;
            }
            _ => {}
        }

        let size = pax_size.take().unwrap_or(raw_size);
        let raw_path = pax_path
            .take()
            .or_else(|| gnu_long_name.take())
            .unwrap_or_else(|| extract_ustar_path(&header_buf));
        let entry_pad = tar_padding(size);

        // Only regular files (`0` or NUL) and directories (`5`) are accepted; skip symlinks/devices.
        let is_regular = typeflag == b'0' || typeflag == 0;
        let is_dir = typeflag == b'5';
        if !is_regular && !is_dir {
            skip_exact(&mut reader, size + entry_pad)?;
            continue;
        }

        let Some(clean_path) = sanitize_tar_path(&raw_path) else {
            return Err(ZlZipError::InvalidArchive(
                "unsafe path rejected during TAR extraction".into(),
            ));
        };

        let header = TarEntryHeader {
            path: clean_path,
            size,
            is_dir,
        };

        if is_regular {
            let mut limited = reader.by_ref().take(size);
            on_entry(&header, &mut limited)?;
            // Drain any unread bytes from the entry before advancing to the next 512-byte boundary.
            let unread = limited.limit();
            if unread > 0 {
                skip_exact(&mut limited, unread)?;
            }
            skip_exact(&mut reader, entry_pad)?;
        } else {
            skip_exact(&mut reader, size + entry_pad)?;
        }
    }

    Ok(())
}

enum TarBlockRead {
    Block,
    ZeroBlock,
    Eof,
}

fn read_tar_block<R: Read>(
    reader: &mut R,
    buf: &mut [u8; TAR_BLOCK_SIZE],
) -> Result<TarBlockRead, ZlZipError> {
    let mut filled = 0usize;
    while filled < TAR_BLOCK_SIZE {
        match reader.read(&mut buf[filled..]) {
            Ok(0) => {
                if filled == 0 {
                    return Ok(TarBlockRead::Eof);
                }
                return Err(ZlZipError::InvalidArchive("truncated TAR header".into()));
            }
            Ok(n) => filled += n,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) if err.kind() == io::ErrorKind::InvalidData => {
                return Err(ZlZipError::DecryptionFailed);
            }
            Err(err) => return Err(ZlZipError::from(err)),
        }
    }
    if buf.iter().all(|&b| b == 0) {
        Ok(TarBlockRead::ZeroBlock)
    } else {
        Ok(TarBlockRead::Block)
    }
}

fn verify_tar_checksum(header: &[u8; TAR_BLOCK_SIZE]) -> Result<(), ZlZipError> {
    let expected = parse_octal(&header[148..156]).ok_or(ZlZipError::DecryptionFailed)?;
    let mut unsigned_sum: u64 = 0;
    let mut signed_sum: i64 = 0;
    for (idx, &b) in header.iter().enumerate() {
        let byte = if (148..156).contains(&idx) { b' ' } else { b };
        unsigned_sum += u64::from(byte);
        signed_sum += i64::from(byte as i8);
    }
    if expected == unsigned_sum || (signed_sum >= 0 && expected == signed_sum as u64) {
        Ok(())
    } else {
        Err(ZlZipError::DecryptionFailed)
    }
}

fn parse_octal(field: &[u8]) -> Option<u64> {
    let trimmed = field
        .iter()
        .copied()
        .take_while(|&b| b != 0)
        .collect::<Vec<u8>>();
    let s = std::str::from_utf8(&trimmed).ok()?.trim();
    if s.is_empty() {
        return Some(0);
    }
    u64::from_str_radix(s, 8).ok()
}

fn parse_tar_size(field: &[u8]) -> Result<u64, ZlZipError> {
    if let Some(&first) = field.first() {
        if first & 0x80 != 0 {
            let mut val: u64 = u64::from(first & 0x7f);
            for &b in &field[1..] {
                val = val
                    .checked_shl(8)
                    .and_then(|v| v.checked_add(u64::from(b)))
                    .ok_or_else(|| ZlZipError::InvalidArchive("TAR size overflow".into()))?;
            }
            return Ok(val);
        }
    }
    parse_octal(field).ok_or_else(|| ZlZipError::InvalidArchive("invalid TAR size field".into()))
}

const fn tar_padding(size: u64) -> u64 {
    let rem = size % (TAR_BLOCK_SIZE as u64);
    if rem == 0 {
        0
    } else {
        (TAR_BLOCK_SIZE as u64) - rem
    }
}

fn trim_nul_bytes(raw: &[u8]) -> &[u8] {
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    &raw[..end]
}

fn extract_ustar_path(header: &[u8; TAR_BLOCK_SIZE]) -> String {
    let name = String::from_utf8_lossy(trim_nul_bytes(&header[0..100])).into_owned();
    let is_ustar = &header[257..262] == b"ustar";
    if is_ustar {
        let prefix = String::from_utf8_lossy(trim_nul_bytes(&header[345..500]));
        if !prefix.is_empty() {
            return format!("{prefix}/{name}");
        }
    }
    name
}

fn parse_pax_records(data: &[u8]) -> (Option<String>, Option<u64>) {
    let mut path = None;
    let mut size = None;
    let mut cursor = data;
    while !cursor.is_empty() {
        let Some(space_idx) = cursor.iter().position(|&b| b == b' ') else {
            break;
        };
        let Ok(len_str) = std::str::from_utf8(&cursor[..space_idx]) else {
            break;
        };
        let Ok(rec_len) = len_str.parse::<usize>() else {
            break;
        };
        if rec_len <= space_idx + 1 || rec_len > cursor.len() {
            break;
        }
        let body = &cursor[space_idx + 1..rec_len];
        let body = body.strip_suffix(b"\n").unwrap_or(body);
        if let Some(eq_idx) = body.iter().position(|&b| b == b'=') {
            let key = &body[..eq_idx];
            let val = &body[eq_idx + 1..];
            if key == b"path" {
                path = Some(String::from_utf8_lossy(val).into_owned());
            } else if key == b"size" {
                if let Ok(s) = std::str::from_utf8(val) {
                    if let Ok(n) = s.parse::<u64>() {
                        size = Some(n);
                    }
                }
            }
        }
        cursor = &cursor[rec_len..];
    }
    (path, size)
}

fn read_bounded_bytes<R: Read>(
    reader: &mut R,
    size: u64,
    max_bytes: u64,
) -> Result<Vec<u8>, ZlZipError> {
    if size > max_bytes {
        return Err(ZlZipError::InvalidArchive(format!(
            "TAR metadata entry exceeds limit ({size} > {max_bytes})"
        )));
    }
    let mut buf = vec![0u8; size as usize];
    read_exact_mapped(reader, &mut buf)?;
    Ok(buf)
}

fn read_exact_mapped<R: Read>(reader: &mut R, mut buf: &mut [u8]) -> Result<(), ZlZipError> {
    while !buf.is_empty() {
        match reader.read(buf) {
            Ok(0) => {
                return Err(ZlZipError::InvalidArchive(
                    "unexpected EOF inside TAR entry".into(),
                ));
            }
            Ok(n) => buf = &mut buf[n..],
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) if err.kind() == io::ErrorKind::InvalidData => {
                return Err(ZlZipError::DecryptionFailed);
            }
            Err(err) => return Err(ZlZipError::from(err)),
        }
    }
    Ok(())
}

fn skip_exact<R: Read>(reader: &mut R, mut remaining: u64) -> Result<(), ZlZipError> {
    let mut scratch = [0u8; 4096];
    while remaining > 0 {
        let to_read = (remaining as usize).min(scratch.len());
        match reader.read(&mut scratch[..to_read]) {
            Ok(0) => {
                return Err(ZlZipError::InvalidArchive(
                    "unexpected EOF while skipping TAR padding".into(),
                ));
            }
            Ok(n) => remaining -= n as u64,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) if err.kind() == io::ErrorKind::InvalidData => {
                return Err(ZlZipError::DecryptionFailed);
            }
            Err(err) => return Err(ZlZipError::from(err)),
        }
    }
    Ok(())
}

/// Normalizes a TAR entry path and rejects absolute paths, `..`, NULs, and drive prefixes.
#[must_use]
pub fn sanitize_tar_path(raw: &str) -> Option<String> {
    if raw.is_empty() || raw.contains('\0') {
        return None;
    }
    let normalized = raw.replace('\\', "/");
    if normalized.starts_with('/') {
        return None;
    }
    let mut parts = Vec::new();
    for seg in normalized.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return None;
        }
        if parts.is_empty() && seg.contains(':') {
            return None;
        }
        parts.push(seg);
    }
    if parts.is_empty() {
        return None;
    }
    Some(parts.join("/"))
}

/// Classifies a sanitized TAR entry path under `<uid>/ZaloDownloads/...`.
#[must_use]
pub fn classify_tar_entry_path(clean_path: &str) -> Option<ZlZipEntryKind> {
    let parts: Vec<&str> = clean_path.split('/').collect();
    let uid = (*parts.first()?).to_string();
    if parts.len() < 2 {
        return Some(ZlZipEntryKind::Other {
            uid,
            rel_path: String::new(),
        });
    }
    let rel_path = parts[1..].join("/");
    if parts.get(1) != Some(&"ZaloDownloads") {
        return Some(ZlZipEntryKind::Other { uid, rel_path });
    }

    match parts.get(2).copied() {
        Some("database") => {
            let file_name = (*parts.get(3)?).to_string();
            let msg_zdb = format!("{uid}_zmessage.zdb");
            let msg_zb = format!("{uid}_zmessage.zb");
            let conv_zdb = format!("{uid}_zconversation.zdb");
            let conv_zb = format!("{uid}_zconversation.zb");
            if file_name == msg_zdb {
                Some(ZlZipEntryKind::MessageDump {
                    uid,
                    format: ZlZipDumpFormat::V4Zdb,
                })
            } else if file_name == msg_zb {
                Some(ZlZipEntryKind::MessageDump {
                    uid,
                    format: ZlZipDumpFormat::V0Zb,
                })
            } else if file_name == conv_zdb {
                Some(ZlZipEntryKind::ConversationDump {
                    uid,
                    format: ZlZipDumpFormat::V4Zdb,
                })
            } else if file_name == conv_zb {
                Some(ZlZipEntryKind::ConversationDump {
                    uid,
                    format: ZlZipDumpFormat::V0Zb,
                })
            } else {
                Some(ZlZipEntryKind::Other { uid, rel_path })
            }
        }
        Some("resource") => {
            // V2 layout: <uid>/ZaloDownloads/resource/<convId>/<kind>/<file...>
            if parts.len() >= 6 {
                let conv_id = parts[3].to_string();
                if let Some(kind) = ZlZipMediaKind::from_segment(parts[4]) {
                    let file_name = (*parts.last()?).to_string();
                    if !file_name.is_empty() {
                        return Some(ZlZipEntryKind::MediaV2 {
                            uid,
                            conv_id,
                            kind,
                            rel_path: parts[2..].join("/"),
                            file_name,
                        });
                    }
                }
            }
            Some(ZlZipEntryKind::Other { uid, rel_path })
        }
        Some(seg) => {
            // V1 / top-level layout: <uid>/ZaloDownloads/<kind>/<file...>
            if parts.len() >= 4 {
                if let Some(kind) = ZlZipMediaKind::from_segment(seg) {
                    let file_name = (*parts.last()?).to_string();
                    if !file_name.is_empty() {
                        return Some(ZlZipEntryKind::MediaV1 {
                            uid,
                            kind,
                            rel_path: parts[2..].join("/"),
                            file_name,
                        });
                    }
                }
            }
            Some(ZlZipEntryKind::Other { uid, rel_path })
        }
        None => Some(ZlZipEntryKind::Other { uid, rel_path }),
    }
}

/// Decodes V0 `.zb` message strings using repeating-key UTF-16 code-unit XOR (`charCodeAt`).
#[must_use]
pub fn xor_decode_zb_message(raw: &str, dkey: &str) -> String {
    if raw.is_empty() || dkey.is_empty() {
        return raw.to_string();
    }
    let key_units: Vec<u16> = dkey.encode_utf16().collect();
    if key_units.is_empty() {
        return raw.to_string();
    }
    let decoded: Vec<u16> = raw
        .encode_utf16()
        .enumerate()
        .map(|(i, unit)| unit ^ key_units[i % key_units.len()])
        .collect();
    String::from_utf16_lossy(&decoded)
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

fn value_as_nonempty_string(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(s) => {
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        }
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn normalize_ts_ms(ts: i64) -> i64 {
    if ts > 0 && ts < 10_000_000_000 {
        ts.saturating_mul(1000)
    } else {
        ts
    }
}

/// Parses one NDJSON line from `<uid>_zconversation.{zdb,zb}`.
#[must_use]
pub fn parse_zconversation_line(line: &str) -> Option<ZlZipConversationRecord> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let val: Value = serde_json::from_str(trimmed).ok()?;
    let obj = val.as_object()?;
    let user_id = value_as_nonempty_string(obj.get("userId"))?;
    let display_name = value_as_nonempty_string(obj.get("zaloName"))
        .or_else(|| value_as_nonempty_string(obj.get("displayName")))
        .or_else(|| value_as_nonempty_string(obj.get("name")));
    let is_group =
        user_id.starts_with('g') || obj.get("isGroup").and_then(Value::as_bool).unwrap_or(false);
    let responded_by_me = match obj.get("respondedByMe") {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        _ => false,
    };
    let num_msg = val_i64(obj.get("numMsg")).unwrap_or(0).max(0) as u64;
    Some(ZlZipConversationRecord {
        user_id,
        display_name,
        is_group,
        first_sms_local_id: value_as_nonempty_string(obj.get("firstSmsLocalId")),
        last_sms_local_id: value_as_nonempty_string(obj.get("lastSmsLocalId")),
        responded_by_me,
        num_msg,
    })
}

fn normalize_msg_type(raw: Option<&Value>) -> &'static str {
    match raw {
        Some(Value::String(s)) => match s.as_str() {
            "MSG_PHOTO" | "MSG_PHOTO_2" | "chat.photo" => "chat.photo",
            "MSG_VIDEO" | "chat.video" => "chat.video",
            "MSG_FILE" | "share.file" | "chat.file" => "chat.file",
            "MSG_STICKER" | "chat.sticker" => "chat.sticker",
            "MSG_LINK" | "chat.recommended" | "chat.link" => "chat.link",
            "MSG_DOODLE" | "chat.doodle" => "chat.photo",
            "MSG_VOICE" | "chat.voice" => "chat.voice",
            _ => "chat.text",
        },
        Some(Value::Number(n)) => match n.as_i64().unwrap_or(1) {
            2 | 3 => "chat.photo",
            4 => "chat.sticker",
            6 => "chat.link",
            18 => "chat.video",
            19 => "chat.file",
            _ => "chat.text",
        },
        _ => "chat.text",
    }
}

fn extract_path_basename(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let without_query = trimmed.split(['?', '#']).next().unwrap_or(trimmed);
    let base = without_query.rsplit(['/', '\\']).next()?.trim();
    (!base.is_empty()).then(|| base.to_string())
}

fn push_unique(list: &mut Vec<String>, item: String) {
    if !item.is_empty() && !list.iter().any(|existing| existing == &item) {
        list.push(item);
    }
}

fn parse_message_payload(
    raw_msg: Option<&Value>,
    format: ZlZipDumpFormat,
    dkey: &str,
    msg_type: &mut String,
) -> (String, Map<String, Value>, Vec<String>, Vec<String>) {
    let mut meta = Map::new();
    let mut remote_urls = Vec::new();
    let mut media_hints = Vec::new();

    let decoded_val: Option<Value> = match raw_msg {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            let text = match format {
                ZlZipDumpFormat::V0Zb => xor_decode_zb_message(s, dkey),
                ZlZipDumpFormat::V4Zdb => s.clone(),
            };
            match serde_json::from_str::<Value>(&text) {
                Ok(parsed) => Some(parsed),
                Err(_) => return (text, meta, remote_urls, media_hints),
            }
        }
        Some(other) => Some(other.clone()),
    };

    let Some(val) = decoded_val else {
        return (String::new(), meta, remote_urls, media_hints);
    };

    if let Some(s) = val.as_str() {
        return (s.to_string(), meta, remote_urls, media_hints);
    }

    if let Some(obj) = val.as_object() {
        let ori = value_as_nonempty_string(obj.get("oriUrl"))
            .or_else(|| value_as_nonempty_string(obj.get("normalUrl")))
            .map(|u| jxl_to_jpg_url(&u));
        let thumb = value_as_nonempty_string(obj.get("thumbUrl"))
            .or_else(|| value_as_nonempty_string(obj.get("thumb")))
            .map(|u| jxl_to_jpg_url(&u));
        let href = value_as_nonempty_string(obj.get("href"));
        let title = value_as_nonempty_string(obj.get("title"));
        let desc = value_as_nonempty_string(obj.get("description"))
            .or_else(|| value_as_nonempty_string(obj.get("desc")));

        if let Some(u) = &ori {
            push_unique(&mut remote_urls, u.clone());
            if let Some(b) = extract_path_basename(u) {
                push_unique(&mut media_hints, b);
            }
        }
        if let Some(u) = &thumb {
            push_unique(&mut remote_urls, u.clone());
            if let Some(b) = extract_path_basename(u) {
                push_unique(&mut media_hints, b);
            }
        }
        if let Some(u) = &href {
            push_unique(&mut remote_urls, u.clone());
            if let Some(b) = extract_path_basename(u) {
                push_unique(&mut media_hints, b);
            }
        }
        if let Some(t) = &title {
            if t.contains('.') && !t.contains('/') && !t.contains('\\') {
                push_unique(&mut media_hints, t.clone());
            }
        }
        if let Some(params_val) = obj.get("params") {
            let params_obj = match params_val {
                Value::Object(m) => Some(m.clone()),
                Value::String(s) => serde_json::from_str::<Value>(s)
                    .ok()
                    .and_then(|v| v.as_object().cloned()),
                _ => None,
            };
            if let Some(pm) = params_obj {
                for key in ["fileName", "filename", "checksum", "oriName"] {
                    if let Some(v) = value_as_nonempty_string(pm.get(key)) {
                        if let Some(b) = extract_path_basename(&v) {
                            push_unique(&mut media_hints, b);
                        }
                    }
                }
            }
        }

        if msg_type == "chat.sticker" || obj.contains_key("catId") || obj.contains_key("cateId") {
            if let Some(sid) = obj.get("id").and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            }) {
                *msg_type = "chat.sticker".to_string();
                let cid = val_i64(obj.get("catId").or_else(|| obj.get("cateId")))
                    .unwrap_or(0)
                    .max(0) as u64;
                let stype = val_i64(obj.get("type")).unwrap_or(0).max(0) as u64;
                meta.insert("stickerId".into(), Value::from(sid));
                meta.insert("cateId".into(), Value::from(cid));
                meta.insert(
                    "type".into(),
                    Value::from(if stype == 0 { 7 } else { stype }),
                );
                return ("[Nhãn dán]".to_string(), meta, remote_urls, media_hints);
            }
        }

        if msg_type == "chat.photo" || ori.is_some() {
            if msg_type == "chat.text" {
                *msg_type = "chat.photo".to_string();
            }
            if let Some(u) = ori.or_else(|| href.clone()) {
                meta.insert("link_url".into(), Value::String(u));
            }
            if let Some(t) = thumb {
                meta.insert("link_thumb".into(), Value::String(t));
            }
            let label = title.unwrap_or_else(|| "[Hình ảnh]".to_string());
            meta.insert("link_title".into(), Value::String(label.clone()));
            meta.insert(
                "link_src".into(),
                Value::String("Hình ảnh Zalo".to_string()),
            );
            return (label, meta, remote_urls, media_hints);
        }

        if let Some(u) = &href {
            meta.insert("link_url".into(), Value::String(u.clone()));
        }
        if let Some(t) = &title {
            meta.insert("link_title".into(), Value::String(t.clone()));
        }
        if let Some(d) = &desc {
            meta.insert("link_desc".into(), Value::String(d.clone()));
        }
        if let Some(th) = &thumb {
            meta.insert("link_thumb".into(), Value::String(th.clone()));
        }

        let fallback = title
            .or(desc)
            .or(href)
            .unwrap_or_else(|| match msg_type.as_str() {
                "chat.video" => "[Video]".to_string(),
                "chat.file" => "[Tệp đính kèm]".to_string(),
                _ => String::new(),
            });
        return (fallback, meta, remote_urls, media_hints);
    }

    (val.to_string(), meta, remote_urls, media_hints)
}

/// Parses one NDJSON line from `<uid>_zmessage.{zdb,zb}` and strips transient fields (`actionId`, `zglobalMsgId`).
#[must_use]
pub fn parse_zmessage_line(
    line: &str,
    format: ZlZipDumpFormat,
    dkey: &str,
) -> Option<ZlZipMessageRecord> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let val: Value = serde_json::from_str(trimmed).ok()?;
    let obj = val.as_object()?;
    let msg_id = value_as_nonempty_string(obj.get("msgId"))?;
    let cli_msg_id = value_as_nonempty_string(obj.get("cliMsgId"));
    let from_uid = value_as_nonempty_string(obj.get("fromUid")).unwrap_or_else(|| "0".into());
    let to_uid = value_as_nonempty_string(obj.get("toUid")).unwrap_or_default();
    let sender_name = value_as_nonempty_string(obj.get("dName")).unwrap_or_default();

    let send_ts = val_i64(obj.get("sendDttm")).unwrap_or(0);
    let server_ts = val_i64(obj.get("serverTime")).unwrap_or(0);
    let ts_ms = normalize_ts_ms(if send_ts > 0 { send_ts } else { server_ts });

    let is_starred = match obj.get("staredDttm") {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) > 0,
        Some(Value::String(s)) => !s.trim().is_empty() && s.trim() != "0",
        Some(Value::Bool(b)) => *b,
        _ => false,
    };

    let local_path = value_as_nonempty_string(obj.get("localPath"));
    let mut msg_type = normalize_msg_type(obj.get("msgType")).to_string();
    let (text, mut meta, remote_urls, mut media_file_hints) =
        parse_message_payload(obj.get("message"), format, dkey, &mut msg_type);

    if let Some(ref lp) = local_path {
        if let Some(base) = extract_path_basename(lp) {
            push_unique(&mut media_file_hints, base);
        }
    }
    if let Some(ref cid) = cli_msg_id {
        meta.insert("client_message_id".into(), Value::String(cid.clone()));
    }
    if is_starred {
        meta.insert("is_starred".into(), Value::Bool(true));
    }
    if let Some(quote) = obj.get("quote").filter(|v| !v.is_null()) {
        if let Some(qs) = quote.as_str() {
            if !qs.is_empty() {
                meta.insert("quote".into(), Value::String(qs.to_string()));
            }
        } else {
            meta.insert("quote".into(), quote.clone());
        }
    }

    // Explicitly never carry transient `actionId` or `zglobalMsgId` into persisted metadata.
    meta.remove("actionId");
    meta.remove("zglobalMsgId");

    Some(ZlZipMessageRecord {
        msg_id,
        cli_msg_id,
        from_uid,
        to_uid,
        sender_name,
        msg_type,
        ts_ms,
        text,
        is_starred,
        local_path,
        remote_urls,
        media_file_hints,
        meta,
    })
}

/// Deduplicates a batch of parsed backup messages by `msg_id`, keeping the first occurrence.
#[must_use]
pub fn deduplicate_message_records(records: Vec<ZlZipMessageRecord>) -> Vec<ZlZipMessageRecord> {
    let mut seen: HashMap<String, ()> = HashMap::with_capacity(records.len());
    let mut out = Vec::with_capacity(records.len());
    for rec in records {
        if seen.insert(rec.msg_id.clone(), ()).is_none() {
            out.push(rec);
        }
    }
    out
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]
pub(crate) mod test_support {
    use super::*;
    use cbc::cipher::{block_padding::Pkcs7, BlockModeEncrypt};

    pub fn build_tar_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        for &(path, data) in entries {
            if path.len() > 100 {
                // Emit a PAX extended header (`x`) for long paths.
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

    pub fn encrypt_zl_zip_tar(tar_bytes: &[u8], dkey: &str, version: ZlZipVersion) -> Vec<u8> {
        let params = derive_zl_zip_key_iv(dkey, version).unwrap();
        let mut buf = vec![0u8; tar_bytes.len() + AES_BLOCK_SIZE];
        buf[..tar_bytes.len()].copy_from_slice(tar_bytes);
        let enc = cbc::Encryptor::<Aes256>::new_from_slices(&params.key, &params.iv).unwrap();
        let ct = enc
            .encrypt_padded::<Pkcs7>(&mut buf, tar_bytes.len())
            .unwrap();
        ct.to_vec()
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]
mod tests {
    use super::test_support::*;
    use super::*;
    use crate::protocol::wire::WireData;

    #[test]
    fn kdf_v2_known_answer_matches_spec() {
        let dkey = "1234567890123456789";
        let params = derive_zl_zip_key_iv(dkey, ZlZipVersion::V2).unwrap();
        let expected_key: [u8; 32] = Sha256::digest(dkey.as_bytes()).into();
        assert_eq!(params.key, expected_key);
        assert_eq!(&params.iv, b"zie1234567890123");
    }

    #[test]
    fn kdf_v1_evp_bytes_to_key_matches_md5_chain() {
        let dkey = "legacy_dkey_987654321";
        let params = derive_zl_zip_key_iv(dkey, ZlZipVersion::V1).unwrap();
        let k_sha: [u8; 32] = Sha256::digest(dkey.as_bytes()).into();
        let d1: [u8; 16] = Md5::digest(k_sha).into();
        let mut h2 = Md5::new();
        h2.update(d1);
        h2.update(k_sha);
        let d2: [u8; 16] = h2.finalize().into();
        let mut h3 = Md5::new();
        h3.update(d2);
        h3.update(k_sha);
        let d3: [u8; 16] = h3.finalize().into();
        assert_eq!(&params.key[..16], &d1);
        assert_eq!(&params.key[16..], &d2);
        assert_eq!(params.iv, d3);
    }

    #[test]
    fn derive_from_login_config_prefers_raw_dkey_when_distinct_from_uid() {
        let cfg = LoginConfigWireData::from_value(&serde_json::json!({
            "uid": "100001",
            "dkey": "99999999999999999"
        }));
        let (uid, params) = derive_from_login_config(&cfg, ZlZipVersion::V2).unwrap();
        assert_eq!(uid, "100001");
        assert_eq!(&params.iv, b"zie9999999999999");
    }

    #[test]
    fn version_detection_uses_suffix_only() {
        assert_eq!(
            ZlZipVersion::from_path(Path::new("/tmp/backup_zalo_05_12_2026.zl.zip")),
            ZlZipVersion::V2
        );
        assert_eq!(
            ZlZipVersion::from_path(Path::new("/tmp/backup_zalo_05_12_2026.zip")),
            ZlZipVersion::V1
        );
    }

    #[test]
    fn streaming_aes_and_tar_roundtrip_handles_long_pax_paths() {
        let dkey = "dkey_1234567890123";
        let long_path = format!(
            "100001/ZaloDownloads/resource/200002/picture/{}_photo.jpg",
            "a".repeat(90)
        );
        let payload = vec![0xABu8; 70_000];
        let tar = build_tar_bytes(&[(&long_path, &payload)]);
        let enc = encrypt_zl_zip_tar(&tar, dkey, ZlZipVersion::V2);

        let params = derive_zl_zip_key_iv(dkey, ZlZipVersion::V2).unwrap();
        let dec = Aes256CbcReader::new(io::Cursor::new(enc), &params).unwrap();
        let mut extracted = Vec::new();
        stream_tar_entries(dec, |hdr, reader| {
            let mut bytes = Vec::new();
            reader.read_to_end(&mut bytes)?;
            extracted.push((hdr.path.clone(), bytes));
            Ok(())
        })
        .unwrap();

        assert_eq!(extracted.len(), 1);
        assert_eq!(extracted[0].0, long_path);
        assert_eq!(extracted[0].1, payload);
    }

    #[test]
    fn wrong_dkey_fails_with_import_unzip_error_8() {
        let tar =
            build_tar_bytes(&[("100001/ZaloDownloads/database/100001_zmessage.zdb", b"{}\n")]);
        let enc = encrypt_zl_zip_tar(&tar, "correct_dkey_12345", ZlZipVersion::V2);
        let wrong = derive_zl_zip_key_iv("wrong_dkey_9999999", ZlZipVersion::V2).unwrap();
        let dec = Aes256CbcReader::new(io::Cursor::new(enc), &wrong).unwrap();
        let err = stream_tar_entries(dec, |_hdr, _r| Ok(())).unwrap_err();
        assert_eq!(err.error_no(), 8);
    }

    #[test]
    fn tar_path_traversal_is_rejected() {
        assert!(sanitize_tar_path("../evil.txt").is_none());
        assert!(sanitize_tar_path("/etc/passwd").is_none());
        assert!(sanitize_tar_path("100/../../evil.txt").is_none());
        assert!(sanitize_tar_path("C:/Windows/win.ini").is_none());
        assert_eq!(
            sanitize_tar_path("./100/ZaloDownloads\\picture\\a.jpg").as_deref(),
            Some("100/ZaloDownloads/picture/a.jpg")
        );
    }

    #[test]
    fn zb_utf16_xor_roundtrip_preserves_vietnamese_text() {
        let dkey = "secret_dkey_12345";
        let plain = r#""Xin chào Việt Nam!""#;
        let obf = xor_decode_zb_message(plain, dkey);
        assert_ne!(obf, plain);
        assert_eq!(xor_decode_zb_message(&obf, dkey), plain);
    }

    #[test]
    fn parse_zmessage_strips_transient_fields_and_coerces_timestamps() {
        let line = serde_json::json!({
            "msgId": 5001,
            "cliMsgId": "cli_5001",
            "fromUid": "200002",
            "toUid": "200002",
            "dName": "Alice",
            "msgType": "MSG_TEXT",
            "sendDttm": 1700000000,
            "serverTime": "1700000001000",
            "staredDttm": 1700000050000i64,
            "actionId": "transient_act",
            "zglobalMsgId": "transient_gid",
            "message": "Hello from backup"
        })
        .to_string();

        let rec = parse_zmessage_line(&line, ZlZipDumpFormat::V4Zdb, "unused").unwrap();
        assert_eq!(rec.msg_id, "5001");
        assert_eq!(rec.ts_ms, 1_700_000_000_000);
        assert!(rec.is_starred);
        assert_eq!(rec.text, "Hello from backup");
        assert!(!rec.meta.contains_key("actionId"));
        assert!(!rec.meta.contains_key("zglobalMsgId"));
    }
}
