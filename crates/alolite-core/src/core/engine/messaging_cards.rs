use super::CoreEngine;
use crate::core::events::CoreEvent;

use alolite_protocol::messaging::ChatMessage;

use super::messaging::{format_messaging_error, send_failed_event};

impl CoreEngine {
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
