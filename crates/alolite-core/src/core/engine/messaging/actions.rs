use super::{format_messaging_error, send_failed_event, CoreEngine};
use crate::core::events::CoreEvent;
use crate::core::ipc::CoreErrorDto;
use alolite_protocol::messaging::reactions::send_reaction;
use alolite_protocol::messaging::send::{
    delete_message, recall_message, send_typing_indicator, MessageDeleteTarget,
};
use alolite_protocol::messaging::unread::{send_seen_v2_with_meta, SeenMessageMeta};
use alolite_protocol::messaging::ChatMessage;
use alolite_protocol::ActionAck;

impl CoreEngine {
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
        let aliases = super::super::threads::thread_id_aliases(&to_id, is_group);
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
                    Err(super::super::store_handle::StoreError::StaleEpoch) => {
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
                    if matches!(err, super::super::store_handle::StoreError::StaleEpoch) {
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
}
