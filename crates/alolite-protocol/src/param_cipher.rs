use anyhow::Result;
use serde_json::{json, Map, Value};

use crate::crypto;

/// 32-byte UTF-8 AES-256 key used to derive `zcid`.
pub const PARAM_CIPHER_KEY: &[u8] = b"3FC4F0D2AB50057BCE0D90D9187A22B1";

const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";

pub fn random_hex(len: usize) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    if len == 0 {
        return String::new();
    }
    let mut bytes = vec![0u8; len.div_ceil(2)];
    #[allow(
        clippy::expect_used,
        reason = "OS CSPRNG failure is unrecoverable for cryptographic random generation"
    )]
    getrandom::fill(&mut bytes).expect("OS CSPRNG unavailable");
    let mut out = String::with_capacity(len);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        if out.len() == len {
            break;
        }
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}

fn encode_hex_upper(key: &[u8], text: &str) -> Result<String> {
    let b64 = crypto::encode_aes(key, text)?;
    use base64::{engine::general_purpose::STANDARD as B64, Engine};
    let raw = B64.decode(b64)?;
    let mut out = String::with_capacity(raw.len() * 2);
    for b in raw {
        out.push(HEX_UPPER[(b >> 4) as usize] as char);
        out.push(HEX_UPPER[(b & 0x0F) as usize] as char);
    }
    Ok(out)
}

/// Per-request encryption material; servers reject unencrypted `params=` with `18060`.
pub struct ParamCipher {
    pub zcid: String,
    pub zcid_ext: String,
    pub encrypt_key: String,
    pub enc_ver: &'static str,
}

impl ParamCipher {
    pub fn new(api_type: &str, imei: &str, first_launch_time: i64) -> Result<Self> {
        let plain = format!("{api_type},{imei},{first_launch_time}");
        let zcid = encode_hex_upper(PARAM_CIPHER_KEY, &plain)?;
        let zcid_ext = random_hex(10);
        let md5_lower = crypto::md5_hex(&zcid_ext);
        let zcid_bytes = zcid.as_bytes();
        let mut key = String::with_capacity(32);
        for &b in md5_lower.as_bytes().iter().step_by(2).take(8) {
            key.push(b.to_ascii_uppercase() as char);
        }
        for &b in zcid_bytes.iter().step_by(2).take(12) {
            key.push(b as char);
        }
        for &b in zcid_bytes.iter().skip(1).step_by(2).rev().take(12) {
            key.push(b as char);
        }

        Ok(Self {
            zcid,
            zcid_ext,
            encrypt_key: key,
            enc_ver: "v2",
        })
    }

    pub fn params(&self) -> Value {
        json!({
            "zcid": self.zcid,
            "zcid_ext": self.zcid_ext,
            "enc_ver": self.enc_ver,
        })
    }

    pub fn encrypt_payload(&self, payload: &Value) -> Result<String> {
        crypto::encode_aes(self.encrypt_key.as_bytes(), &payload.to_string())
    }

    /// Signs `{client_version, enc_ver, params, type, zcid, zcid_ext}`; extra query keys
    /// appended later (e.g. `ref`, `nretry`) must stay excluded from `signkey`.
    pub fn build_body(
        &self,
        api_type: &str,
        api_version: &str,
        payload: &Value,
        tag: &str,
    ) -> Result<Value> {
        let encrypted = self.encrypt_payload(payload)?;

        let mut m = Map::with_capacity(7);
        m.insert("zcid".into(), Value::String(self.zcid.clone()));
        m.insert("zcid_ext".into(), Value::String(self.zcid_ext.clone()));
        m.insert("enc_ver".into(), Value::String(self.enc_ver.to_string()));
        m.insert("params".into(), Value::String(encrypted));
        m.insert("type".into(), Value::String(api_type.to_string()));
        m.insert(
            "client_version".into(),
            Value::String(api_version.to_string()),
        );

        let sig = crypto::sign_key(tag, &m);
        m.insert("signkey".into(), Value::String(sig));
        Ok(Value::Object(m))
    }

    /// Same key decrypts both outbound `params` and response `data` (zero IV); no separate `enk` param exists.
    pub fn key(&self) -> &str {
        &self.encrypt_key
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zcid_is_aes_hex_upper() {
        let p = ParamCipher::new("30", "abc", 1000).unwrap();
        assert_eq!(p.zcid.len() % 32, 0);
        assert!(!p.zcid.is_empty());
        assert!(p
            .zcid
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_lowercase()));
    }

    #[test]
    fn encrypt_key_is_32_chars() {
        let p = ParamCipher::new("30", "abc", 1000).unwrap();
        assert_eq!(p.encrypt_key.chars().count(), 32);
    }

    #[test]
    fn payload_roundtrips_with_encrypt_key() {
        let p = ParamCipher::new("30", "abc", 1000).unwrap();
        let payload = json!({"phone_num": "0123"});
        let ct = p.encrypt_payload(&payload).unwrap();
        let pt = crypto::decode_aes(p.encrypt_key.as_bytes(), &ct).unwrap();
        assert_eq!(pt, payload.to_string());
    }

    #[test]
    fn body_carries_v2_markers() {
        let p = ParamCipher::new("30", "abc", 1000).unwrap();
        let b = p
            .build_body("30", "693", &json!({"a": 1}), "loginbypasswv2")
            .unwrap();
        assert_eq!(b["enc_ver"], "v2");
        assert_eq!(b["type"], "30");
        assert_eq!(b["client_version"], "693");
        assert!(b["signkey"].as_str().unwrap().len() == 32);
        assert!(b.get("params").is_some());
    }

    #[test]
    fn signkey_matches_js_semantics() {
        let mut m = serde_json::Map::new();
        m.insert("zcid".into(), json!("A"));
        m.insert("enc_ver".into(), json!("v2"));
        m.insert("type".into(), json!("30"));
        m.insert("params".into(), json!("P"));
        m.insert("client_version".into(), json!("693"));
        m.insert("zcid_ext".into(), json!("B"));
        let expect = crypto::md5_hex("zsecureTAG693v2P30AB");
        assert_eq!(crypto::sign_key("TAG", &m), expect);
    }

    #[test]
    fn random_hex_length() {
        assert_eq!(random_hex(0), "");
        assert_eq!(random_hex(1).len(), 1);
        assert_eq!(random_hex(10).len(), 10);
        assert!(random_hex(10)
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        assert_ne!(random_hex(32), random_hex(32));
    }

    #[test]
    fn decrypts_real_login_response() {
        const ENK: &str = "0FCB6C6570D6E640AC3600DB0FED524F";
        const DATA: &str = "/AUIVJkkEIKTFZRhudPnX2ACqczgaUoCGbNa1ghAj/LnlDAFGlXg4ph8xovT2dKOY9sodSJji03BTHxGufRR5tjZsREykolY59EYa2/5xkoPmePwPeeIF3DgDZ4CD3xlopudNCKuD1K16Kre9yIUm+j1uhXbXbnwVvrYA8UAQnpMME3tjTAle2W4HaNd8YKt";
        let pt =
            crypto::decode_aes(ENK.as_bytes(), DATA).expect("enk must decrypt the real response");
        let v: Value = serde_json::from_str(&pt).expect("decrypted payload is JSON");
        // The envelope carries the real verdict — this is what the client must read.
        assert_eq!(
            v["error_code"], 18022,
            "captured reply was Invalid Signature"
        );
        assert_eq!(v["error_message"], "Invalid Signature");
    }
}
