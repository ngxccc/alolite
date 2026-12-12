use std::io::Cursor;

use anyhow::Result;

use super::SyncState;

impl SyncState {
    pub fn get_sync_keys(&self) -> Option<(rsa::PrivateKey, String)> {
        self.rsa_keys.lock().ok().and_then(|g| g.clone())
    }

    pub fn get_sync_public_key(&self) -> Option<String> {
        self.rsa_keys
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|(_, pub_k)| pub_k.clone()))
    }

    pub fn clear_sync_keys(&self) {
        if let Ok(mut g) = self.rsa_keys.lock() {
            *g = None;
        }
    }

    /// Generates a 2048-bit RSA SPKI DER Base64 key (`294` bytes) for `pullMobileMsg` (`12000`).
    pub fn generate_sync_public_key(&self) -> String {
        use base64::Engine;
        use rsa::pkcs8::EncodePublicKey;
        use rsa::{PrivateKey, PublicKey};

        let mut rng = getrandom::SysRng;
        if let Ok(priv_key) = PrivateKey::new(&mut rng, 2048) {
            let pub_key = PublicKey::from(&priv_key);
            if let Ok(der) = pub_key.to_public_key_der() {
                let b64 = base64::engine::general_purpose::STANDARD.encode(der.as_bytes());
                if let Ok(mut g) = self.rsa_keys.lock() {
                    *g = Some((priv_key, b64.clone()));
                }
                return b64;
            }
        }
        String::new()
    }
}

fn strip_pkcs7_padding(buf: &[u8]) -> &[u8] {
    let Some(&last) = buf.last() else {
        return buf;
    };
    let pad = last as usize;
    if (1..=16).contains(&pad)
        && buf.len() >= pad
        && buf[buf.len() - pad..].iter().all(|&b| b == last)
    {
        &buf[..buf.len() - pad]
    } else {
        buf
    }
}

const MAX_ZDB4_DECOMPRESSED_BYTES: usize = 256 * 1024 * 1024;

struct BoundedVecWriter {
    buf: Vec<u8>,
    limit: usize,
}

impl BoundedVecWriter {
    fn new(capacity: usize, limit: usize) -> Self {
        Self {
            buf: Vec::with_capacity(capacity.min(limit)),
            limit,
        }
    }
}

impl std::io::Write for BoundedVecWriter {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.buf.len().saturating_add(data.len()) > self.limit {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "decompressed ZDB4 stream exceeds maximum size limit",
            ));
        }
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn decompress_zdb4_stream(compressed: &[u8]) -> Result<Vec<u8>> {
    if compressed.starts_with(b"\xFD7zXZ\x00") {
        let xz_end = compressed
            .windows(2)
            .rposition(|w| w == b"YZ")
            .map(|pos| pos + 2)
            .unwrap_or(compressed.len());
        let mut cursor = Cursor::new(&compressed[..xz_end]);
        let mut out = BoundedVecWriter::new(
            compressed.len().saturating_mul(2),
            MAX_ZDB4_DECOMPRESSED_BYTES,
        );
        lzma_rs::xz_decompress(&mut cursor, &mut out)
            .map_err(|e| anyhow::anyhow!("XZ decompress failed: {e}"))?;
        return Ok(out.buf);
    }
    let unpadded = strip_pkcs7_padding(compressed);
    let mut cursor = Cursor::new(unpadded);
    let mut out = BoundedVecWriter::new(
        unpadded.len().saturating_mul(2),
        MAX_ZDB4_DECOMPRESSED_BYTES,
    );
    if lzma_rs::lzma_decompress(&mut cursor, &mut out).is_ok() {
        return Ok(out.buf);
    }
    let mut xz_cursor = Cursor::new(unpadded);
    out.buf.clear();
    lzma_rs::xz_decompress(&mut xz_cursor, &mut out)
        .map_err(|e| anyhow::anyhow!("LZMA/XZ decompress failed: {e}"))?;
    Ok(out.buf)
}

/// Decrypts and unpacks a `ZDB4.0` `.db.crypt` container into `(entry_name, sqlite_bytes)` pairs.
/// Each 65,536-byte chunk uses `AES-256-CBC` with a zero IV and the 32-byte uppercase hex `raw_key`.
pub fn decrypt_and_unpack_zdb4_container(
    crypt_data: &[u8],
    raw_key: &[u8],
) -> Result<Vec<(String, Vec<u8>)>> {
    use aes::cipher::{BlockModeDecrypt, KeyIvInit};

    if raw_key.len() < 16 {
        anyhow::bail!("decrypted RSA sync key too short: {} bytes", raw_key.len());
    }
    if crypt_data.len() < 32 {
        anyhow::bail!("backup file too small: {} bytes", crypt_data.len());
    }

    const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";
    let mut key_32 = zeroize::Zeroizing::new([0u8; 32]);
    for (i, &b) in raw_key.iter().take(16).enumerate() {
        key_32[i * 2] = HEX_UPPER[(b >> 4) as usize];
        key_32[i * 2 + 1] = HEX_UPPER[(b & 0x0F) as usize];
    }

    type Aes256CbcDec = cbc::Decryptor<aes::Aes256>;
    const CHUNK_SIZE: usize = 65_536;
    let iv_zero = [0u8; 16];
    let mut decrypted = Vec::with_capacity(crypt_data.len());

    for chunk in crypt_data.chunks(CHUNK_SIZE) {
        let aligned_len = chunk.len() - (chunk.len() % 16);
        if aligned_len == 0 {
            break;
        }
        let start = decrypted.len();
        decrypted.extend_from_slice(&chunk[..aligned_len]);
        let dec = Aes256CbcDec::new((&*key_32).into(), &iv_zero.into());
        dec.decrypt_padded::<cipher::block_padding::NoPadding>(&mut decrypted[start..])
            .map_err(|e| anyhow::anyhow!("AES-256-CBC chunk decrypt failed: {e:?}"))?;
    }

    if !decrypted.starts_with(b"ZDB4.0") {
        let preview = &decrypted[..decrypted.len().min(7)];
        anyhow::bail!("invalid backup container magic: {preview:?}");
    }

    for hdr_len in [6usize, 7usize] {
        if decrypted.len() > hdr_len && decrypted[hdr_len..].starts_with(b"\xFD7zXZ\x00") {
            let payload = decompress_zdb4_stream(&decrypted[hdr_len..])?;
            return Ok(vec![("backup.db".to_string(), payload)]);
        }
    }

    if decrypted.len() < 18 || decrypted[6] != 0 {
        let payload = decompress_zdb4_stream(&decrypted[6..])?;
        return Ok(vec![("backup.db".to_string(), payload)]);
    }

    let mut offset = 14usize;
    let n_files = u32::from_be_bytes(decrypted[offset..offset + 4].try_into()?) as usize;
    offset += 4;
    if n_files > 100_000 {
        anyhow::bail!("unreasonable ZDB4.0 TOC file count: {n_files}");
    }

    let mut toc = Vec::with_capacity(n_files.min(4096));
    for _ in 0..n_files {
        if offset + 4 > decrypted.len() {
            anyhow::bail!("truncated ZDB4.0 TOC entry name length");
        }
        let name_len = u32::from_be_bytes(decrypted[offset..offset + 4].try_into()?) as usize;
        offset += 4;
        if name_len == 0 || name_len > 256 || offset + name_len + 4 > decrypted.len() {
            anyhow::bail!("invalid ZDB4.0 TOC entry name length: {name_len}");
        }
        let raw_name = String::from_utf8_lossy(&decrypted[offset..offset + name_len]);
        offset += name_len;
        let size = u32::from_be_bytes(decrypted[offset..offset + 4].try_into()?) as usize;
        offset += 4;

        let safe_name = std::path::Path::new(raw_name.as_ref())
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty() && *n != "." && *n != "..")
            .ok_or_else(|| anyhow::anyhow!("unsafe ZDB4.0 TOC entry name"))?
            .to_string();
        toc.push((safe_name, size));
    }

    if offset >= decrypted.len() {
        anyhow::bail!("corrupted ZDB4.0 container: TOC extends beyond payload");
    }

    let payload = decompress_zdb4_stream(&decrypted[offset..])?;
    let mut entries = Vec::with_capacity(toc.len());
    let mut curr = 0usize;
    for (name, size) in toc {
        if curr + size > payload.len() {
            break;
        }
        entries.push((name, payload[curr..curr + size].to_vec()));
        curr += size;
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generate_sync_public_key_produces_valid_rsa2048_spki_der_base64() {
        use base64::Engine;
        let sync = SyncState::default();
        let k1 = sync.generate_sync_public_key();
        let k2 = sync.generate_sync_public_key();
        assert_ne!(k1, k2);
        assert!(k1.starts_with("MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEA"));
        let raw = base64::engine::general_purpose::STANDARD
            .decode(&k1)
            .expect("valid base64");
        assert_eq!(raw.len(), 294);
        assert_eq!(&raw[raw.len() - 5..], &[0x02, 0x03, 0x01, 0x00, 0x01]);
        sync.clear_sync_keys();
    }

    #[test]
    fn decrypt_and_unpack_zdb4_container_handles_multi_chunk_iv_reset_and_sanitizes_toc() {
        use aes::cipher::{BlockModeEncrypt, KeyIvInit};

        let entry_a: Vec<u8> = (0..70_000u32)
            .map(|i| ((i.wrapping_mul(1_664_525).wrapping_add(1_013_904_223)) >> 24) as u8)
            .collect();
        let entry_b = b"SQLite format 3\0synthetic_group_payload".to_vec();

        let mut concat_raw = Vec::with_capacity(entry_a.len() + entry_b.len());
        concat_raw.extend_from_slice(&entry_a);
        concat_raw.extend_from_slice(&entry_b);

        let mut xz_compressed = Vec::new();
        lzma_rs::xz_compress(&mut Cursor::new(&concat_raw), &mut xz_compressed).unwrap();

        let mut plain_container = Vec::new();
        plain_container.extend_from_slice(b"ZDB4.0\0");
        plain_container.extend_from_slice(&[0u8; 7]);
        plain_container.extend_from_slice(&2u32.to_be_bytes());

        let name_a = b"../../123456.db";
        plain_container.extend_from_slice(&(name_a.len() as u32).to_be_bytes());
        plain_container.extend_from_slice(name_a);
        plain_container.extend_from_slice(&(entry_a.len() as u32).to_be_bytes());

        let name_b = b"group_999888.db";
        plain_container.extend_from_slice(&(name_b.len() as u32).to_be_bytes());
        plain_container.extend_from_slice(name_b);
        plain_container.extend_from_slice(&(entry_b.len() as u32).to_be_bytes());

        plain_container.extend_from_slice(&xz_compressed);
        let pad = (16 - (plain_container.len() % 16)) % 16;
        plain_container.extend(std::iter::repeat_n(pad as u8, pad));
        assert!(plain_container.len() > 65_536);

        let raw_key: [u8; 16] =
            *b"\x01\x23\x45\x67\x89\xab\xcd\xef\x10\x32\x54\x76\x98\xba\xdc\xfe";
        let hex_key: String = raw_key.iter().map(|b| format!("{b:02X}")).collect();
        let key_32: &[u8; 32] = hex_key.as_bytes().try_into().unwrap();
        let iv_zero = [0u8; 16];

        type Aes256CbcEnc = cbc::Encryptor<aes::Aes256>;
        let mut ciphertext = Vec::with_capacity(plain_container.len());
        for chunk in plain_container.chunks(65_536) {
            let mut buf = chunk.to_vec();
            let len = buf.len();
            let enc = Aes256CbcEnc::new(key_32.into(), &iv_zero.into());
            enc.encrypt_padded::<cipher::block_padding::NoPadding>(&mut buf, len)
                .unwrap();
            ciphertext.extend_from_slice(&buf);
        }

        let unpacked = decrypt_and_unpack_zdb4_container(&ciphertext, &raw_key).unwrap();
        assert_eq!(unpacked.len(), 2);
        assert_eq!(unpacked[0].0, "123456.db");
        assert_eq!(unpacked[0].1, entry_a);
        assert_eq!(unpacked[1].0, "group_999888.db");
        assert_eq!(unpacked[1].1, entry_b);
    }
}
