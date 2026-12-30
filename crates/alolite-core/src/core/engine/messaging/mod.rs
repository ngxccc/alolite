use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;

mod actions;
mod groups;
mod media_send;

use super::CoreEngine;
use crate::core::events::CoreEvent;
use crate::core::ipc::CoreErrorDto;
use alolite_common::clock::unix_now;
use alolite_protocol::messaging::links::{
    extract_first_url, is_valid_open_url, normalize_scan_url, parse_link_metadata, scan_url,
    send_link_message_with_mentions, UrlSafetyCheckResult, UrlSafetyVerdict,
};
use alolite_protocol::messaging::model::mentions_to_wire_value;
use alolite_protocol::messaging::send::{
    forward_message_with_client_id, send_group_message_with_client_id,
    send_group_message_with_mentions, send_message_with_client_id,
    send_quote_message_with_mentions,
};
use alolite_protocol::messaging::{ChatMessage, LinkMetadata, OutgoingMention, WireMessageRef};
use alolite_protocol::session::SessionStatus;
use alolite_protocol::wire::{next_client_message_id, SendMessageReceipt};
use alolite_storage::{MessageCursor, MessagePage, StoredMessage};

pub(super) fn send_failed_event(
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

pub(super) fn format_messaging_error(action_vi: &str, err: &anyhow::Error) -> String {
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
