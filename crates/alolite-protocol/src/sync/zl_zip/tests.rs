//! Unit tests and test fixtures for `zl_zip`.

use std::io::{self, Read};
use std::path::Path;

use aes::Aes256;
use cbc::cipher::{block_padding::Pkcs7, BlockModeEncrypt, KeyIvInit};
use md5::Md5;
use sha2::{Digest, Sha256};

use super::crypto::AES_BLOCK_SIZE;
use super::tar::{tar_padding, TAR_BLOCK_SIZE};
use super::*;
use crate::auth::login::LoginConfigWireData;
use crate::wire::WireData;

#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]
pub(crate) mod test_support {
    use super::*;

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

#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]
mod cases {
    use super::test_support::*;
    use super::*;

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
