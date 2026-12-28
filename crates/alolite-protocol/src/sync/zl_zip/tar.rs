//! Streaming POSIX/USTAR/PAX/GNU TAR reader and entry path classification.

use std::io::{self, Read};

use super::types::{TarEntryHeader, ZlZipDumpFormat, ZlZipEntryKind, ZlZipError, ZlZipMediaKind};
use super::MAX_TAR_ENTRIES;

const MAX_EXTENDED_HEADER_BYTES: u64 = 64 * 1024;
pub(crate) const TAR_BLOCK_SIZE: usize = 512;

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

pub(crate) const fn tar_padding(size: u64) -> u64 {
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
