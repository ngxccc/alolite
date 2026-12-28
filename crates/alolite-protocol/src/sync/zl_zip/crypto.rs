//! AES-256-CBC key derivation and streaming decryption for `.zl.zip` / `.zip` backups.

use std::fmt;
use std::io::{self, Read};

use aes::Aes256;
use cbc::cipher::{BlockModeDecrypt, KeyIvInit};
use md5::Md5;
use sha2::{Digest, Sha256};
use zeroize::Zeroize;

use super::types::{ZlZipCipherParams, ZlZipError, ZlZipVersion};
use crate::auth::login::LoginConfigWireData;

pub(crate) const AES_BLOCK_SIZE: usize = 16;
const STREAM_CHUNK_BYTES: usize = 64 * 1024;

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
