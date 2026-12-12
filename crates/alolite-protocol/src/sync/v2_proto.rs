use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SyncV2Keys {
    pub ik_pub: String,
    pub ik_priv: String,
    pub ek_pub: String,
    pub ek_priv: String,
}

fn fill_csprng(buf: &mut [u8]) -> Result<()> {
    getrandom::fill(buf).map_err(|err| anyhow::anyhow!("CSPRNG failure: {err}"))
}

fn csprng_hex(hex_len: usize) -> Result<String> {
    let byte_len = hex_len.div_ceil(2);
    let mut bytes = vec![0u8; byte_len];
    fill_csprng(&mut bytes)?;
    let mut hex = alolite_common::hex_lower(&bytes);
    hex.truncate(hex_len);
    Ok(hex)
}

fn generate_sync_v2_ed25519_public_key_checked(domain_tag: u8) -> Result<String> {
    use base64::Engine;
    use sha2::{Digest, Sha256};

    let mut seed = [0u8; 32];
    fill_csprng(&mut seed)?;
    let mut hasher = Sha256::new();
    hasher.update([domain_tag]);
    hasher.update(seed);
    let digest = hasher.finalize();
    let mut raw = [0u8; 33];
    raw[0] = 0x05;
    raw[1..].copy_from_slice(&digest);
    raw[1] &= 0xF8;
    raw[32] = (raw[32] & 0x7F) | 0x40;
    Ok(base64::engine::general_purpose::STANDARD.encode(raw))
}

/// Generates a 33-byte (`0x05` DJB curve prefix + 32-byte clamped key) Base64 public key for Sync V2.
#[allow(
    clippy::expect_used,
    reason = "OS CSPRNG is required for Sync V2 key generation"
)]
pub fn generate_sync_v2_ed25519_public_key(domain_tag: u8) -> String {
    generate_sync_v2_ed25519_public_key_checked(domain_tag).expect("OS CSPRNG unavailable")
}

pub fn generate_sync_v2_keys() -> Result<SyncV2Keys> {
    let ik_pub = generate_sync_v2_ed25519_public_key_checked(0xA1)?;
    let ek_pub = generate_sync_v2_ed25519_public_key_checked(0xB2)?;
    let ik_priv = csprng_hex(32)?;
    let ek_priv = csprng_hex(32)?;
    Ok(SyncV2Keys {
        ik_pub,
        ik_priv,
        ek_pub,
        ek_priv,
    })
}

#[derive(Debug, Default)]
pub struct ParsedProtoMsg {
    pub sender_id: String,
    pub client_id: u64,
    pub msg_status: i32,
    pub msg_type: i32,
    pub timestamp: u64,
    pub global_id: String,
    pub content: String,
}

#[derive(Debug, Default)]
pub struct ParsedProtoPartition {
    pub id: String,
    pub messages: Vec<ParsedProtoMsg>,
}

fn parse_vli(buf: &[u8], mut offset: usize) -> Option<(u64, usize)> {
    let mut result: u64 = 0;
    let mut shift: u32 = 0;
    while offset < buf.len() {
        let b = buf[offset];
        offset = offset.checked_add(1)?;
        let low = u64::from(b & 0x7F);
        // 64-bit protobuf varint holds at most 10 bytes, and the 10th byte can only carry bit 63 (0 or 1).
        if shift == 63 && low > 1 {
            return None;
        }
        let shifted = low.checked_shl(shift)?;
        result |= shifted;
        if (b & 0x80) == 0 {
            return Some((result, offset));
        }
        shift += 7;
        if shift >= 64 {
            return None;
        }
    }
    None
}

fn take_length_delimited(buf: &[u8], offset: usize) -> Option<(&[u8], usize)> {
    let (len_u64, start) = parse_vli(buf, offset)?;
    let len = usize::try_from(len_u64).ok()?;
    let end = start.checked_add(len)?;
    let slice = buf.get(start..end)?;
    Some((slice, end))
}

fn skip_fixed(buf: &[u8], offset: usize, width: usize) -> Option<usize> {
    let end = offset.checked_add(width)?;
    if end > buf.len() {
        return None;
    }
    Some(end)
}

fn parse_message(buf: &[u8]) -> Option<ParsedProtoMsg> {
    let mut msg = ParsedProtoMsg::default();
    let mut offset = 0;
    while offset < buf.len() {
        let (tag, next) = parse_vli(buf, offset)?;
        offset = next;
        let field_num = tag >> 3;
        let wire_type = tag & 0x07;
        match wire_type {
            0 => {
                let (val, next) = parse_vli(buf, offset)?;
                offset = next;
                match field_num {
                    2 => msg.client_id = val,
                    3 => msg.msg_status = val as i32,
                    4 => msg.msg_type = val as i32,
                    5 => msg.timestamp = val,
                    _ => {}
                }
            }
            2 => {
                let (bytes, next) = take_length_delimited(buf, offset)?;
                offset = next;
                match field_num {
                    1 => msg.sender_id = String::from_utf8_lossy(bytes).into_owned(),
                    6 => msg.global_id = String::from_utf8_lossy(bytes).into_owned(),
                    7 => msg.content = String::from_utf8_lossy(bytes).into_owned(),
                    _ => {}
                }
            }
            1 => offset = skip_fixed(buf, offset, 8)?,
            5 => offset = skip_fixed(buf, offset, 4)?,
            _ => return None,
        }
    }
    Some(msg)
}

fn parse_partition(buf: &[u8]) -> Option<ParsedProtoPartition> {
    let mut part = ParsedProtoPartition::default();
    let mut offset = 0;
    while offset < buf.len() {
        let (tag, next) = parse_vli(buf, offset)?;
        offset = next;
        let field_num = tag >> 3;
        let wire_type = tag & 0x07;
        match (field_num, wire_type) {
            (1, 2) => {
                let (bytes, next) = take_length_delimited(buf, offset)?;
                part.id = String::from_utf8_lossy(bytes).into_owned();
                offset = next;
            }
            (2, 2) => {
                let (bytes, next) = take_length_delimited(buf, offset)?;
                if let Some(m) = parse_message(bytes) {
                    part.messages.push(m);
                }
                offset = next;
            }
            (_, 0) => {
                let (_, next) = parse_vli(buf, offset)?;
                offset = next;
            }
            (_, 2) => {
                let (_, next) = take_length_delimited(buf, offset)?;
                offset = next;
            }
            (_, 1) => offset = skip_fixed(buf, offset, 8)?,
            (_, 5) => offset = skip_fixed(buf, offset, 4)?,
            _ => return None,
        }
    }
    Some(part)
}

pub fn parse_sync_chunk(buf: &[u8]) -> Option<Vec<ParsedProtoPartition>> {
    let mut parts = Vec::new();
    let mut offset = 0;
    while offset < buf.len() {
        let (tag, next) = parse_vli(buf, offset)?;
        offset = next;
        let field_num = tag >> 3;
        let wire_type = tag & 0x07;
        match (field_num, wire_type) {
            (2, 2) => {
                let (bytes, next) = take_length_delimited(buf, offset)?;
                if let Some(p) = parse_partition(bytes) {
                    parts.push(p);
                }
                offset = next;
            }
            (_, 0) => {
                let (_, next) = parse_vli(buf, offset)?;
                offset = next;
            }
            (_, 2) => {
                let (_, next) = take_length_delimited(buf, offset)?;
                offset = next;
            }
            (_, 1) => offset = skip_fixed(buf, offset, 8)?,
            (_, 5) => offset = skip_fixed(buf, offset, 4)?,
            _ => return None,
        }
    }
    Some(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generate_sync_v2_ed25519_public_key_produces_33_byte_djb_curve_key() {
        use base64::Engine;
        let ik = generate_sync_v2_ed25519_public_key(0xA1);
        let ek = generate_sync_v2_ed25519_public_key(0xB2);
        assert_ne!(ik, ek);
        assert!(ik.starts_with('B'));
        let raw = base64::engine::general_purpose::STANDARD
            .decode(&ik)
            .unwrap();
        assert_eq!(raw.len(), 33);
        assert_eq!(raw[0], 0x05);
    }

    #[test]
    fn parse_vli_rejects_overlong_and_overflowing_varints() {
        // Max valid u64 varint: nine 0xFF bytes followed by 0x01.
        let max_u64 = [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01];
        assert_eq!(parse_vli(&max_u64, 0), Some((u64::MAX, 10)));

        // 10th byte > 1 overflows u64 and must be rejected.
        let overflow_10th = [0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x02];
        assert_eq!(parse_vli(&overflow_10th, 0), None);

        // 11-byte varint must be rejected.
        let overlong = [0x80; 11];
        assert_eq!(parse_vli(&overlong, 0), None);
    }

    #[test]
    fn parse_sync_chunk_rejects_overflowing_lengths_and_truncated_fixed_fields() {
        // Field 3, wire_type 2 (unknown length-delimited) with len = u64::MAX.
        let mut huge_len = vec![(3 << 3) | 2];
        huge_len.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01]);
        assert!(parse_sync_chunk(&huge_len).is_none());

        // Truncated fixed64 in parse_message (field 1, wire_type 1, only 3 bytes).
        assert!(parse_message(&[(1 << 3) | 1, 0, 0, 0]).is_none());
        // Truncated fixed32 in parse_message (field 1, wire_type 5, only 2 bytes).
        assert!(parse_message(&[(1 << 3) | 5, 0, 0]).is_none());
    }

    #[test]
    fn generate_sync_v2_keys_produces_distinct_csprng_material() {
        let a = generate_sync_v2_keys().unwrap();
        let b = generate_sync_v2_keys().unwrap();
        assert_eq!(a.ik_priv.len(), 32);
        assert_eq!(a.ek_priv.len(), 32);
        assert_ne!(a.ik_priv, b.ik_priv);
        assert_ne!(a.ek_priv, b.ek_priv);
        assert_ne!(a.ik_pub, b.ik_pub);
    }
}
