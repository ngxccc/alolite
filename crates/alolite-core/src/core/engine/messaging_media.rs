use std::path::PathBuf;
use std::sync::Arc;

use super::CoreEngine;
use crate::core::events::CoreEvent;
use alolite_common::clock::unix_now;
use alolite_protocol::messaging::gifs::{
    send_gif_bytes_chunked_with_meta, send_gif_with_client_id, MAX_EXTERNAL_GIF_BYTES,
};
use std::time::Duration;

use alolite_protocol::messaging::send::send_typing_indicator;
use alolite_protocol::messaging::stickers::send_sticker_with_client_id;
use alolite_protocol::messaging::unread::{send_seen_v2_with_meta, SeenMessageMeta};
use alolite_protocol::messaging::GifItem;
use alolite_protocol::session::SessionStatus;
use alolite_protocol::wire::next_client_message_id;

use super::messaging::{format_messaging_error, send_failed_event};

impl CoreEngine {
    pub async fn send_sticker(
        self: &Arc<Self>,
        to_id: String,
        sticker_id: u64,
        cate_id: u64,
        sticker_type: u32,
        is_group: bool,
    ) {
        let (s, start_uin, start_epoch) = self.session_rpc_context();
        let client_id = next_client_message_id();
        let res = send_sticker_with_client_id(
            &s,
            &to_id,
            sticker_id,
            cate_id,
            sticker_type,
            is_group,
            client_id,
        )
        .await;
        if !self.store.matches_account_epoch(&start_uin, start_epoch) {
            return;
        }
        match res {
            Ok(receipt) => {
                self.emit(CoreEvent::StickerSent {
                    client_message_id: client_id.to_string(),
                    thread_id: to_id,
                    msg_id: receipt.msg_id,
                    sticker_id,
                    cate_id,
                    sticker_type,
                });
            }
            Err(e) => {
                alolite_common::logger::log_error("core::send_sticker", &e.to_string());
                self.emit(send_failed_event(
                    to_id,
                    String::new(),
                    format_messaging_error("Không thể gửi nhãn dán", &e),
                    Some(&e),
                ));
                let _ = self
                    .handle_rpc_expiry_if_needed(
                        &start_uin,
                        start_epoch,
                        &e,
                        "Không thể gửi nhãn dán vì phiên zpw_sek đã hết hạn",
                    )
                    .await;
            }
        }
    }

    pub async fn send_gif(self: &Arc<Self>, to_id: String, gif: GifItem, is_group: bool) {
        let (s, start_uin, start_epoch) = self.session_rpc_context();
        let client_id = next_client_message_id();
        let res = send_gif_with_client_id(&s, &to_id, &gif, is_group, client_id).await;
        if !self.store.matches_account_epoch(&start_uin, start_epoch) {
            return;
        }
        match res {
            Ok(receipt) => {
                self.emit(CoreEvent::GifSent {
                    client_message_id: client_id.to_string(),
                    thread_id: to_id,
                    msg_id: receipt.msg_id,
                    gif,
                });
            }
            Err(e) => {
                let err_s = e.to_string();
                alolite_common::logger::log_error("core::send_gif", &err_s);
                let user_err = if SessionStatus::from_error(&e) == SessionStatus::Expired {
                    "Phiên đăng nhập đã hết hạn, không thể gửi GIF.".to_string()
                } else {
                    "Không thể gửi GIF. Vui lòng thử lại.".to_string()
                };
                self.emit(CoreEvent::SendFailed {
                    thread_id: to_id,
                    text: String::new(),
                    error: user_err,

                    reason: None,
                    params: None,
                });
                let _ = self
                    .handle_rpc_expiry_if_needed(
                        &start_uin,
                        start_epoch,
                        &e,
                        "Không thể gửi GIF vì phiên zpw_sek đã hết hạn",
                    )
                    .await;
            }
        }
    }

    pub async fn send_attachment_file(
        &self,
        to_id: String,
        is_group: bool,
        path: PathBuf,
        caption: String,
    ) {
        let start_epoch = self.store.current_epoch();
        let fname = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("tập tin")
            .to_string();
        self.emit(CoreEvent::StatusUpdate(format!(
            "⏳ Đang tải lên và gửi '{fname}'…"
        )));
        let is_gif_file = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("gif"));
        if is_gif_file && caption.trim().is_empty() {
            let read_path = path.clone();
            let bytes_res = tokio::task::spawn_blocking(move || std::fs::read(&read_path))
                .await
                .map_err(|e| anyhow::anyhow!(e))
                .and_then(|r| r.map_err(anyhow::Error::from));
            let gif_bytes = match bytes_res {
                Ok(b) if b.is_empty() => {
                    self.emit(CoreEvent::SendFailed {
                        thread_id: to_id,
                        text: caption,
                        error: format!("Lỗi gửi '{fname}': Tệp GIF rỗng (0 byte)"),

                        reason: None,
                        params: None,
                    });
                    return;
                }
                Ok(b) if b.len() > MAX_EXTERNAL_GIF_BYTES => {
                    self.emit(CoreEvent::SendFailed {
                        thread_id: to_id,
                        text: caption,
                        error: format!("Lỗi gửi '{fname}': Tệp GIF vượt quá giới hạn 15 MB"),

                        reason: None,
                        params: None,
                    });
                    return;
                }
                Ok(b) => b,
                Err(e) => {
                    let err_s = e.to_string();
                    alolite_common::logger::log_error("core::send_local_gif", &err_s);
                    self.emit(CoreEvent::SendFailed {
                        thread_id: to_id,
                        text: caption,
                        error: format!("Lỗi đọc '{fname}': {err_s}"),

                        reason: None,
                        params: None,
                    });
                    return;
                }
            };
            let s = self.session_snapshot();
            let client_id = next_client_message_id();
            let res = send_gif_bytes_chunked_with_meta(
                &s,
                &to_id,
                &gif_bytes,
                &fname,
                (0, 0),
                is_group,
                client_id,
            )
            .await;
            if self.store.current_epoch() != start_epoch {
                return;
            }
            match res {
                Ok(uploaded) => {
                    self.emit(CoreEvent::GifSent {
                        client_message_id: client_id.to_string(),
                        thread_id: to_id,
                        msg_id: uploaded.receipt.msg_id,
                        gif: GifItem {
                            id: format!("local_{client_id}"),
                            url: uploaded.thumb_url.clone(),
                            thumb_url: uploaded.thumb_url,
                            width: uploaded.width,
                            height: uploaded.height,
                        },
                    });
                }
                Err(e) => {
                    alolite_common::logger::log_error("core::send_local_gif", &e.to_string());
                    self.emit(send_failed_event(
                        to_id,
                        caption,
                        format_messaging_error(&format!("Không thể gửi GIF '{fname}'"), &e),
                        Some(&e),
                    ));
                }
            }
            return;
        }
        let s = self.session_snapshot();
        let anon_name = self
            .settings()
            .anonymise_file_names
            .then(|| alolite_protocol::messaging::attachments::anonymise_file_name(&fname));
        let res = alolite_protocol::messaging::attachments::send_attachment_with_name(
            &s,
            &to_id,
            is_group,
            &path,
            &caption,
            anon_name.as_deref(),
        )
        .await;
        if self.store.current_epoch() != start_epoch {
            return;
        }
        match res {
            Ok(cm) => {
                self.emit(CoreEvent::AttachmentSent {
                    thread_id: to_id,
                    msg: cm,
                });
            }
            Err(e) => {
                alolite_common::logger::log_error("core::send_attachment", &e.to_string());
                self.emit(send_failed_event(
                    to_id,
                    caption,
                    format_messaging_error(&format!("Không thể gửi '{fname}'"), &e),
                    Some(&e),
                ));
            }
        }
    }

    pub async fn send_typing(&self, thread_id: &str, is_group: bool) {
        let s = self.session_snapshot();
        if let Err(err) = send_typing_indicator(&s, thread_id, is_group).await {
            alolite_common::logger::log_error(
                "messaging",
                &format!("send_typing_indicator: {err}"),
            );
        }
    }

    pub async fn send_react_seen(
        &self,
        thread_id: &str,
        is_group: bool,
        reaction_ids: Vec<String>,
    ) {
        let mut max_id: Option<&str> = None;
        for id in &reaction_ids {
            let trimmed = id.trim();
            if trimmed.is_empty() {
                continue;
            }
            if max_id.is_none_or(|cur| {
                alolite_protocol::messaging::unread::compare_ids(trimmed, cur)
                    .is_some_and(|ord| ord.is_gt())
            }) {
                max_id = Some(trimmed);
            }
        }
        if let Some(point) = max_id {
            self.store
                .mark_thread_reactions_seen(thread_id, point)
                .await;
        }
        let s = self.session_snapshot();
        match alolite_protocol::messaging::reactions::send_react_seen(
            &s,
            thread_id,
            is_group,
            &reaction_ids,
        )
        .await
        {
            Ok(alolite_protocol::messaging::reactions::ReactSeenOutcome::Ack) => {}
            Ok(outcome) => {
                alolite_common::logger::log_error(
                    "messaging",
                    &format!("send_react_seen rejected: {outcome:?}"),
                );
            }
            Err(err) => {
                alolite_common::logger::log_error("messaging", &format!("send_react_seen: {err}"));
            }
        }
    }

    pub async fn send_seen(&self, thread_id: &str, is_group: bool, last_msg_id: &str) {
        self.store.mark_thread_seen(thread_id, last_msg_id).await;
        let last_seen_id = (!last_msg_id.trim().is_empty()).then(|| last_msg_id.trim().to_string());
        self.emit(CoreEvent::ThreadReadStateChanged {
            thread_id: thread_id.to_string(),
            last_seen_id,
            marked_unread: false,
        });
        let meta = self.store.get_message_by_id(last_msg_id).await.map(|sm| {
            SeenMessageMeta::from_stored(&sm.msg_type, &sm.sender_id, sm.ts, &sm.raw_json)
        });
        let s = self.session_snapshot();
        let has_meta = meta.is_some();
        match send_seen_v2_with_meta(&s, thread_id, is_group, last_msg_id, meta.as_ref()).await {
            Ok(ack) if !ack.is_ok() => {
                alolite_common::logger::log_tag(
                    "messaging",
                    alolite_common::logger::LogLevel::Warn,
                    &format!(
                        "send_seen_v2 rejected (thread={thread_id}, msg={last_msg_id}, meta={has_meta}): error_code={:?} msg={:?}",
                        ack.error_code, ack.error_message
                    ),
                );
            }
            Ok(_) => {}
            Err(err) => {
                alolite_common::logger::log_error("messaging", &format!("send_seen_v2: {err}"));
            }
        }
    }

    pub async fn send_attachment_bytes(
        &self,
        to_id: String,
        is_group: bool,
        file_name: String,
        bytes: Vec<u8>,
        caption: String,
    ) {
        let sanitized: String = file_name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let safe_name = if sanitized.is_empty() {
            format!("upload_{}.png", unix_now())
        } else {
            sanitized
        };
        let write_res = tokio::task::spawn_blocking(move || {
            let temp_dir = alolite_storage::PrivateTempDir::new("alolite_up")?;
            let temp_path = temp_dir.write_private_file(&safe_name, &bytes)?;
            Ok::<_, anyhow::Error>((temp_dir, temp_path))
        })
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))
        .and_then(|r| r);
        let (temp_dir, temp_path) = match write_res {
            Ok(pair) => pair,
            Err(e) => {
                self.emit(CoreEvent::SendFailed {
                    thread_id: to_id,
                    text: caption,
                    error: format!("Không thể lưu tệp tạm: {e}"),

                    reason: None,
                    params: None,
                });
                return;
            }
        };
        self.send_attachment_file(to_id, is_group, temp_path, caption)
            .await;
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort off-thread cleanup of private temporary upload dir"
        )]
        let _ = tokio::task::spawn_blocking(move || drop(temp_dir)).await;
    }
}

/// Hard upper bound for `scanURL` network checks so slow/offline links never block opening.
pub(super) const SCAN_URL_TIMEOUT: Duration = Duration::from_millis(2500);

impl CoreEngine {}
