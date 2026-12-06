use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;

use super::CoreEngine;
use crate::clock::unix_now;
use crate::core::events::CoreEvent;
use crate::protocol::messaging::attachments::send_attachment;
use crate::protocol::messaging::gifs::{
    send_gif_bytes_chunked_with_meta, send_gif_with_client_id, MAX_EXTERNAL_GIF_BYTES,
};
use std::future::Future;
use std::time::Duration;

use crate::protocol::messaging::links::{
    extract_first_url, is_valid_open_url, normalize_scan_url, parse_link_metadata, scan_url,
    send_link_message_with_mentions, UrlSafetyCheckResult, UrlSafetyVerdict,
};
use crate::protocol::messaging::model::mentions_to_wire_value;
use crate::protocol::messaging::reactions::send_reaction;
use crate::protocol::messaging::send::{
    delete_message, forward_message_with_client_id, recall_message,
    send_group_message_with_client_id, send_group_message_with_mentions,
    send_message_with_client_id, send_quote_message_with_mentions, send_typing_indicator,
    MessageDeleteTarget,
};
use crate::protocol::messaging::stickers::send_sticker_with_client_id;
use crate::protocol::messaging::unread::send_seen_v2;
use crate::protocol::messaging::{
    ChatMessage, GifItem, LinkMetadata, OutgoingMention, WireMessageRef,
};
use crate::protocol::session::SessionStatus;
use crate::protocol::wire::{next_client_message_id, SendMessageReceipt};
use crate::protocol::ActionAck;
use crate::storage::{MessageCursor, MessagePage, StoredMessage};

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
        self.store.messages_page(thread_id, cursor, limit).await
    }

    pub async fn get_messages(&self, thread_id: &str, limit: usize) -> Result<Vec<StoredMessage>> {
        self.store.messages_for(thread_id, limit).await
    }

    pub async fn search_messages(&self, query: &str, limit: usize) -> Result<Vec<StoredMessage>> {
        self.store.search_messages(query, limit).await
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
        text: String,
        is_group: bool,
        mentions: Vec<OutgoingMention>,
    ) {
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
                        time: crate::clock::now_clock(),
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
                    crate::logger::log_error("core::send_link", &e.to_string());
                    self.emit(CoreEvent::SendFailed {
                        thread_id: to_id,
                        text,
                        error: format_messaging_error("Không thể gửi tin nhắn", &e),
                    });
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
                crate::logger::log_error("core::send_message", &e.to_string());
                self.emit(CoreEvent::SendFailed {
                    thread_id: to_id,
                    text,
                    error: format_messaging_error("Không thể gửi tin nhắn", &e),
                });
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
        text: String,
        quoted: ChatMessage,
        is_group: bool,
        mentions: Vec<OutgoingMention>,
    ) {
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
                crate::logger::log_error("core::send_quote", &e.to_string());
                self.emit(CoreEvent::SendFailed {
                    thread_id: to_id,
                    text,
                    error: format_messaging_error("Không thể gửi tin nhắn trả lời", &e),
                });
            }
        }
    }

    pub async fn forward_message(
        &self,
        target_id: String,
        target_is_group: bool,
        msg: ChatMessage,
    ) {
        let s = self.session_snapshot();
        let start_epoch = self.store.current_epoch();
        let client_id = next_client_message_id();
        let res =
            forward_message_with_client_id(&s, &target_id, target_is_group, &msg, client_id).await;
        if self.store.current_epoch() != start_epoch {
            return;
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
            }
            Ok(receipt) => {
                let code = receipt.err_code().unwrap_or(0);
                crate::logger::log_error("core::forward", &format!("server error {code}"));
                self.emit(CoreEvent::SendFailed {
                    thread_id: target_id,
                    text: String::new(),
                    error: format!("Không thể chuyển tiếp tin nhắn (mã {code})."),
                });
            }
            Err(e) => {
                crate::logger::log_error("core::forward", &e.to_string());
                self.emit(CoreEvent::SendFailed {
                    thread_id: target_id,
                    text: String::new(),
                    error: format_messaging_error("Không thể chuyển tiếp tin nhắn", &e),
                });
            }
        }
    }

    pub async fn send_contact_card(
        &self,
        thread_id: String,
        is_group: bool,
        mut contact_card: crate::protocol::messaging::cards::ContactCardPayload,
    ) {
        let s = self.session_snapshot();
        let start_epoch = self.store.current_epoch();
        let fallback_text = if contact_card.display_name.trim().is_empty() {
            "[Danh thiếp]".to_string()
        } else {
            format!("[Danh thiếp] {}", contact_card.display_name.trim())
        };
        let res = crate::protocol::messaging::send::send_contact_card(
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
                let ts = i64::try_from(crate::clock::now_ms()).unwrap_or(i64::MAX);
                let msg = ChatMessage {
                    kind: crate::protocol::messaging::MessageKind::Contact,
                    id: if receipt.msg_id.is_empty() {
                        crate::protocol::wire::next_client_message_id().to_string()
                    } else {
                        receipt.msg_id.clone()
                    },
                    sender: "Bạn".into(),
                    text: fallback_text,
                    is_outgoing: true,
                    ts,
                    rich_card: Some(
                        crate::protocol::messaging::cards::RichCardPayload::ContactCard(
                            contact_card,
                        ),
                    ),
                    ..Default::default()
                };
                self.emit(CoreEvent::AttachmentSent { thread_id, msg });
            }
            Ok((receipt, _)) => {
                let code = receipt.err_code().unwrap_or(0);
                crate::logger::log_error("core::contact_card", &format!("server error {code}"));
                self.emit(CoreEvent::SendFailed {
                    thread_id,
                    text: fallback_text,
                    error: format!("Không thể gửi danh thiếp (mã {code})."),
                });
            }
            Err(e) => {
                crate::logger::log_error("core::contact_card", &e.to_string());
                self.emit(CoreEvent::SendFailed {
                    thread_id,
                    text: fallback_text,
                    error: format_messaging_error("Không thể gửi danh thiếp", &e),
                });
            }
        }
    }

    pub async fn send_bank_card(
        &self,
        thread_id: String,
        is_group: bool,
        bank_card: crate::protocol::messaging::cards::BankCardPayload,
    ) {
        let s = self.session_snapshot();
        let start_epoch = self.store.current_epoch();
        let fallback_text = format!("[Thẻ ngân hàng] {}", bank_card.bank_name.trim());
        let res =
            crate::protocol::messaging::send::send_bank_card(&s, &thread_id, is_group, &bank_card)
                .await;
        if self.store.current_epoch() != start_epoch {
            return;
        }
        match res {
            Ok(receipt) if receipt.is_ok() => {
                let ts = i64::try_from(crate::clock::now_ms()).unwrap_or(i64::MAX);
                let msg = ChatMessage {
                    kind: crate::protocol::messaging::MessageKind::BankCard,
                    id: if receipt.msg_id.is_empty() {
                        crate::protocol::wire::next_client_message_id().to_string()
                    } else {
                        receipt.msg_id.clone()
                    },
                    sender: "Bạn".into(),
                    text: fallback_text,
                    is_outgoing: true,
                    ts,
                    rich_card: Some(
                        crate::protocol::messaging::cards::RichCardPayload::BankCard(bank_card),
                    ),
                    ..Default::default()
                };
                self.emit(CoreEvent::AttachmentSent { thread_id, msg });
            }
            Ok(receipt) => {
                let code = receipt.err_code().unwrap_or(0);
                crate::logger::log_error("core::bank_card", &format!("server error {code}"));
                self.emit(CoreEvent::SendFailed {
                    thread_id,
                    text: fallback_text,
                    error: format!("Không thể gửi thẻ ngân hàng (mã {code})."),
                });
            }
            Err(e) => {
                crate::logger::log_error("core::bank_card", &e.to_string());
                self.emit(CoreEvent::SendFailed {
                    thread_id,
                    text: fallback_text,
                    error: format_messaging_error("Không thể gửi thẻ ngân hàng", &e),
                });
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
                crate::logger::log_error("core::react", &format!("server error {code}"));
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
                });
            }
            Err(e) => {
                crate::logger::log_error("core::react", &e.to_string());
                self.emit(CoreEvent::ReactFailed {
                    thread_id: to_id.clone(),
                    msg_id: msg.id,
                    ts: msg.ts,
                    reaction,
                });
                self.emit(CoreEvent::SendFailed {
                    thread_id: to_id,
                    text: String::new(),
                    error: format_messaging_error("Không thể thả cảm xúc", &e),
                });
            }
        }
    }

    pub async fn delete_for_me(&self, to_id: String, is_group: bool, msg: ChatMessage) {
        self.delete_message(to_id, is_group, msg, MessageDeleteTarget::ForMe)
            .await;
    }

    pub async fn delete_message(
        &self,
        to_id: String,
        is_group: bool,
        mut msg: ChatMessage,
        target: MessageDeleteTarget,
    ) {
        let local_only =
            msg.id.is_empty() || msg.id.starts_with("out_") || msg.id.starts_with("local_");
        if target == MessageDeleteTarget::GroupAdmin {
            if !is_group {
                self.emit(CoreEvent::StatusUpdate(
                    "Xóa tin nhắn với quyền quản trị chỉ áp dụng cho nhóm".into(),
                ));
                return;
            }
            if local_only {
                self.emit(CoreEvent::StatusUpdate(
                    "Không thể xóa tin nhắn chưa gửi bằng quyền quản trị".into(),
                ));
                return;
            }
            let msg_ts = crate::clock::normalize_ts_ms(msg.ts);
            if msg_ts > 0
                && i64::try_from(crate::clock::now_ms())
                    .unwrap_or(i64::MAX)
                    .saturating_sub(msg_ts)
                    > crate::protocol::messaging::Thread::GROUP_ADMIN_DELETE_WINDOW_MS
            {
                self.emit(CoreEvent::StatusUpdate(
                    "Không thể xóa tin nhắn cho mọi người sau 24 giờ".into(),
                ));
                return;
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
            return;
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
                    }
                    Err(super::store_handle::StoreError::StaleEpoch) => {}
                    Err(e) => {
                        crate::logger::log_error("core::delete", &e.to_string());
                        self.emit(CoreEvent::StatusUpdate(format!(
                            "Xóa tin nhắn cục bộ thất bại: {e}"
                        )));
                    }
                }
            }
            Ok(ack) => {
                let code = ack.err_code().unwrap_or(0);
                crate::logger::log_error("core::delete", &format!("server error {code}"));
                let user_msg = if target == MessageDeleteTarget::GroupAdmin && code == 112 {
                    "Không thể xóa tin nhắn cho mọi người (đã quá 24 giờ hoặc không đủ quyền)."
                        .to_string()
                } else {
                    format!("Không thể xóa tin nhắn (mã {code}).")
                };
                self.emit(CoreEvent::SendFailed {
                    thread_id: to_id,
                    text: String::new(),
                    error: user_msg,
                });
            }
            Err(e) => {
                crate::logger::log_error("core::delete", &e.to_string());
                self.emit(CoreEvent::SendFailed {
                    thread_id: to_id,
                    text: String::new(),
                    error: format_messaging_error("Không thể xóa tin nhắn", &e),
                });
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
                let stripped = crate::protocol::wire::strip_group_prefix(&to_id).to_string();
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
                    crate::logger::log_error(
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
                crate::logger::log_error("core::recall", &format!("server error {code}"));
                self.emit(CoreEvent::SendFailed {
                    thread_id: to_id,
                    text: String::new(),
                    error: format!("Không thể thu hồi tin nhắn (mã {code})."),
                });
            }
            Err(e) => {
                crate::logger::log_error("core::recall", &e.to_string());
                self.emit(CoreEvent::SendFailed {
                    thread_id: to_id,
                    text: String::new(),
                    error: format_messaging_error("Không thể thu hồi tin nhắn", &e),
                });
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
                crate::logger::log_error("core::send_sticker", &e.to_string());
                self.emit(CoreEvent::SendFailed {
                    thread_id: to_id,
                    text: String::new(),
                    error: format_messaging_error("Không thể gửi nhãn dán", &e),
                });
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
                crate::logger::log_error("core::send_gif", &err_s);
                let user_err = if SessionStatus::from_error(&e) == SessionStatus::Expired {
                    "Phiên đăng nhập đã hết hạn, không thể gửi GIF.".to_string()
                } else {
                    "Không thể gửi GIF. Vui lòng thử lại.".to_string()
                };
                self.emit(CoreEvent::SendFailed {
                    thread_id: to_id,
                    text: String::new(),
                    error: user_err,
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
                    });
                    return;
                }
                Ok(b) if b.len() > MAX_EXTERNAL_GIF_BYTES => {
                    self.emit(CoreEvent::SendFailed {
                        thread_id: to_id,
                        text: caption,
                        error: format!("Lỗi gửi '{fname}': Tệp GIF vượt quá giới hạn 15 MB"),
                    });
                    return;
                }
                Ok(b) => b,
                Err(e) => {
                    let err_s = e.to_string();
                    crate::logger::log_error("core::send_local_gif", &err_s);
                    self.emit(CoreEvent::SendFailed {
                        thread_id: to_id,
                        text: caption,
                        error: format!("Lỗi đọc '{fname}': {err_s}"),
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
                    crate::logger::log_error("core::send_local_gif", &e.to_string());
                    self.emit(CoreEvent::SendFailed {
                        thread_id: to_id,
                        text: caption,
                        error: format_messaging_error(&format!("Không thể gửi GIF '{fname}'"), &e),
                    });
                }
            }
            return;
        }
        let s = self.session_snapshot();
        let res = send_attachment(&s, &to_id, is_group, &path, &caption).await;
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
                crate::logger::log_error("core::send_attachment", &e.to_string());
                self.emit(CoreEvent::SendFailed {
                    thread_id: to_id,
                    text: caption,
                    error: format_messaging_error(&format!("Không thể gửi '{fname}'"), &e),
                });
            }
        }
    }

    pub async fn send_typing(&self, thread_id: &str, is_group: bool) {
        let s = self.session_snapshot();
        if let Err(err) = send_typing_indicator(&s, thread_id, is_group).await {
            crate::logger::log_error("messaging", &format!("send_typing_indicator: {err}"));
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
                crate::protocol::messaging::unread::compare_ids(trimmed, cur)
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
        match crate::protocol::messaging::reactions::send_react_seen(
            &s,
            thread_id,
            is_group,
            &reaction_ids,
        )
        .await
        {
            Ok(crate::protocol::messaging::reactions::ReactSeenOutcome::Ack) => {}
            Ok(outcome) => {
                crate::logger::log_error(
                    "messaging",
                    &format!("send_react_seen rejected: {outcome:?}"),
                );
            }
            Err(err) => {
                crate::logger::log_error("messaging", &format!("send_react_seen: {err}"));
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
        let s = self.session_snapshot();
        if let Err(err) = send_seen_v2(&s, thread_id, is_group, last_msg_id).await {
            crate::logger::log_error("messaging", &format!("send_seen_v2: {err}"));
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
        let temp_path =
            std::env::temp_dir().join(format!("alolite_up_{}_{}", unix_now(), safe_name));
        let write_path = temp_path.clone();
        let write_res = tokio::task::spawn_blocking(move || std::fs::write(&write_path, &bytes))
            .await
            .map_err(|e| std::io::Error::other(e.to_string()))
            .and_then(|r| r);
        if let Err(e) = write_res {
            self.emit(CoreEvent::SendFailed {
                thread_id: to_id,
                text: caption,
                error: format!("Không thể lưu tệp tạm: {e}"),
            });
            return;
        }
        self.send_attachment_file(to_id, is_group, temp_path.clone(), caption)
            .await;
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort cleanup of temporary paste image"
        )]
        let _ = tokio::task::spawn_blocking(move || std::fs::remove_file(&temp_path)).await;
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
                crate::common::logger::log_tag(
                    "links",
                    crate::common::logger::LogLevel::Warn,
                    &format!("scanURL check failed, falling back open: {err}"),
                );
                UrlSafetyCheckResult {
                    url: trimmed.to_string(),
                    verdict: UrlSafetyVerdict::FallbackOpen,
                }
            }
            Err(_) => {
                crate::common::logger::log_tag(
                    "links",
                    crate::common::logger::LogLevel::Warn,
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
