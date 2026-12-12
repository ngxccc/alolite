use aes::{Aes128, Aes256};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use cbc::cipher::{block_padding::Pkcs7, BlockModeDecrypt, BlockModeEncrypt, KeyIvInit};
use md5::{Digest, Md5};

// Protocol mandates an all-zero 16-byte IV.
const ZERO_IV: [u8; 16] = [0u8; 16];

/// AES-128/256-CBC with all-zero IV, PKCS#7 padding, Base64 output.
pub fn encode_aes(key: &[u8], text: &str) -> anyhow::Result<String> {
    let mut buf = vec![0u8; text.len() + 16];
    buf[..text.len()].copy_from_slice(text.as_bytes());
    let ct = match key.len() {
        16 => {
            let enc = cbc::Encryptor::<Aes128>::new_from_slices(key, &ZERO_IV)?;
            enc.encrypt_padded::<Pkcs7>(&mut buf, text.len())
                .map_err(|err| anyhow::anyhow!("AES-128 padding failed: {err:?}"))?
        }
        32 => {
            let enc = cbc::Encryptor::<Aes256>::new_from_slices(key, &ZERO_IV)?;
            enc.encrypt_padded::<Pkcs7>(&mut buf, text.len())
                .map_err(|err| anyhow::anyhow!("AES-256 padding failed: {err:?}"))?
        }
        len => anyhow::bail!("Invalid AES key length: {len} (expected 16 or 32)"),
    };
    Ok(B64.encode(ct))
}

/// Inverse of `encode_aes` (AES-128/256-CBC, zero IV, PKCS#7).
pub fn decode_aes(key: &[u8], b64: &str) -> anyhow::Result<String> {
    let raw = B64.decode(b64.trim())?;
    let mut buf = raw;
    let pt = match key.len() {
        16 => {
            let dec = cbc::Decryptor::<Aes128>::new_from_slices(key, &ZERO_IV)?;
            dec.decrypt_padded::<Pkcs7>(&mut buf).map_err(|err| {
                anyhow::anyhow!("AES-128 unpad failed (wrong key or not PKCS7): {err:?}")
            })?
        }
        32 => {
            let dec = cbc::Decryptor::<Aes256>::new_from_slices(key, &ZERO_IV)?;
            dec.decrypt_padded::<Pkcs7>(&mut buf).map_err(|err| {
                anyhow::anyhow!("AES-256 unpad failed (wrong key or not PKCS7): {err:?}")
            })?
        }
        len => anyhow::bail!("Invalid AES key length: {len} (expected 16 or 32)"),
    };
    Ok(String::from_utf8(pt.to_vec())?)
}

pub fn parse_secret_key(zpw_enk: &str) -> Vec<u8> {
    let trimmed = zpw_enk.trim();
    if trimmed.len() == 16 || trimmed.len() == 32 {
        return trimmed.as_bytes().to_vec();
    }
    if let Ok(raw) = B64.decode(trimmed) {
        if raw.len() == 16 || raw.len() == 32 {
            return raw;
        }
    }
    trimmed.as_bytes().to_vec()
}

/// Protocol `signkey` and chunk checksum compatibility only; never for security decisions.
pub fn md5_hex_bytes(bytes: &[u8]) -> String {
    const HEX_LOWER: &[u8; 16] = b"0123456789abcdef";
    let mut h = Md5::new();
    h.update(bytes);
    let out = h.finalize();
    let mut acc = String::with_capacity(32);
    for b in out {
        acc.push(HEX_LOWER[(b >> 4) as usize] as char);
        acc.push(HEX_LOWER[(b & 0x0F) as usize] as char);
    }
    acc
}

pub fn md5_hex(s: &str) -> String {
    md5_hex_bytes(s.as_bytes())
}

/// Computes `md5("zsecure" + tag + values sorted by key)`.
pub fn sign_key(tag: &str, params: &serde_json::Map<String, serde_json::Value>) -> String {
    let mut keys: Vec<&String> = params.keys().collect();
    keys.sort_unstable();
    let est_len: usize = 7
        + tag.len()
        + params
            .values()
            .map(|v| match v {
                serde_json::Value::String(s) => s.len(),
                _ => 16,
            })
            .sum::<usize>();
    let mut s = String::with_capacity(est_len);
    s.push_str("zsecure");
    s.push_str(tag);
    for k in keys {
        match &params[k] {
            serde_json::Value::String(v) => s.push_str(v),
            v => s.push_str(&v.to_string()),
        }
    }
    md5_hex(&s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aes_roundtrip() {
        let key = b"0123456789abcdef0123456789abcdef";
        let ct = encode_aes(key, r#"{"hello":"zalo"}"#).unwrap();
        assert_eq!(decode_aes(key, &ct).unwrap(), r#"{"hello":"zalo"}"#);
    }

    #[test]
    fn aes_is_deterministic_zero_iv() {
        let key = b"0123456789abcdef0123456789abcdef";
        assert_eq!(
            encode_aes(key, "abc").unwrap(),
            encode_aes(key, "abc").unwrap()
        );
    }

    #[test]
    fn aes_matches_crypto_js_shape() {
        let key = [0u8; 32];
        let ct = encode_aes(&key, "zalo").unwrap();
        assert_eq!(decode_aes(&key, &ct).unwrap(), "zalo");
        assert_eq!(ct.len(), 24);
    }

    #[test]
    fn md5_matches_known_vector() {
        assert_eq!(md5_hex("abc"), "900150983cd24fb0d6963f7d28e17f72");
    }

    #[test]
    fn signkey_sorts_keys() {
        let mut m = serde_json::Map::new();
        m.insert("b".into(), serde_json::json!("2"));
        m.insert("a".into(), serde_json::json!("1"));
        assert_eq!(sign_key("10053", &m), md5_hex("zsecure1005312"));
    }

    #[test]
    fn secret_key_base64_decodes() {
        let k = parse_secret_key("MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=");
        assert_eq!(k.len(), 32);
        assert_eq!(&k[..3], b"012");
    }
}
