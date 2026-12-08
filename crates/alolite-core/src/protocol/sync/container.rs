use anyhow::Result;

use super::v2_proto::{parse_sync_chunk, ParsedProtoPartition};
use super::zdb4::decrypt_and_unpack_zdb4_container;
use super::SyncState;
use crate::common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};
use crate::protocol::session::{Session, ZALO_UA};

#[derive(Debug)]
pub struct DownloadedBackup {
    pub entries: Vec<(String, Vec<u8>)>,
    pub pub_key_b64: String,
}

pub async fn fetch_mobile_backup_container(
    s: &Session,
    sync_state: &SyncState,
    url: &str,
    encrypted_key: &str,
) -> Result<DownloadedBackup> {
    use base64::Engine;

    if url.is_empty() {
        anyhow::bail!("empty backup url");
    }
    if encrypted_key.is_empty() {
        anyhow::bail!("encrypted_key is empty");
    }

    let (priv_key, pub_key_b64) = sync_state.get_sync_keys().ok_or_else(|| {
        TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::SyncKeysMissing,
            "missing RSA keypair for active sync session",
        )
    })?;

    let my_uid = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
    let sek = s.zpw_sek.clone().unwrap_or_default();
    let cookie_hdr = format!("zpw_sek={sek}; zpw_uin={my_uid}");

    let resp = s
        .http
        .get(url)
        .header("Cookie", cookie_hdr)
        .header("User-Agent", ZALO_UA)
        .send()
        .await?;

    if !resp.status().is_success() {
        anyhow::bail!("failed to download backup: HTTP {}", resp.status());
    }
    let crypt_data = resp.bytes().await?.to_vec();
    let enc_key_owned = encrypted_key.to_string();

    let entries = tokio::task::spawn_blocking(move || -> Result<Vec<(String, Vec<u8>)>> {
        let enc_bytes = base64::engine::general_purpose::STANDARD.decode(enc_key_owned.trim())?;
        let raw_key = priv_key.pkcs1v15_decrypt(&enc_bytes)?;
        decrypt_and_unpack_zdb4_container(&crypt_data, &raw_key)
    })
    .await??;

    Ok(DownloadedBackup {
        entries,
        pub_key_b64,
    })
}

pub async fn fetch_sync_v2_meta(s: &Session, url: &str) -> Result<()> {
    let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
    let sek = s.zpw_sek.clone().unwrap_or_default();
    let cookie_hdr = format!("zpw_sek={sek}; zpw_uin={uin}");

    let resp = s
        .http
        .get(url)
        .header("Cookie", cookie_hdr)
        .header("User-Agent", ZALO_UA)
        .send()
        .await?;

    if !resp.status().is_success() {
        anyhow::bail!("failed to download v2 meta: HTTP {}", resp.status());
    }
    let _bytes = resp.bytes().await?;
    Ok(())
}

pub async fn fetch_sync_v2_messages(s: &Session, url: &str) -> Result<Vec<ParsedProtoPartition>> {
    let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
    let sek = s.zpw_sek.clone().unwrap_or_default();
    let cookie_hdr = format!("zpw_sek={sek}; zpw_uin={uin}");

    let resp = s
        .http
        .get(url)
        .header("Cookie", cookie_hdr)
        .header("User-Agent", ZALO_UA)
        .send()
        .await?;

    if !resp.status().is_success() {
        anyhow::bail!("failed to download v2 messages: HTTP {}", resp.status());
    }

    let bytes = resp.bytes().await?;
    let decompressed = zstd::decode_all(std::io::Cursor::new(&bytes)).map_err(|err| {
        TypedCoreError::with_reason(
            CoreErrorCode::Protocol,
            CoreErrorReason::SyncContainerDecompressFailed,
            format!("Sync v2 container decompression failed (zprotoSync2): {err}"),
        )
    })?;
    parse_sync_chunk(&decompressed).ok_or_else(|| {
        TypedCoreError::with_reason(
            CoreErrorCode::Protocol,
            CoreErrorReason::SyncChunkDecodeFailed,
            "failed to decode SyncChunk payload from Sync v2 container",
        )
        .into()
    })
}
