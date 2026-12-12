use anyhow::Result;

use super::v2_proto::{parse_sync_chunk, ParsedProtoPartition};
use super::zdb4::decrypt_and_unpack_zdb4_container;
use super::SyncState;
use crate::common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};
use std::io::Read;

use crate::protocol::session::{Session, ZALO_UA};

const MAX_SYNC_CONTAINER_BYTES: usize = 128 * 1024 * 1024;
const MAX_SYNC_V2_DECOMPRESSED_BYTES: usize = 128 * 1024 * 1024;

async fn read_bounded_response(mut resp: reqwest::Response, max_bytes: usize) -> Result<Vec<u8>> {
    if let Some(len) = resp.content_length() {
        if len > max_bytes as u64 {
            anyhow::bail!("sync container exceeds size limit ({len} > {max_bytes} bytes)");
        }
    }
    let mut out = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        if out.len().saturating_add(chunk.len()) > max_bytes {
            anyhow::bail!("sync container exceeded size limit ({max_bytes} bytes)");
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

fn ensure_trusted_sync_url(url: &str) -> Result<()> {
    if !crate::endpoints::is_zalo_cookie_host(url) {
        anyhow::bail!("refusing to send Zalo session cookies to untrusted sync host");
    }
    Ok(())
}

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

    ensure_trusted_sync_url(url)?;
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
    let crypt_data = read_bounded_response(resp, MAX_SYNC_CONTAINER_BYTES).await?;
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
    ensure_trusted_sync_url(url)?;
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
    let _bytes = read_bounded_response(resp, MAX_SYNC_CONTAINER_BYTES).await?;
    Ok(())
}

pub async fn fetch_sync_v2_messages(s: &Session, url: &str) -> Result<Vec<ParsedProtoPartition>> {
    ensure_trusted_sync_url(url)?;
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

    let bytes = read_bounded_response(resp, MAX_SYNC_CONTAINER_BYTES).await?;
    let decoder =
        zstd::stream::read::Decoder::new(std::io::Cursor::new(&bytes)).map_err(|err| {
            TypedCoreError::with_reason(
                CoreErrorCode::Protocol,
                CoreErrorReason::SyncContainerDecompressFailed,
                format!("Sync v2 container decompression init failed (zprotoSync2): {err}"),
            )
        })?;
    let mut decompressed = Vec::new();
    decoder
        .take((MAX_SYNC_V2_DECOMPRESSED_BYTES + 1) as u64)
        .read_to_end(&mut decompressed)
        .map_err(|err| {
            TypedCoreError::with_reason(
                CoreErrorCode::Protocol,
                CoreErrorReason::SyncContainerDecompressFailed,
                format!("Sync v2 container decompression failed (zprotoSync2): {err}"),
            )
        })?;
    if decompressed.len() > MAX_SYNC_V2_DECOMPRESSED_BYTES {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::Protocol,
            CoreErrorReason::SyncContainerDecompressFailed,
            "Sync v2 decompressed payload exceeds maximum size limit",
        )
        .into());
    }
    parse_sync_chunk(&decompressed).ok_or_else(|| {
        TypedCoreError::with_reason(
            CoreErrorCode::Protocol,
            CoreErrorReason::SyncChunkDecodeFailed,
            "failed to decode SyncChunk payload from Sync v2 container",
        )
        .into()
    })
}
