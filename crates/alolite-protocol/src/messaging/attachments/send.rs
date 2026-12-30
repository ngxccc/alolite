use std::path::Path;

use anyhow::Result;
use serde_json::{json, Value};

use super::super::threads::ChatMessage;
use super::{
    format_file_size, PhotoUploadWireData, SendAckWireData, UploadChunkWireData, FILE_DONE_TIMEOUT,
};
use crate::crypto::{md5_hex, md5_hex_bytes};
use crate::registry;
use crate::session::{Session, SessionError};
use crate::wire::{
    domain_or, error_text, next_client_message_id, obj, require_login, strip_group_prefix, WireData,
};
use alolite_common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};

const CHUNK_SIZE: usize = 1_048_576;

struct AttachmentSendContext<'a> {
    file_host: String,
    clean_target: &'a str,
    is_group: bool,
    target_type: u8,
    file_path: &'a Path,
    file_name: String,
    ext: String,
    caption: &'a str,
    client_id: u64,
    total_size: u64,
    total_chunks: usize,
    file_bytes: Vec<u8>,
}

pub async fn send_attachment(
    s: &Session,
    to_id: &str,
    is_group: bool,
    file_path: &Path,
    caption: &str,
) -> Result<ChatMessage> {
    send_attachment_with_name(s, to_id, is_group, file_path, caption, None).await
}

pub async fn send_attachment_with_name(
    s: &Session,
    to_id: &str,
    is_group: bool,
    file_path: &Path,
    caption: &str,
    file_name_override: Option<&str>,
) -> Result<ChatMessage> {
    require_login(s)?;
    let file_name = file_name_override
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| {
            file_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("attachment.bin")
                .to_string()
        });
    let ext = file_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let is_image = matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp"
    );
    let path_owned = file_path.to_path_buf();
    let (file_bytes, image_dims) = tokio::task::spawn_blocking(move || {
        let bytes = std::fs::read(&path_owned)?;
        let dims = if is_image {
            crate::media_util::probe_image_dimensions(&bytes)
        } else {
            None
        };
        Ok::<_, anyhow::Error>((bytes, dims))
    })
    .await
    .map_err(|err| anyhow::anyhow!("attachment read task failed: {err}"))??;
    if file_bytes.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::AttachmentFileEmpty,
            "attachment file is empty (0 bytes)",
        )
        .into());
    }

    let clean_target = if is_group {
        strip_group_prefix(to_id)
    } else {
        to_id
    };
    let total_size = file_bytes.len() as u64;
    let total_chunks = file_bytes.len().div_ceil(CHUNK_SIZE).max(1);
    let ctx = AttachmentSendContext {
        file_host: domain_or(&s.domains.file, crate::endpoints::FILE_FALLBACK_HOST).to_string(),
        clean_target,
        is_group,
        target_type: if is_group { 11 } else { 2 },
        file_path,
        file_name,
        ext,
        caption,
        client_id: next_client_message_id(),
        total_size,
        total_chunks,
        file_bytes,
    };

    if is_image {
        send_image_attachment(s, &ctx, image_dims.unwrap_or((800, 600))).await
    } else {
        send_file_attachment(s, &ctx).await
    }
}

async fn upload_image_chunks(
    s: &Session,
    ctx: &AttachmentSendContext<'_>,
    mime: &str,
) -> Result<Value> {
    let upload_ep = if ctx.is_group {
        "/api/group/photo_original/upload"
    } else {
        "/api/message/photo_original/upload"
    };

    let mut last_up_dec = Value::Null;
    for (idx, chunk) in ctx.file_bytes.chunks(CHUNK_SIZE).enumerate() {
        let chunk_id = idx + 1;
        let mut m = serde_json::Map::new();
        m.insert("totalChunk".into(), json!(ctx.total_chunks));
        m.insert("fileName".into(), json!(ctx.file_name));
        m.insert("clientId".into(), json!(ctx.client_id));
        m.insert("totalSize".into(), json!(ctx.total_size));
        m.insert("imei".into(), json!(s.imei));
        m.insert("isE2EE".into(), json!(0));
        m.insert("jxl".into(), json!(0));
        m.insert("chunkId".into(), json!(chunk_id));
        if ctx.is_group {
            m.insert("grid".into(), json!(ctx.clean_target));
        } else {
            m.insert("toid".into(), json!(ctx.clean_target));
        }
        let params = s.encoded_params(&Value::Object(m))?;
        let url = format!(
            "{}{upload_ep}?{}&params={params}&type={}",
            ctx.file_host,
            s.common_params(),
            ctx.target_type
        );
        let up_raw = s
            .post_multipart(&url, "chunkContent", &ctx.file_name, mime, chunk)
            .await?;
        last_up_dec = s.maybe_decrypt(up_raw, s.session_key_bytes()).await;
    }
    Ok(last_up_dec)
}

async fn send_image_attachment(
    s: &Session,
    ctx: &AttachmentSendContext<'_>,
    (width, height): (u32, u32),
) -> Result<ChatMessage> {
    let mime = match ctx.ext.as_str() {
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        _ => "image/jpeg",
    };

    let last_up_dec = upload_image_chunks(s, ctx, mime).await?;
    let photo = PhotoUploadWireData::from_value(last_up_dec.get("data").unwrap_or(&last_up_dec));
    let photo_id = photo.photo_id();
    let normal_url = photo.normal_url();
    let hd_url = photo.hd_url().unwrap_or_else(|| normal_url.clone());
    let thumb_url = photo.thumb_url().unwrap_or_else(|| normal_url.clone());

    let send_resp = if let Some(pid) = photo_id.filter(|_| !normal_url.is_empty()) {
        let send_spec = if ctx.is_group {
            registry::group::PHOTO_ORIGINAL_SEND
        } else {
            registry::message::PHOTO_ORIGINAL_SEND
        };
        let pid_val = pid
            .parse::<u64>()
            .map(|n| json!(n))
            .unwrap_or_else(|_| json!(pid));
        let mut send_obj = serde_json::Map::new();
        send_obj.insert("photoId".into(), pid_val);
        send_obj.insert("clientId".into(), json!(ctx.client_id));
        send_obj.insert("desc".into(), json!(ctx.caption));
        send_obj.insert("width".into(), json!(width));
        send_obj.insert("height".into(), json!(height));
        send_obj.insert("rawUrl".into(), json!(normal_url));
        send_obj.insert("hdUrl".into(), json!(hd_url));
        send_obj.insert("thumbUrl".into(), json!(thumb_url));
        send_obj.insert("oriUrl".into(), json!(normal_url));
        send_obj.insert("normalUrl".into(), json!(normal_url));
        send_obj.insert("hdSize".into(), json!(ctx.total_size));
        send_obj.insert("zsource".into(), json!(-1));
        send_obj.insert("jcp".into(), json!("{\"convertible\":true}"));
        send_obj.insert("imei".into(), json!(s.imei));
        if ctx.is_group {
            send_obj.insert("grid".into(), json!(ctx.clean_target));
            send_obj.insert("visibility".into(), json!(0));
        } else {
            send_obj.insert("toid".into(), json!(ctx.clean_target));
        }
        s.api_post(send_spec, Some(&Value::Object(send_obj)))
            .await?
    } else {
        let single_ep = if ctx.is_group {
            "/api/group/sendpt"
        } else {
            "/api/message/photo"
        };
        let mut body_obj = serde_json::Map::new();
        body_obj.insert("clientId".into(), json!(ctx.client_id));
        body_obj.insert("desc".into(), json!(ctx.caption));
        body_obj.insert("width".into(), json!(width));
        body_obj.insert("height".into(), json!(height));
        body_obj.insert("imei".into(), json!(s.imei));
        if ctx.is_group {
            body_obj.insert("grid".into(), json!(ctx.clean_target));
            body_obj.insert("visibility".into(), json!(0));
        } else {
            body_obj.insert("toid".into(), json!(ctx.clean_target));
        }
        let params = s.encoded_params(&Value::Object(body_obj))?;
        let url = format!(
            "{}{single_ep}?{}&params={params}&type={}",
            ctx.file_host,
            s.common_params(),
            ctx.target_type
        );
        let r = s
            .post_multipart(&url, "fileContent", &ctx.file_name, mime, &ctx.file_bytes)
            .await?;
        s.maybe_decrypt(r, s.session_key_bytes()).await
    };

    check_send_envelope(&send_resp)?;

    let final_thumb = if !thumb_url.is_empty() {
        thumb_url
    } else {
        format!("local://{}", ctx.file_path.display())
    };
    let final_url = if !hd_url.is_empty() {
        hd_url
    } else {
        ctx.file_path.display().to_string()
    };
    let cache_dir = s.paths.stickers_cache_dir();
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort sticker thumbnail cache write"
    )]
    {
        let _ = std::fs::create_dir_all(&cache_dir);
        let cache_key = format!("thumb_{}", md5_hex(&final_thumb));
        let _ = std::fs::write(cache_dir.join(format!("{cache_key}.png")), &ctx.file_bytes);
    }

    let msg_id = send_resp
        .get("data")
        .and_then(|d| SendAckWireData::from_value(d).msg_id())
        .unwrap_or_else(|| format!("out_{}", ctx.client_id));
    let display_text = if !ctx.caption.trim().is_empty() {
        ctx.caption.trim().to_string()
    } else {
        format!("[Hình ảnh] {}", ctx.file_name)
    };
    Ok(ChatMessage {
        id: msg_id,
        client_message_id: ctx.client_id.to_string(),
        sender: "Tôi".into(),
        text: display_text,
        time: alolite_common::clock::now_clock(),
        is_outgoing: true,
        ts: ctx.client_id as i64,
        link_url: Some(final_url),
        link_title: Some(format!(
            "{} ({width}×{height} · {})",
            ctx.file_name,
            format_file_size(ctx.total_size)
        )),
        link_desc: (!ctx.caption.trim().is_empty()).then(|| ctx.caption.trim().to_string()),
        link_thumb: Some(final_thumb),
        link_src: Some("Hình ảnh Zalo".into()),
        ..Default::default()
    })
}

async fn upload_file_chunks(
    s: &Session,
    ctx: &AttachmentSendContext<'_>,
    mime: &str,
) -> Result<Value> {
    let upload_ep = if ctx.is_group {
        "/api/group/asyncfile/upload"
    } else {
        "/api/message/asyncfile/upload"
    };

    let mut last_up_dec = Value::Null;
    for (idx, chunk) in ctx.file_bytes.chunks(CHUNK_SIZE).enumerate() {
        let chunk_id = idx + 1;
        let mut m = serde_json::Map::new();
        m.insert("totalChunk".into(), json!(ctx.total_chunks));
        m.insert("fileName".into(), json!(ctx.file_name));
        m.insert("clientId".into(), json!(ctx.client_id));
        m.insert("totalSize".into(), json!(ctx.total_size));
        m.insert("imei".into(), json!(s.imei));
        m.insert("isE2EE".into(), json!(0));
        m.insert("chunkId".into(), json!(chunk_id));
        if ctx.is_group {
            m.insert("grid".into(), json!(ctx.clean_target));
        } else {
            m.insert("toid".into(), json!(ctx.clean_target));
        }
        let params = s.encoded_params(&Value::Object(m))?;
        let url = format!(
            "{}{upload_ep}?{}&params={params}&type={}",
            ctx.file_host,
            s.common_params(),
            ctx.target_type
        );
        let up_raw = s
            .post_multipart(&url, "chunkContent", &ctx.file_name, mime, chunk)
            .await
            .map_err(|e| {
                TypedCoreError::with_reason(
                    CoreErrorCode::Network,
                    CoreErrorReason::AttachmentChunkUploadFailed,
                    format!("chunk upload {chunk_id}/{} failed: {e}", ctx.total_chunks),
                )
                .with_param("chunk_id", chunk_id)
                .with_param("total_chunks", ctx.total_chunks)
            })?;
        last_up_dec = s.maybe_decrypt(up_raw, s.session_key_bytes()).await;
        check_send_envelope(&last_up_dec)?;
    }
    Ok(last_up_dec)
}

async fn send_file_attachment(s: &Session, ctx: &AttachmentSendContext<'_>) -> Result<ChatMessage> {
    let is_video = matches!(ctx.ext.as_str(), "mp4" | "mov" | "mkv" | "webm" | "avi");
    let mime = match ctx.ext.as_str() {
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "txt" | "md" | "log" => "text/plain",
        _ => "application/octet-stream",
    };
    let checksum = md5_hex_bytes(&ctx.file_bytes);
    let last_up_dec = upload_file_chunks(s, ctx, mime).await?;

    let upload = UploadChunkWireData::from_value(last_up_dec.get("data").unwrap_or(&last_up_dec));
    let file_id = upload.file_id();
    let mut file_url = upload.file_url();
    if file_url.is_empty() && s.file_done.is_listener_active() {
        if let Some(fid) = file_id.as_deref() {
            match s.file_done.wait_for(fid, FILE_DONE_TIMEOUT).await {
                Some(url) => file_url = url,
                None => alolite_common::logger::log_error(
                    "attachments::send_attachment",
                    &format!("no file_done event for fileId {fid} within {FILE_DONE_TIMEOUT:?}"),
                ),
            }
        }
    }

    let mut send_resp = if let Some(fid) = file_id {
        let msg_spec = if ctx.is_group {
            registry::group::ASYNC_FILE_MSG
        } else {
            registry::message::ASYNC_FILE_MSG
        };
        let fid_val = fid
            .parse::<u64>()
            .map(|n| json!(n))
            .unwrap_or_else(|_| json!(fid));
        let mut msg_obj = serde_json::Map::new();
        msg_obj.insert("fileId".into(), fid_val);
        if !file_url.is_empty() {
            msg_obj.insert("fileUrl".into(), json!(file_url));
        }
        msg_obj.insert("checksum".into(), json!(checksum));
        msg_obj.insert("checksumSha".into(), json!(""));
        msg_obj.insert("extension".into(), json!(ctx.ext));
        msg_obj.insert("totalSize".into(), json!(ctx.total_size));
        msg_obj.insert("fileName".into(), json!(ctx.file_name));
        msg_obj.insert("clientId".into(), json!(ctx.client_id));
        msg_obj.insert("fType".into(), json!(if is_video { 2 } else { 1 }));
        msg_obj.insert("fileCount".into(), json!(0));
        msg_obj.insert("fdata".into(), json!("{}"));
        msg_obj.insert("imei".into(), json!(s.imei));
        if ctx.is_group {
            msg_obj.insert("grid".into(), json!(ctx.clean_target));
        } else {
            msg_obj.insert("toid".into(), json!(ctx.clean_target));
        }
        s.api_post(msg_spec, Some(&Value::Object(msg_obj))).await?
    } else {
        json!({ "error_code": -1 })
    };

    if crate::wire::ErrorEnvelopeWireData::parse(&send_resp)
        .code_opt()
        .unwrap_or(-1)
        != 0
    {
        let share_ep = if ctx.is_group {
            "/api/group/sharefile_full"
        } else {
            "/api/message/sharefile_full"
        };
        let body = if ctx.is_group {
            obj(&[
                ("grid", json!(ctx.clean_target)),
                ("clientId", json!(ctx.client_id)),
            ])
        } else {
            obj(&[
                ("toid", json!(ctx.clean_target)),
                ("clientId", json!(ctx.client_id)),
            ])
        };
        let params = s.encoded_params(&body)?;
        let url = format!(
            "{}{share_ep}?{}&params={params}&type={}",
            ctx.file_host,
            s.common_params(),
            ctx.target_type
        );
        let r = s
            .post_multipart(&url, "fileContent", &ctx.file_name, mime, &ctx.file_bytes)
            .await?;
        send_resp = s.maybe_decrypt(r, s.session_key_bytes()).await;
    }

    check_send_envelope(&send_resp)?;

    let final_url = if !file_url.is_empty() {
        file_url
    } else {
        send_resp
            .get("data")
            .and_then(|d| SendAckWireData::from_value(d).file_url())
            .unwrap_or_default()
    };
    let msg_id = send_resp
        .get("data")
        .and_then(|d| SendAckWireData::from_value(d).msg_id())
        .unwrap_or_else(|| format!("out_{}", ctx.client_id));
    let kind_label = if is_video { "Video" } else { "Tập tin" };
    let display_text = if !ctx.caption.trim().is_empty() {
        ctx.caption.trim().to_string()
    } else {
        format!("[{kind_label}] {}", ctx.file_name)
    };
    Ok(ChatMessage {
        id: msg_id,
        client_message_id: ctx.client_id.to_string(),
        sender: "Tôi".into(),
        text: display_text,
        time: alolite_common::clock::now_clock(),
        is_outgoing: true,
        ts: ctx.client_id as i64,
        link_url: (!final_url.is_empty()).then_some(final_url),
        link_title: Some(format!(
            "{} ({})",
            ctx.file_name,
            format_file_size(ctx.total_size)
        )),
        link_desc: (!ctx.caption.trim().is_empty()).then(|| ctx.caption.trim().to_string()),
        link_src: Some(format!("{kind_label} Zalo")),
        ..Default::default()
    })
}

fn check_send_envelope(resp: &Value) -> Result<()> {
    let env = crate::wire::ErrorEnvelopeWireData::parse(resp);
    if let Some(code) = env.code_opt() {
        if code != 0 {
            return Err(SessionError::new(code, error_text(env.message())).into());
        }
    }
    Ok(())
}
