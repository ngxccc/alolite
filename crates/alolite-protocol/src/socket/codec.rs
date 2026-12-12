use aes::{Aes128, Aes256};
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::AesGcm;
use anyhow::{anyhow, bail, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use generic_array::typenum::U16;
use serde_json::Value;

use super::ws_trace;

pub(super) fn encode_frame(cmd: u16, sub_cmd: u8, version: u8, data: Option<&Value>) -> Vec<u8> {
    let body = data.map(|d| d.to_string()).unwrap_or_default();
    let mut out = Vec::with_capacity(4 + body.len());
    out.push(version);
    out.extend_from_slice(&cmd.to_le_bytes());
    out.push(sub_cmd);
    out.extend_from_slice(body.as_bytes());
    out
}

pub(super) fn decode_frame(buf: &[u8]) -> Option<(u8, u16, u8, Value)> {
    if buf.len() < 4 {
        return None;
    }
    let version = buf[0];
    let cmd = u16::from_le_bytes([buf[1], buf[2]]);
    let sub_cmd = buf[3];
    let body = &buf[4..];
    if body.is_empty() {
        return Some((version, cmd, sub_cmd, Value::Null));
    }
    let value = serde_json::from_slice(body).ok()?;
    Some((version, cmd, sub_cmd, value))
}

// Percent-decodes URL-encoded AES payloads while tolerating unescaped base64 ('+', '/', '=').
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(h), Some(l)) = (hi, lo) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

const MAX_WS_INFLATE_BYTES: usize = 32 * 1024 * 1024;

fn read_to_end_bounded<R: std::io::Read>(reader: R, limit: usize) -> Result<Vec<u8>> {
    use std::io::Read;
    let mut out = Vec::new();
    reader.take((limit + 1) as u64).read_to_end(&mut out)?;
    if out.len() > limit {
        bail!("decompressed WebSocket payload exceeds {limit} byte limit");
    }
    Ok(out)
}

// Server sends gzip for `encrypt` 2/3 while older captures used zlib; try gzip first by magic, then zlib, then raw deflate.
fn inflate(buf: &[u8]) -> Result<Vec<u8>> {
    use std::io::Read;
    if super::trace_enabled() {
        let head: String = buf.iter().take(12).map(|b| format!("{b:02x}")).collect();
        ws_trace!("inflate input {} bytes head={head}", buf.len());
    }
    type InflateFactory = fn(&[u8]) -> Box<dyn Read + '_>;
    let attempts: [(&str, InflateFactory); 2] = [
        ("gzip", |b| Box::new(flate2::read::GzDecoder::new(b))),
        ("zlib", |b| Box::new(flate2::read::ZlibDecoder::new(b))),
    ];
    let order: [usize; 2] = if buf.starts_with(&[0x1f, 0x8b]) {
        [0, 1]
    } else {
        [1, 0]
    };
    let mut last_err: Option<anyhow::Error> = None;
    for idx in order {
        let (name, make) = attempts[idx];
        match read_to_end_bounded(make(buf), MAX_WS_INFLATE_BYTES) {
            Ok(out) if !out.is_empty() => {
                ws_trace!(
                    "inflate ok via {name}: {} -> {} bytes",
                    buf.len(),
                    out.len()
                );
                return Ok(out);
            }
            Ok(_) => last_err = Some(anyhow!("{name}: empty output")),
            Err(e) => last_err = Some(anyhow!("{name}: {e}")),
        }
    }
    let out = read_to_end_bounded(flate2::read::DeflateDecoder::new(buf), MAX_WS_INFLATE_BYTES)?;
    if out.is_empty() {
        return Err(last_err.unwrap_or_else(|| anyhow!("empty inflate output")));
    }
    Ok(out)
}

// Wire layout: iv(16) | aad(16) | ciphertext||tag(16).
fn gcm_decrypt(key: &[u8], blob: &[u8]) -> Result<Vec<u8>> {
    if blob.len() < 48 {
        bail!("aes-gcm blob too short ({})", blob.len());
    }
    let nonce: &aes_gcm::Nonce<U16> = (&blob[..16])
        .try_into()
        .map_err(|err| anyhow!("invalid nonce length: {err}"))?;
    let payload = Payload {
        msg: &blob[32..],
        aad: &blob[16..32],
    };
    let plain = match key.len() {
        32 => AesGcm::<Aes256, U16>::new_from_slice(key)
            .map_err(|e| anyhow!("aes key: {e}"))?
            .decrypt(nonce, payload)
            .map_err(|e| anyhow!("aes-gcm: {e}"))?,
        16 => AesGcm::<Aes128, U16>::new_from_slice(key)
            .map_err(|e| anyhow!("aes key: {e}"))?
            .decrypt(nonce, payload)
            .map_err(|e| anyhow!("aes-gcm: {e}"))?,
        n => bail!("unsupported AES key length {n}"),
    };
    Ok(plain)
}

pub(super) fn decrypt_payload(
    cipher_key: Option<&[u8]>,
    encrypt: u8,
    data: &str,
) -> Result<Vec<u8>> {
    match encrypt {
        0 => Ok(data.as_bytes().to_vec()),
        1 => inflate(&B64.decode(data)?),
        2 => {
            let key = cipher_key.ok_or_else(|| anyhow!("no cipher key"))?;
            let raw = B64.decode(percent_decode(data))?;
            inflate(&gcm_decrypt(key, &raw)?)
        }
        3 => {
            let key = cipher_key.ok_or_else(|| anyhow!("no cipher key"))?;
            let raw = B64.decode(percent_decode(data))?;
            gcm_decrypt(key, &raw)
        }
        other => bail!("unsupported encrypt type {other}"),
    }
}

#[cfg(test)]
pub(super) fn encrypt_gcm_test_blob(
    key: &[u8],
    iv: [u8; 16],
    aad: [u8; 16],
    plain: &[u8],
) -> String {
    let nonce: &aes_gcm::Nonce<U16> = (&iv).into();
    let payload = Payload {
        msg: plain,
        aad: &aad,
    };
    let ct = match key.len() {
        32 => AesGcm::<Aes256, U16>::new_from_slice(key)
            .expect("valid aes256 key")
            .encrypt(nonce, payload)
            .expect("aes256 encrypt"),
        16 => AesGcm::<Aes128, U16>::new_from_slice(key)
            .expect("valid aes128 key")
            .encrypt(nonce, payload)
            .expect("aes128 encrypt"),
        n => panic!("unsupported test key length {n}"),
    };
    let mut blob = Vec::with_capacity(32 + ct.len());
    blob.extend_from_slice(&iv);
    blob.extend_from_slice(&aad);
    blob.extend_from_slice(&ct);
    B64.encode(blob)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use serde_json::json;
    use std::io::Write;

    #[test]
    fn frame_roundtrip_when_body_present() {
        let body = json!({ "a": 1, "b": "x" });
        let f = encode_frame(604, 0, 1, Some(&body));
        assert_eq!(f[0], 1);
        assert_eq!(u16::from_le_bytes([f[1], f[2]]), 604);
        assert_eq!(f[3], 0);
        let (v, cmd, sub, val) = decode_frame(&f).expect("decode");
        assert_eq!((v, cmd, sub), (1, 604, 0));
        assert_eq!(val, body);
    }

    #[test]
    fn frame_roundtrip_when_body_absent() {
        let f = encode_frame(2, 1, 1, None);
        assert_eq!(f.len(), 4);
        let (_, cmd, sub, val) = decode_frame(&f).expect("decode");
        assert_eq!((cmd, sub), (2, 1));
        assert!(val.is_null());
    }

    #[test]
    fn percent_decode_preserves_unencoded_base64_when_mixed() {
        assert_eq!(percent_decode("abc+/="), "abc+/=");
        assert_eq!(percent_decode("a%2Bb"), "a+b");
    }

    #[test]
    fn gcm_decrypt_rejects_blob_shorter_than_header_and_tag() {
        let err = gcm_decrypt(&[0u8; 32], &[0u8; 16]).unwrap_err().to_string();
        assert!(err.contains("too short"), "{err}");
    }

    #[test]
    fn decrypt_payload_roundtrips_aes256_and_aes128_when_encrypt_2_and_3() {
        let plain = br#"{"error_code":0,"data":{"ok":true}}"#;
        let iv = [0x11u8; 16];
        let aad = [0x22u8; 16];

        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(plain).unwrap();
        let compressed = gz.finish().unwrap();

        let key256 = [0x33u8; 32];
        let enc2 = encrypt_gcm_test_blob(&key256, iv, aad, &compressed);
        let dec2 = decrypt_payload(Some(&key256), 2, &enc2).unwrap();
        assert_eq!(dec2, plain);

        let key128 = [0x44u8; 16];
        let enc3 = encrypt_gcm_test_blob(&key128, iv, aad, plain);
        let dec3 = decrypt_payload(Some(&key128), 3, &enc3).unwrap();
        assert_eq!(dec3, plain);
    }
}
