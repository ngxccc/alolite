use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;

use super::CoreEngine;
use crate::core::events::CoreEvent;
use crate::core::ipc::CoreErrorDto;
use alolite_common::clock::unix_now;
use alolite_protocol::messaging::gifs::{
    send_gif_bytes_chunked_with_meta, send_gif_with_client_id, MAX_EXTERNAL_GIF_BYTES,
};
use std::future::Future;
use std::time::Duration;

use alolite_protocol::messaging::links::{
    extract_first_url, is_valid_open_url, normalize_scan_url, parse_link_metadata, scan_url,
    send_link_message_with_mentions, UrlSafetyCheckResult, UrlSafetyVerdict,
};
use alolite_protocol::messaging::model::mentions_to_wire_value;
use alolite_protocol::messaging::reactions::send_reaction;
use alolite_protocol::messaging::send::{
    delete_message, forward_message_with_client_id, recall_message,
    send_group_message_with_client_id, send_group_message_with_mentions,
    send_message_with_client_id, send_quote_message_with_mentions, send_typing_indicator,
    MessageDeleteTarget,
};
use alolite_protocol::messaging::stickers::send_sticker_with_client_id;
use alolite_protocol::messaging::unread::{send_seen_v2_with_meta, SeenMessageMeta};
use alolite_protocol::messaging::{
    ChatMessage, GifItem, LinkMetadata, OutgoingMention, WireMessageRef,
};
use alolite_protocol::session::SessionStatus;
use alolite_protocol::wire::{next_client_message_id, SendMessageReceipt};
use alolite_protocol::ActionAck;
use alolite_storage::{MessageCursor, MessagePage, StoredMessage};

fn send_failed_event(
    thread_id: String,
    text: String,
    error: String,
    err: Option<&anyhow::Error>,
) -> CoreEvent {
    let typed = err.and_then(|e| e.downcast_ref::<alolite_common::error::TypedCoreError>());
    CoreEvent::SendFailed {
        thread_id,
        text,
        error,
        reason: typed.and_then(|t| t.reason),
        params: typed.and_then(|t| t.normalized_params()),
    }
}

fn format_messaging_error(action_vi: &str, err: &anyhow::Error) -> String {
    if SessionStatus::from_error(err) == SessionStatus::Expired {
        return format!("{action_vi}: Phiên đăng nhập đã hết hạn.");
    }
    let raw = err.to_string();
    if super::threads::outbox::is_transient_offline_error(err)
        || crate::core::ipc::CoreErrorCode::classify_optional(&raw)
            == Some(crate::core::ipc::CoreErrorCode::Network)
    {
        return format!("{action_vi}: Không có kết nối mạng.");
    }
    format!(
        "{action_vi}: {}",
        crate::core::ipc::sanitize_user_error_message(&raw)
    )
}

impl CoreEngine {
    pub async fn get_messages_page(
        &self,
        thread_id: &str,
        cursor: Option<MessageCursor>,
        limit: usize,
    ) -> Result<MessagePage> {
        if self.is_hidden_thread_locked(thread_id) {
            anyhow::bail!("Hidden conversation is locked; PIN verification required");
        }
        self.store.messages_page(thread_id, cursor, limit).await
    }

    pub async fn get_messages(&self, thread_id: &str, limit: usize) -> Result<Vec<StoredMessage>> {
        if self.is_hidden_thread_locked(thread_id) {
            anyhow::bail!("Hidden conversation is locked; PIN verification required");
        }
        self.store.messages_for(thread_id, limit).await
    }

    pub async fn search_messages(&self, query: &str, limit: usize) -> Result<Vec<StoredMessage>> {
        let mut hits = self.store.search_messages(query, limit).await?;
        hits.retain(|m| !self.is_hidden_thread_locked(&m.thread_id));
        Ok(hits)
    }

    pub async fn send_text(
        &self,
        to_id: &str,
        text: &str,
        is_group: bool,
    ) -> Result<SendMessageReceipt> {
        let s = self.session_snapshot();
        let client_id = next_client_message_id();
        if is_group {
            send_group_message_with_client_id(&s, to_id, text, client_id).await
        } else {
            send_message_with_client_id(&s, to_id, text, client_id).await
        }
    }

    pub async fn send_message_or_link(
        self: &Arc<Self>,
        to_id: String,
        mut text: String,
        is_group: bool,
        mut mentions: Vec<OutgoingMention>,
    ) {
        if self.settings().clean_outgoing_links {
            text = alolite_common::clean_links::clean_text_urls(
                &text,
                mentions.iter_mut().map(|m| &mut m.pos),
            );
        }
        let (s, start_uin, start_epoch) = self.session_rpc_context();
        let client_id = next_client_message_id();
        if let Some(found_url) = extract_first_url(&text) {
            let meta = parse_link_metadata(&s, &found_url)
                .await
                .unwrap_or_else(|_| LinkMetadata {
                    url: found_url.clone(),
                    title: found_url.clone(),
                    desc: String::new(),
                    thumb: String::new(),
                    src: "Liên kết".into(),
                });
            if !self.store.matches_account_epoch(&start_uin, start_epoch) {
                return;
            }
            self.emit(CoreEvent::LinkPreviewReady(meta.clone()));
            let res = send_link_message_with_mentions(
                &s, &to_id, &text, &meta, is_group, &mentions, client_id,
            )
            .await;
            if !self.store.matches_account_epoch(&start_uin, start_epoch) {
                return;
            }
            match res {
                Ok(receipt) => {
                    let final_id = if receipt.msg_id.is_empty() {
                        format!("out_{client_id}")
                    } else {
                        receipt.msg_id
                    };
                    let mut wire_ref = WireMessageRef::default();
                    if is_group {
                        if let Some(m_val) = mentions_to_wire_value(&mentions) {
                            wire_ref.fields.insert("mentions".into(), m_val);
                        }
                    }
                    let msg = ChatMessage {
                        id: final_id,
                        client_message_id: client_id.to_string(),
                        wire_ref,
                        sender: "Tôi".into(),
                        text,
                        time: alolite_common::clock::now_clock(),
                        is_outgoing: true,
                        ts: unix_now() * 1000,
                        link_url: Some(meta.url),
                        link_title: (!meta.title.is_empty()).then_some(meta.title),
                        link_desc: (!meta.desc.is_empty()).then_some(meta.desc),
                        link_thumb: (!meta.thumb.is_empty()).then_some(meta.thumb),
                        link_src: (!meta.src.is_empty()).then_some(meta.src),
                        ..Default::default()
                    };
                    self.emit(CoreEvent::AttachmentSent {
                        thread_id: to_id,
                        msg,
                    });
                    return;
                }
                Err(e) => {
                    alolite_common::logger::log_error("core::send_link", &e.to_string());
                    self.emit(send_failed_event(
                        to_id,
                        text,
                        format_messaging_error("Không thể gửi tin nhắn", &e),
                        Some(&e),
                    ));
                    let _ = self
                        .handle_rpc_expiry_if_needed(
                            &start_uin,
                            start_epoch,
                            &e,
                            "Không thể gửi vì phiên zpw_sek đã hết hạn",
                        )
                        .await;
                    return;
                }
            }
        }

        let res = if is_group {
            send_group_message_with_mentions(&s, &to_id, &text, &mentions, client_id).await
        } else {
            send_message_with_client_id(&s, &to_id, &text, client_id).await
        };
        if !self.store.matches_account_epoch(&start_uin, start_epoch) {
            return;
        }
        match res {
            Ok(receipt) => {
                self.emit(CoreEvent::MessageSent {
                    client_message_id: client_id.to_string(),
                    thread_id: to_id,
                    text,
                    msg_id: receipt.msg_id,
                });
            }
            Err(e) => {
                alolite_common::logger::log_error("core::send_message", &e.to_string());
                self.emit(send_failed_event(
                    to_id.clone(),
                    text,
                    format_messaging_error("Không thể gửi tin nhắn", &e),
                    Some(&e),
                ));
                let err_str = e.to_string();
                if is_group
                    && (err_str.contains("error_code 161")
                        || err_str.contains("code 161")
                        || err_str.contains("error 161"))
                {
                    self.remove_dispersed_or_left_group(&start_uin, start_epoch, &to_id)
                        .await;
                }
                let _ = self
                    .handle_rpc_expiry_if_needed(
                        &start_uin,
                        start_epoch,
                        &e,
                        "Không thể gửi vì phiên zpw_sek đã hết hạn",
                    )
                    .await;
            }
        }
    }

    pub async fn send_quote(
        &self,
        to_id: String,
        mut text: String,
        quoted: ChatMessage,
        is_group: bool,
        mut mentions: Vec<OutgoingMention>,
    ) {
        if self.settings().clean_outgoing_links {
            text = alolite_common::clean_links::clean_text_urls(
                &text,
                mentions.iter_mut().map(|m| &mut m.pos),
            );
        }
        let s = self.session_snapshot();
        let start_epoch = self.store.current_epoch();
        let client_id = next_client_message_id();
        let res = send_quote_message_with_mentions(
            &s, &to_id, &text, &quoted, is_group, &mentions, client_id,
        )
        .await;
        if self.store.current_epoch() != start_epoch {
            return;
        }
        match res {
            Ok(receipt) => {
                self.emit(CoreEvent::QuoteSent {
                    client_message_id: client_id.to_string(),
                    thread_id: to_id,
                    text,
                    msg_id: receipt.msg_id,
                    quoted,
                });
            }
            Err(e) => {
                alolite_common::logger::log_error("core::send_quote", &e.to_string());
                self.emit(send_failed_event(
                    to_id,
                    text,
                    format_messaging_error("Không thể gửi tin nhắn trả lời", &e),
                    Some(&e),
                ));
            }
        }
    }

    pub async fn forward_message(
        &self,
        target_id: String,
        target_is_group: bool,
        msg: ChatMessage,
    ) -> std::result::Result<(), CoreErrorDto> {
        let s = self.session_snapshot();
        let start_epoch = self.store.current_epoch();
        let client_id = next_client_message_id();
        let res =
            forward_message_with_client_id(&s, &target_id, target_is_group, &msg, client_id).await;
        if self.store.current_epoch() != start_epoch {
            return Err(CoreErrorDto::with_reason(
                alolite_common::error::CoreErrorCode::NotLoggedIn,
                alolite_common::error::CoreErrorReason::SessionChanged,
                "session changed",
            ));
        }
        match res {
            Ok(receipt) if receipt.is_ok() => {
                if let Some(sid) = msg.sticker_id.filter(|v| *v > 0) {
                    self.emit(CoreEvent::StickerSent {
                        client_message_id: client_id.to_string(),
                        thread_id: target_id,
                        msg_id: receipt.msg_id,
                        sticker_id: sid,
                        cate_id: msg.sticker_cate_id.unwrap_or(0),
                        sticker_type: msg.sticker_type.unwrap_or(7),
                    });
                } else {
                    self.emit(CoreEvent::MessageSent {
                        client_message_id: client_id.to_string(),
                        thread_id: target_id,
                        text: msg.text.clone(),
                        msg_id: receipt.msg_id,
                    });
                }
                self.emit(CoreEvent::StatusUpdate("Đã chuyển tiếp tin nhắn".into()));
                Ok(())
            }
            Ok(receipt) => {
                let code = receipt.err_code().unwrap_or(0);
                let user_msg = format!("Không thể chuyển tiếp tin nhắn (mã {code}).");
                alolite_common::logger::log_error("core::forward", &format!("server error {code}"));
                self.emit(CoreEvent::SendFailed {
                    thread_id: target_id,
                    text: String::new(),
                    error: user_msg.clone(),

                    reason: None,
                    params: None,
                });
                Err(CoreErrorDto::from_error(user_msg))
            }
            Err(e) => {
                let user_msg = format_messaging_error("Không thể chuyển tiếp tin nhắn", &e);
                alolite_common::logger::log_error("core::forward", &e.to_string());
                self.emit(CoreEvent::SendFailed {
                    thread_id: target_id,
                    text: String::new(),
                    error: user_msg.clone(),

                    reason: None,
                    params: None,
                });
                if e.downcast_ref::<alolite_common::error::TypedCoreError>()
                    .is_some()
                {
                    Err(CoreErrorDto::from_anyhow(e))
                } else {
                    Err(CoreErrorDto::from_error(user_msg))
                }
            }
        }
    }

    pub async fn send_contact_card(
        &self,
        thread_id: String,
        is_group: bool,
        mut contact_card: alolite_protocol::messaging::cards::ContactCardPayload,
    ) {
        let s = self.session_snapshot();
        let start_epoch = self.store.current_epoch();
        let fallback_text = if contact_card.display_name.trim().is_empty() {
            "[Danh thiếp]".to_string()
        } else {
            format!("[Danh thiếp] {}", contact_card.display_name.trim())
        };
        let res = alolite_protocol::messaging::send::send_contact_card(
            &s,
            &thread_id,
            is_group,
            &contact_card.user_id,
            contact_card.qr_code_url.as_deref(),
            contact_card.phone.as_deref(),
        )
        .await;
        if self.store.current_epoch() != start_epoch {
            return;
        }
        match res {
            Ok((receipt, resolved_qr)) if receipt.is_ok() => {
                if !resolved_qr.is_empty() {
                    contact_card.qr_code_url = Some(resolved_qr);
                }
                let ts = i64::try_from(alolite_common::clock::now_ms()).unwrap_or(i64::MAX);
                let msg = ChatMessage {
                    kind: alolite_protocol::messaging::MessageKind::Contact,
                    id: if receipt.msg_id.is_empty() {
                        alolite_protocol::wire::next_client_message_id().to_string()
                    } else {
                        receipt.msg_id.clone()
                    },
                    sender: "Bạn".into(),
                    text: fallback_text,
                    is_outgoing: true,
                    ts,
                    rich_card: Some(
                        alolite_protocol::messaging::cards::RichCardPayload::ContactCard(
                            contact_card,
                        ),
                    ),
                    ..Default::default()
                };
                self.emit(CoreEvent::AttachmentSent { thread_id, msg });
            }
            Ok((receipt, _)) => {
                let code = receipt.err_code().unwrap_or(0);
                alolite_common::logger::log_error(
                    "core::contact_card",
                    &format!("server error {code}"),
                );
                self.emit(CoreEvent::SendFailed {
                    thread_id,
                    text: fallback_text,
                    error: format!("Không thể gửi danh thiếp (mã {code})."),

                    reason: None,
                    params: None,
                });
            }
            Err(e) => {
                alolite_common::logger::log_error("core::contact_card", &e.to_string());
                self.emit(send_failed_event(
                    thread_id,
                    fallback_text,
                    format_messaging_error("Không thể gửi danh thiếp", &e),
                    Some(&e),
                ));
            }
        }
    }

    pub async fn send_bank_card(
        &self,
        thread_id: String,
        is_group: bool,
        bank_card: alolite_protocol::messaging::cards::BankCardPayload,
    ) {
        let s = self.session_snapshot();
        let start_epoch = self.store.current_epoch();
        let fallback_text = format!("[Thẻ ngân hàng] {}", bank_card.bank_name.trim());
        let res =
            alolite_protocol::messaging::send::send_bank_card(&s, &thread_id, is_group, &bank_card)
                .await;
        if self.store.current_epoch() != start_epoch {
            return;
        }
        match res {
            Ok(receipt) if receipt.is_ok() => {
                let ts = i64::try_from(alolite_common::clock::now_ms()).unwrap_or(i64::MAX);
                let msg = ChatMessage {
                    kind: alolite_protocol::messaging::MessageKind::BankCard,
                    id: if receipt.msg_id.is_empty() {
                        alolite_protocol::wire::next_client_message_id().to_string()
                    } else {
                        receipt.msg_id.clone()
                    },
                    sender: "Bạn".into(),
                    text: fallback_text,
                    is_outgoing: true,
                    ts,
                    rich_card: Some(
                        alolite_protocol::messaging::cards::RichCardPayload::BankCard(bank_card),
                    ),
                    ..Default::default()
                };
                self.emit(CoreEvent::AttachmentSent { thread_id, msg });
            }
            Ok(receipt) => {
                let code = receipt.err_code().unwrap_or(0);
                alolite_common::logger::log_error(
                    "core::bank_card",
                    &format!("server error {code}"),
                );
                self.emit(CoreEvent::SendFailed {
                    thread_id,
                    text: fallback_text,
                    error: format!("Không thể gửi thẻ ngân hàng (mã {code})."),

                    reason: None,
                    params: None,
                });
            }
            Err(e) => {
                alolite_common::logger::log_error("core::bank_card", &e.to_string());
                self.emit(send_failed_event(
                    thread_id,
                    fallback_text,
                    format_messaging_error("Không thể gửi thẻ ngân hàng", &e),
                    Some(&e),
                ));
            }
        }
    }

    pub async fn react(&self, to_id: String, is_group: bool, msg: ChatMessage, reaction: String) {
        let s = self.session_snapshot();
        let start_epoch = self.store.current_epoch();
        let res = send_reaction(&s, &to_id, is_group, &msg, &reaction).await;
        if self.store.current_epoch() != start_epoch {
            return;
        }
        match res {
            Ok(ack) if ack.is_ok() => {
                self.store.record_reaction(&to_id, &msg.id, &reaction).await;

                self.emit(CoreEvent::Reacted {
                    thread_id: to_id,
                    msg_id: msg.id,
                    ts: msg.ts,
                    reaction,
                });
            }
            Ok(ack) => {
                let code = ack.err_code().unwrap_or(0);
                alolite_common::logger::log_error("core::react", &format!("server error {code}"));
                self.emit(CoreEvent::ReactFailed {
                    thread_id: to_id.clone(),
                    msg_id: msg.id,
                    ts: msg.ts,
                    reaction,
                });
                self.emit(CoreEvent::SendFailed {
                    thread_id: to_id,
                    text: String::new(),
                    error: format!("Không thể thả cảm xúc (mã {code})."),

                    reason: None,
                    params: None,
                });
            }
            Err(e) => {
                alolite_common::logger::log_error("core::react", &e.to_string());
                self.emit(CoreEvent::ReactFailed {
                    thread_id: to_id.clone(),
                    msg_id: msg.id,
                    ts: msg.ts,
                    reaction,
                });
                self.emit(send_failed_event(
                    to_id,
                    String::new(),
                    format_messaging_error("Không thể thả cảm xúc", &e),
                    Some(&e),
                ));
            }
        }
    }

    pub async fn delete_for_me(
        &self,
        to_id: String,
        is_group: bool,
        msg: ChatMessage,
    ) -> std::result::Result<(), CoreErrorDto> {
        self.delete_message(to_id, is_group, msg, MessageDeleteTarget::ForMe)
            .await
    }

    pub async fn delete_message(
        &self,
        to_id: String,
        is_group: bool,
        mut msg: ChatMessage,
        target: MessageDeleteTarget,
    ) -> std::result::Result<(), CoreErrorDto> {
        let local_only =
            msg.id.is_empty() || msg.id.starts_with("out_") || msg.id.starts_with("local_");
        if target == MessageDeleteTarget::GroupAdmin {
            if !is_group {
                let user_msg = "Xóa tin nhắn với quyền quản trị chỉ áp dụng cho nhóm".to_string();
                self.emit(CoreEvent::StatusUpdate(user_msg.clone()));
                return Err(CoreErrorDto::invalid_input(user_msg));
            }
            if local_only {
                let user_msg = "Không thể xóa tin nhắn chưa gửi bằng quyền quản trị".to_string();
                self.emit(CoreEvent::StatusUpdate(user_msg.clone()));
                return Err(CoreErrorDto::invalid_input(user_msg));
            }
            let msg_ts = alolite_common::clock::normalize_ts_ms(msg.ts);
            if msg_ts > 0
                && i64::try_from(alolite_common::clock::now_ms())
                    .unwrap_or(i64::MAX)
                    .saturating_sub(msg_ts)
                    > alolite_protocol::messaging::Thread::GROUP_ADMIN_DELETE_WINDOW_MS
            {
                let user_msg = "Không thể xóa tin nhắn cho mọi người sau 24 giờ".to_string();
                self.emit(CoreEvent::StatusUpdate(user_msg.clone()));
                return Err(CoreErrorDto::invalid_input(user_msg));
            }
        }

        let s = self.session_snapshot();
        let start_epoch = self.store.current_epoch();
        let aliases = super::threads::thread_id_aliases(&to_id, is_group);
        if is_group && !msg.is_outgoing {
            let has_numeric_sender = msg.sender_id.as_deref().map(str::trim).is_some_and(|u| {
                !u.is_empty() && u != "0" && u.chars().all(|c| c.is_ascii_digit())
            });
            if !has_numeric_sender {
                if let Some(uid) = self
                    .store
                    .resolve_group_sender_id(aliases.clone(), msg.id.clone(), msg.sender.clone())
                    .await
                {
                    msg.sender_id = Some(uid);
                }
            }
        }
        let res = if local_only {
            Ok(ActionAck::ok())
        } else {
            delete_message(&s, &to_id, is_group, &msg, target).await
        };
        if self.store.current_epoch() != start_epoch {
            return Err(CoreErrorDto::with_reason(
                alolite_common::error::CoreErrorCode::NotLoggedIn,
                alolite_common::error::CoreErrorReason::SessionChanged,
                "session changed",
            ));
        }
        match res {
            Ok(ack) if ack.is_ok() => {
                match self.store.delete_message(aliases, &msg.id, msg.ts).await {
                    Ok(()) => {
                        self.emit(CoreEvent::MessageDeleted {
                            thread_id: to_id,
                            msg_id: msg.id,
                            ts: msg.ts,
                        });
                        Ok(())
                    }
                    Err(super::store_handle::StoreError::StaleEpoch) => {
                        Err(CoreErrorDto::with_reason(
                            alolite_common::error::CoreErrorCode::NotLoggedIn,
                            alolite_common::error::CoreErrorReason::SessionChanged,
                            "session changed",
                        ))
                    }
                    Err(e) => {
                        let user_msg = format!("Xóa tin nhắn cục bộ thất bại: {e}");
                        alolite_common::logger::log_error("core::delete", &e.to_string());
                        self.emit(CoreEvent::StatusUpdate(user_msg.clone()));
                        Err(CoreErrorDto::from_error(user_msg))
                    }
                }
            }
            Ok(ack) => {
                let code = ack.err_code().unwrap_or(0);
                alolite_common::logger::log_error("core::delete", &format!("server error {code}"));
                let user_msg = if target == MessageDeleteTarget::GroupAdmin && code == 112 {
                    "Không thể xóa tin nhắn cho mọi người (đã quá 24 giờ hoặc không đủ quyền)."
                        .to_string()
                } else {
                    format!("Không thể xóa tin nhắn (mã {code}).")
                };
                self.emit(CoreEvent::SendFailed {
                    thread_id: to_id,
                    text: String::new(),
                    error: user_msg.clone(),

                    reason: None,
                    params: None,
                });
                Err(CoreErrorDto::from_error(user_msg))
            }
            Err(e) => {
                let user_msg = format_messaging_error("Không thể xóa tin nhắn", &e);
                alolite_common::logger::log_error("core::delete", &e.to_string());
                self.emit(CoreEvent::SendFailed {
                    thread_id: to_id,
                    text: String::new(),
                    error: user_msg.clone(),

                    reason: None,
                    params: None,
                });
                if e.downcast_ref::<alolite_common::error::TypedCoreError>()
                    .is_some()
                {
                    Err(CoreErrorDto::from_anyhow(e))
                } else {
                    Err(CoreErrorDto::from_error(user_msg))
                }
            }
        }
    }

    pub async fn recall_message(&self, to_id: String, is_group: bool, msg: ChatMessage) {
        let (s, start_uin, start_epoch) = self.session_rpc_context();
        let local_only =
            msg.id.is_empty() || msg.id.starts_with("out_") || msg.id.starts_with("local_");
        let res = if local_only {
            Ok(ActionAck::ok())
        } else {
            recall_message(&s, &to_id, is_group, &msg).await
        };
        if !self.store.matches_account_epoch(&start_uin, start_epoch) {
            return;
        }
        match res {
            Ok(ack) if ack.is_ok() => {
                let mut aliases = vec![to_id.clone()];
                let stripped = alolite_protocol::wire::strip_group_prefix(&to_id).to_string();
                if !stripped.is_empty() && stripped != to_id {
                    aliases.push(stripped);
                }
                if let Err(err) = self
                    .store
                    .mark_message_recalled_for(
                        &start_uin,
                        start_epoch,
                        aliases,
                        msg.id.clone(),
                        msg.ts,
                    )
                    .await
                {
                    if matches!(err, super::store_handle::StoreError::StaleEpoch) {
                        return;
                    }
                    alolite_common::logger::log_error(
                        "core::recall",
                        &format!(
                            "persist recall failed (thread_id={to_id}, msg_id={}): {err}",
                            msg.id
                        ),
                    );
                }
                self.emit(CoreEvent::MessageRecalled {
                    thread_id: to_id,
                    msg_id: msg.id,
                    ts: msg.ts,
                });
            }
            Ok(ack) => {
                let code = ack.err_code().unwrap_or(0);
                alolite_common::logger::log_error("core::recall", &format!("server error {code}"));
                self.emit(CoreEvent::SendFailed {
                    thread_id: to_id,
                    text: String::new(),
                    error: format!("Không thể thu hồi tin nhắn (mã {code})."),

                    reason: None,
                    params: None,
                });
            }
            Err(e) => {
                alolite_common::logger::log_error("core::recall", &e.to_string());
                self.emit(send_failed_event(
                    to_id,
                    String::new(),
                    format_messaging_error("Không thể thu hồi tin nhắn", &e),
                    Some(&e),
                ));
            }
        }
    }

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

    pub async fn create_group(&self, name: String, member_ids: Vec<String>) -> anyhow::Result<()> {
        let s = self.session_snapshot();
        let res = alolite_protocol::social::groups::create_group(&s, &name, &member_ids).await?;
        let clean_gid = alolite_protocol::wire::strip_group_prefix(&res.group_id).to_string();
        let cached = self
            .store
            .load_cached_threads()
            .await
            .into_iter()
            .find(|t| t.id == res.group_id || t.id == clean_gid);
        let already_exists = res.is_existing || cached.is_some();
        if already_exists {
            self.refresh_group_thread(&res.group_id).await;
            anyhow::bail!("Group with the same members and name already exists on Zalo");
        }
        let now_ms = alolite_common::clock::now_ms() as i64;
        let creator_id = s
            .login
            .as_ref()
            .map(|l| l.uin.trim().to_string())
            .filter(|id| !id.is_empty());
        let mut thread = alolite_protocol::messaging::threads::Thread {
            id: res.group_id,
            name: res.name,
            is_group: true,
            time: alolite_common::clock::sidebar_time_at(now_ms, now_ms),
            presentation: alolite_protocol::messaging::threads::SidebarPresentation {
                last_message_ts: now_ms,
                creator_id,
                member_count: Some((member_ids.len() + 1) as u64),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut batch = vec![thread.clone()];
        alolite_protocol::social::groups::resolve_thread_names(&s, &mut batch).await;
        if let Some(enriched) = batch.into_iter().next() {
            thread = enriched;
        }
        let uin = self.store.active_uin();
        let epoch = self.store.current_epoch();
        let persisted = self
            .store
            .persist_single_thread_for(&uin, epoch, thread.clone())
            .await
            .unwrap_or(thread);
        self.emit(CoreEvent::ThreadsUpdated(vec![persisted]));
        self.emit(CoreEvent::StatusUpdate("Đã tạo nhóm".into()));
        Ok(())
    }

    pub(super) async fn remove_dispersed_or_left_group(
        &self,
        uin: &str,
        epoch: u64,
        group_id: &str,
    ) {
        let key = alolite_protocol::messaging::ThreadKey::group(group_id);
        let clean = key.bare_id().to_string();
        let canonical_id = key.canonical_id();
        let aliases = vec![canonical_id.clone(), clean];
        if let Err(err) = self
            .store
            .delete_thread_for(uin, epoch, aliases.clone())
            .await
        {
            alolite_common::logger::log_error("core::groups", &err.to_string());
        }
        self.emit(CoreEvent::ThreadDeleted {
            thread_id: canonical_id,
            aliases,
        });
    }

    pub(super) async fn refresh_group_thread(&self, group_id: &str) {
        let s = self.session_snapshot();
        let key = alolite_protocol::messaging::ThreadKey::group(group_id);
        let clean = key.bare_id();
        let canonical_id = key.canonical_id();
        if let Ok((_, rem_ids)) = alolite_protocol::social::groups::fetch_group_profiles(
            &s,
            std::slice::from_ref(&canonical_id),
        )
        .await
        {
            if rem_ids.contains(&canonical_id) || rem_ids.contains(clean) {
                let uin = self.store.active_uin();
                let epoch = self.store.current_epoch();
                self.remove_dispersed_or_left_group(&uin, epoch, &canonical_id)
                    .await;
                return;
            }
        }
        let existing = self
            .store
            .load_cached_threads()
            .await
            .into_iter()
            .find(|t| t.id == canonical_id || t.id == clean);
        let mut thread = existing.unwrap_or_else(|| alolite_protocol::messaging::threads::Thread {
            id: canonical_id.clone(),
            is_group: true,
            ..Default::default()
        });
        thread.presentation.members.clear();
        thread.presentation.member_count = None;
        let mut threads = vec![thread];
        alolite_protocol::social::groups::resolve_thread_names(&s, &mut threads).await;
        if let Some(updated) = threads.into_iter().next() {
            let uin = self.store.active_uin();
            let epoch = self.store.current_epoch();
            let persisted = self
                .store
                .persist_single_thread_for(&uin, epoch, updated.clone())
                .await
                .unwrap_or(updated);
            self.emit(CoreEvent::ThreadsUpdated(vec![persisted]));
        }
    }

    pub async fn invite_group_members(
        &self,
        group_id: String,
        member_ids: Vec<String>,
    ) -> anyhow::Result<()> {
        let s = self.session_snapshot();
        alolite_protocol::social::groups::invite_group_members(&s, &group_id, &member_ids).await?;
        self.refresh_group_thread(&group_id).await;
        self.emit(CoreEvent::StatusUpdate(
            "Đã thêm thành viên vào nhóm".into(),
        ));
        Ok(())
    }

    pub async fn remove_group_member(
        &self,
        group_id: String,
        member_id: String,
    ) -> anyhow::Result<()> {
        let s = self.session_snapshot();
        alolite_protocol::social::groups::remove_group_member(&s, &group_id, &member_id).await?;
        let key = alolite_protocol::messaging::ThreadKey::group(&group_id);
        let clean = key.bare_id();
        let canonical_id = key.canonical_id();
        if let Some(mut existing) = self
            .store
            .load_cached_threads()
            .await
            .into_iter()
            .find(|t| t.id == canonical_id || t.id == clean)
        {
            existing.presentation.members.retain(|m| m.id != member_id);
            existing
                .presentation
                .admin_ids
                .retain(|id| id != &member_id);
            let uin = self.store.active_uin();
            let epoch = self.store.current_epoch();
            if let Err(err) = self
                .store
                .persist_single_thread_for(&uin, epoch, existing)
                .await
            {
                alolite_common::logger::log_error("core::groups", &err.to_string());
            }
        }
        self.refresh_group_thread(&group_id).await;
        self.emit(CoreEvent::StatusUpdate(
            "Đã mời thành viên ra khỏi nhóm".into(),
        ));
        Ok(())
    }

    pub async fn update_group_name(&self, group_id: String, name: String) -> anyhow::Result<()> {
        let s = self.session_snapshot();
        alolite_protocol::social::groups::update_group_name(&s, &group_id, &name).await?;
        self.refresh_group_thread(&group_id).await;
        self.emit(CoreEvent::StatusUpdate("Đã cập nhật tên nhóm".into()));
        Ok(())
    }

    pub async fn update_group_settings(
        &self,
        group_id: String,
        settings: alolite_protocol::messaging::GroupSettings,
    ) -> anyhow::Result<()> {
        let s = self.session_snapshot();
        alolite_protocol::social::groups::update_group_settings(&s, &group_id, &settings).await?;
        let key = alolite_protocol::messaging::ThreadKey::group(&group_id);
        let clean = key.bare_id();
        let canonical_id = key.canonical_id();
        if let Some(mut existing) = self
            .store
            .load_cached_threads()
            .await
            .into_iter()
            .find(|t| t.id == canonical_id || t.id == clean)
        {
            existing.presentation.group_settings = Some(settings);
            let uin = self.store.active_uin();
            let epoch = self.store.current_epoch();
            let persisted = self
                .store
                .persist_single_thread_for(&uin, epoch, existing.clone())
                .await
                .unwrap_or(existing);
            self.emit(CoreEvent::ThreadsUpdated(vec![persisted]));
        } else {
            self.refresh_group_thread(&group_id).await;
        }
        self.emit(CoreEvent::StatusUpdate("Đã cập nhật cài đặt nhóm".into()));
        Ok(())
    }

    pub async fn add_group_admin(&self, group_id: String, member_id: String) -> anyhow::Result<()> {
        let s = self.session_snapshot();
        alolite_protocol::social::groups::add_group_admin(&s, &group_id, &member_id).await?;
        self.refresh_group_thread(&group_id).await;
        self.emit(CoreEvent::StatusUpdate("Đã chỉ định phó nhóm".into()));
        Ok(())
    }

    pub async fn remove_group_admin(
        &self,
        group_id: String,
        member_id: String,
    ) -> anyhow::Result<()> {
        let s = self.session_snapshot();
        alolite_protocol::social::groups::remove_group_admin(&s, &group_id, &member_id).await?;
        self.refresh_group_thread(&group_id).await;
        self.emit(CoreEvent::StatusUpdate("Đã gỡ quyền phó nhóm".into()));
        Ok(())
    }

    pub async fn change_group_owner(
        &self,
        group_id: String,
        new_owner_id: String,
    ) -> anyhow::Result<()> {
        let s = self.session_snapshot();
        alolite_protocol::social::groups::change_group_owner(&s, &group_id, &new_owner_id).await?;
        self.refresh_group_thread(&group_id).await;
        self.emit(CoreEvent::StatusUpdate(
            "Đã chuyển quyền trưởng nhóm".into(),
        ));
        Ok(())
    }

    pub async fn leave_group(&self, group_id: String, silent: bool) -> anyhow::Result<()> {
        let s = self.session_snapshot();
        alolite_protocol::social::groups::leave_group(&s, &group_id, silent).await?;
        let key = alolite_protocol::messaging::ThreadKey::group(&group_id);
        let clean = key.bare_id().to_string();
        let canonical_id = key.canonical_id();
        let uin = self.store.active_uin();
        let epoch = self.store.current_epoch();
        let aliases = vec![canonical_id.clone(), clean];
        if let Err(err) = self
            .store
            .delete_thread_for(&uin, epoch, aliases.clone())
            .await
        {
            alolite_common::logger::log_error("core::groups", &err.to_string());
        }
        self.emit(CoreEvent::ThreadDeleted {
            thread_id: canonical_id,
            aliases,
        });
        self.emit(CoreEvent::StatusUpdate("Đã rời nhóm".into()));
        Ok(())
    }

    pub async fn disperse_group(&self, group_id: String) -> anyhow::Result<()> {
        let s = self.session_snapshot();
        alolite_protocol::social::groups::disperse_group(&s, &group_id).await?;
        let key = alolite_protocol::messaging::ThreadKey::group(&group_id);
        let clean = key.bare_id().to_string();
        let canonical_id = key.canonical_id();
        let uin = self.store.active_uin();
        let epoch = self.store.current_epoch();
        let aliases = vec![canonical_id.clone(), clean];
        if let Err(err) = self
            .store
            .delete_thread_for(&uin, epoch, aliases.clone())
            .await
        {
            alolite_common::logger::log_error("core::groups", &err.to_string());
        }
        self.emit(CoreEvent::ThreadDeleted {
            thread_id: canonical_id,
            aliases,
        });
        self.emit(CoreEvent::StatusUpdate("Đã giải tán nhóm".into()));
        Ok(())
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
pub const SCAN_URL_TIMEOUT: Duration = Duration::from_millis(2500);

impl CoreEngine {
    /// Check an external URL against Zalo's `scanURL` safety endpoint with a 2.5s timeout cap.
    /// Falls back to `FallbackOpen` on timeout, network error, or unauthenticated state without caching failures.
    pub async fn check_url_safety(&self, raw_url: &str) -> UrlSafetyCheckResult {
        let session = self.session_snapshot();
        if session.login.is_none() {
            let trimmed = raw_url.trim();
            let verdict = if is_valid_open_url(trimmed) {
                UrlSafetyVerdict::FallbackOpen
            } else {
                UrlSafetyVerdict::InvalidScheme
            };
            return UrlSafetyCheckResult {
                url: trimmed.to_string(),
                verdict,
            };
        }
        self.check_url_safety_with(raw_url, SCAN_URL_TIMEOUT, move |url| async move {
            scan_url(&session, &url).await
        })
        .await
    }

    pub(super) async fn check_url_safety_with<F, Fut>(
        &self,
        raw_url: &str,
        timeout: Duration,
        probe: F,
    ) -> UrlSafetyCheckResult
    where
        F: FnOnce(String) -> Fut,
        Fut: Future<Output = Result<bool>>,
    {
        let trimmed = raw_url.trim();
        if !is_valid_open_url(trimmed) {
            return UrlSafetyCheckResult {
                url: trimmed.to_string(),
                verdict: UrlSafetyVerdict::InvalidScheme,
            };
        }

        let normalized = normalize_scan_url(trimmed);
        {
            let mut cache = self
                .url_safety_cache
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(is_safe) = cache.get(&normalized) {
                return UrlSafetyCheckResult {
                    url: trimmed.to_string(),
                    verdict: if is_safe {
                        UrlSafetyVerdict::Safe
                    } else {
                        UrlSafetyVerdict::Unsafe
                    },
                };
            }
        }

        match tokio::time::timeout(timeout, probe(normalized.clone())).await {
            Ok(Ok(is_safe)) => {
                let mut cache = self
                    .url_safety_cache
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                cache.insert(normalized, is_safe);
                UrlSafetyCheckResult {
                    url: trimmed.to_string(),
                    verdict: if is_safe {
                        UrlSafetyVerdict::Safe
                    } else {
                        UrlSafetyVerdict::Unsafe
                    },
                }
            }
            Ok(Err(err)) => {
                alolite_common::logger::log_tag(
                    "links",
                    alolite_common::logger::LogLevel::Warn,
                    &format!("scanURL check failed, falling back open: {err}"),
                );
                UrlSafetyCheckResult {
                    url: trimmed.to_string(),
                    verdict: UrlSafetyVerdict::FallbackOpen,
                }
            }
            Err(_) => {
                alolite_common::logger::log_tag(
                    "links",
                    alolite_common::logger::LogLevel::Warn,
                    "scanURL check timed out, falling back open",
                );
                UrlSafetyCheckResult {
                    url: trimmed.to_string(),
                    verdict: UrlSafetyVerdict::FallbackOpen,
                }
            }
        }
    }
}
