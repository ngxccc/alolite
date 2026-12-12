use std::sync::Arc;

use crate::core::events::CoreEvent;
use crate::core::ipc::CoreErrorDto;
use alolite_protocol::messaging::group_board::{
    delete_personal_todo as proto_delete_personal_todo,
    fetch_group_pinned_topics as proto_fetch_group_pinned_topics,
    list_group_board as proto_list_group_board, list_group_reminders as proto_list_group_reminders,
    list_oneone_reminders as proto_list_oneone_reminders,
    list_personal_todos as proto_list_personal_todos,
    list_reminder_responses as proto_list_reminder_responses,
    multi_unpin_group_topics as proto_multi_unpin_group_topics,
    pin_chat_message as proto_pin_chat_message, pin_group_topic as proto_pin_group_topic,
    remove_group_topic as proto_remove_group_topic,
    remove_oneone_reminder as proto_remove_oneone_reminder,
    reorder_group_pinned_topics as proto_reorder_group_pinned_topics,
    respond_to_reminder as proto_respond_to_reminder, save_group_topic as proto_save_group_topic,
    save_oneone_reminder as proto_save_oneone_reminder,
    save_personal_todo as proto_save_personal_todo, unpin_chat_message as proto_unpin_chat_message,
    unpin_group_topic_with_type as proto_unpin_group_topic_with_type,
    update_personal_todo_status as proto_update_personal_todo_status, BoardTopic, GroupBoardPage,
    GroupPinAction, ListGroupBoardRequest, OneOnOneReminder, PersonalTodo, PersonalTodoVerifyPage,
    ReminderResponses, SaveGroupTopicRequest, SaveOneOnOneReminderRequest, SavePersonalTodoRequest,
    UpdateGroupPinsRequest,
};
use alolite_protocol::messaging::threads::{fetch_pinned_topics, ChatMessage, Thread};
use alolite_protocol::session::Session;
use alolite_protocol::wire::strip_group_prefix;

use super::CoreEngine;

const BOARD_EXPIRY_NOTICE: &str =
    "Phiên đăng nhập Zalo đã hết hạn khi thao tác bảng tin hoặc nhắc hẹn.";
const PERSONAL_TODOS_SCOPE: &str = "personal_todos";

pub(crate) fn apply_pinned_messages_to_thread(thread: &mut Thread, pinned: Vec<ChatMessage>) {
    for msg in &mut thread.messages {
        msg.is_pinned = pinned.iter().any(|p| {
            (!p.id.is_empty() && p.id == msg.id)
                || (!p.client_message_id.is_empty() && p.client_message_id == msg.client_message_id)
                || (p.poll_id.is_some() && p.poll_id == msg.poll_id)
        });
    }
    thread.pinned_messages = pinned;
}

impl CoreEngine {
    fn emit_board_invalid_input(
        &self,
        action: &str,
        scope_id: Option<String>,
        msg: impl Into<String>,
    ) -> CoreErrorDto {
        let error = msg.into();
        self.emit(CoreEvent::BoardActionFailed {
            action: action.into(),
            scope_id,
            error: error.clone(),
            reason: None,
            params: None,
        });
        CoreErrorDto::invalid_input(error)
    }

    fn emit_board_invalid_reason(
        &self,
        action: &str,
        scope_id: Option<String>,
        reason: alolite_common::error::CoreErrorReason,
        msg: impl Into<String>,
    ) -> CoreErrorDto {
        let error = msg.into();
        self.emit(CoreEvent::BoardActionFailed {
            action: action.into(),
            scope_id,
            error: error.clone(),
            reason: Some(reason),
            params: None,
        });
        CoreErrorDto::with_reason(
            alolite_common::error::CoreErrorCode::InvalidInput,
            reason,
            error,
        )
    }

    async fn handle_board_rpc_error(
        self: &Arc<Self>,
        action: &str,
        scope_id: Option<String>,
        start_uin: &str,
        start_epoch: u64,
        err: &anyhow::Error,
    ) -> CoreErrorDto {
        let dto = CoreErrorDto::from_anyhow_ref(err);
        alolite_common::logger::log_error(&format!("core::{action}"), &err.to_string());
        if self.store.matches_account_epoch(start_uin, start_epoch) {
            self.emit(CoreEvent::BoardActionFailed {
                action: action.into(),
                scope_id,
                error: dto.message.clone(),
                reason: dto.reason,
                params: dto.params.clone(),
            });
            // Best-effort session expiry transition; error is already returned to caller.
            let _ = self
                .handle_rpc_expiry_if_needed(start_uin, start_epoch, err, BOARD_EXPIRY_NOTICE)
                .await;
        }
        dto
    }

    pub(super) async fn refresh_group_board_and_pins(
        self: &Arc<Self>,
        s: &Session,
        start_uin: &str,
        start_epoch: u64,
        group_id: &str,
        sync_thread_pins: bool,
    ) {
        if !self.store.matches_account_epoch(start_uin, start_epoch) {
            return;
        }
        let req = ListGroupBoardRequest {
            group_id: group_id.to_string(),
            board_type: 0,
            page: 1,
            count: 20,
        };
        match proto_list_group_board(s, &req).await {
            Ok(page) => {
                if self.store.matches_account_epoch(start_uin, start_epoch) {
                    self.emit(CoreEvent::GroupBoardLoaded {
                        thread_id: group_id.to_string(),
                        topics: page.topics,
                        pinned_topics: page.pinned_topics,
                        board_version: page.board_version,
                        total_count: page.total_count,
                    });
                }
            }
            Err(err) => {
                alolite_common::logger::log_error("core::group_board::refresh", &err.to_string());
            }
        }
        if sync_thread_pins {
            self.sync_thread_pinned_messages(s, start_uin, start_epoch, group_id, true)
                .await;
        }
    }

    async fn sync_thread_pinned_messages(
        &self,
        s: &Session,
        start_uin: &str,
        start_epoch: u64,
        thread_id: &str,
        is_group: bool,
    ) {
        if !self.store.matches_account_epoch(start_uin, start_epoch) {
            return;
        }
        let pinned = match fetch_pinned_topics(s, thread_id, is_group).await {
            Ok(p) => p,
            Err(err) => {
                alolite_common::logger::log_error("core::group_board::sync_pins", &err.to_string());
                return;
            }
        };
        let clean_id = strip_group_prefix(thread_id.trim()).trim_start_matches('u');
        let threads = self.store.load_cached_threads_for(start_uin).await;
        let Some(mut thread) = threads.into_iter().find(|t| {
            t.id == thread_id || strip_group_prefix(&t.id).trim_start_matches('u') == clean_id
        }) else {
            return;
        };
        apply_pinned_messages_to_thread(&mut thread, pinned);
        if !self.store.matches_account_epoch(start_uin, start_epoch) {
            return;
        }
        match self
            .store
            .persist_single_thread_for(start_uin, start_epoch, thread)
            .await
        {
            Ok(updated) => {
                if self.store.matches_account_epoch(start_uin, start_epoch) {
                    self.emit(CoreEvent::ThreadsUpdated(vec![updated]));
                }
            }
            Err(err) => {
                alolite_common::logger::log_error(
                    "core::group_board::persist_pins",
                    &err.to_string(),
                );
            }
        }
    }

    pub async fn list_group_board(
        self: &Arc<Self>,
        request: ListGroupBoardRequest,
    ) -> Result<GroupBoardPage, CoreErrorDto> {
        let scope_id = Some(request.group_id.clone());
        if let Err(err) = request.validate() {
            return Err(self.emit_board_invalid_input(
                "list_group_board",
                scope_id,
                err.to_string(),
            ));
        }

        let (s, start_uin, start_epoch) = self.session_rpc_context();
        match proto_list_group_board(&s, &request).await {
            Ok(page) => {
                if self.store.matches_account_epoch(&start_uin, start_epoch) {
                    self.emit(CoreEvent::GroupBoardLoaded {
                        thread_id: request.group_id,
                        topics: page.topics.clone(),
                        pinned_topics: page.pinned_topics.clone(),
                        board_version: page.board_version,
                        total_count: page.total_count,
                    });
                }
                Ok(page)
            }
            Err(err) => Err(self
                .handle_board_rpc_error("list_group_board", scope_id, &start_uin, start_epoch, &err)
                .await),
        }
    }

    pub async fn list_group_reminders(
        self: &Arc<Self>,
        request: ListGroupBoardRequest,
    ) -> Result<Vec<BoardTopic>, CoreErrorDto> {
        let scope_id = Some(request.group_id.clone());
        if let Err(err) = request.validate() {
            return Err(self.emit_board_invalid_input(
                "list_group_reminders",
                scope_id,
                err.to_string(),
            ));
        }

        let (s, start_uin, start_epoch) = self.session_rpc_context();
        match proto_list_group_reminders(&s, &request).await {
            Ok(reminders) => {
                if self.store.matches_account_epoch(&start_uin, start_epoch) {
                    self.emit(CoreEvent::GroupRemindersLoaded {
                        thread_id: request.group_id,
                        reminders: reminders.clone(),
                    });
                }
                Ok(reminders)
            }
            Err(err) => Err(self
                .handle_board_rpc_error(
                    "list_group_reminders",
                    scope_id,
                    &start_uin,
                    start_epoch,
                    &err,
                )
                .await),
        }
    }

    pub async fn save_group_topic(
        self: &Arc<Self>,
        request: SaveGroupTopicRequest,
    ) -> Result<BoardTopic, CoreErrorDto> {
        let scope_id = Some(request.group_id.clone());
        if let Err(err) = request.validate() {
            return Err(self.emit_board_invalid_input(
                "save_group_topic",
                scope_id,
                err.to_string(),
            ));
        }

        let (s, start_uin, start_epoch) = self.session_rpc_context();
        match proto_save_group_topic(&s, &request).await {
            Ok(topic) => {
                self.refresh_group_board_and_pins(
                    &s,
                    &start_uin,
                    start_epoch,
                    &request.group_id,
                    request.pin_to_board || request.topic_id.is_some(),
                )
                .await;
                Ok(topic)
            }
            Err(err) => Err(self
                .handle_board_rpc_error("save_group_topic", scope_id, &start_uin, start_epoch, &err)
                .await),
        }
    }

    pub async fn remove_group_topic(
        self: &Arc<Self>,
        group_id: String,
        topic_id: String,
    ) -> Result<(), CoreErrorDto> {
        let scope_id = Some(group_id.clone());
        if strip_group_prefix(group_id.trim()).is_empty() || topic_id.trim().is_empty() {
            return Err(self.emit_board_invalid_reason(
                "remove_group_topic",
                scope_id,
                alolite_common::error::CoreErrorReason::InvalidBoardTopicId,
                "invalid group id or board topic id",
            ));
        }

        let (s, start_uin, start_epoch) = self.session_rpc_context();
        match proto_remove_group_topic(&s, &group_id, &topic_id).await {
            Ok(()) => {
                self.refresh_group_board_and_pins(&s, &start_uin, start_epoch, &group_id, true)
                    .await;
                Ok(())
            }
            Err(err) => Err(self
                .handle_board_rpc_error(
                    "remove_group_topic",
                    scope_id,
                    &start_uin,
                    start_epoch,
                    &err,
                )
                .await),
        }
    }

    pub async fn update_group_pins(
        self: &Arc<Self>,
        request: UpdateGroupPinsRequest,
    ) -> Result<(), CoreErrorDto> {
        let scope_id = Some(request.group_id.clone());
        if let Err(err) = request.validate() {
            return Err(self.emit_board_invalid_input(
                "update_group_pins",
                scope_id,
                err.to_string(),
            ));
        }

        let (s, start_uin, start_epoch) = self.session_rpc_context();
        let rpc_result = match &request.action {
            GroupPinAction::Pin {
                topic_id,
                topic_type,
            } => proto_pin_group_topic(&s, &request.group_id, topic_id, *topic_type).await,
            GroupPinAction::Unpin {
                topic_id,
                board_version,
            } => {
                let (entries, latest_version, _) =
                    proto_fetch_group_pinned_topics(&s, &request.group_id, 0)
                        .await
                        .unwrap_or_default();
                let topic_type = entries
                    .iter()
                    .find(|e| e.topic_id == *topic_id)
                    .map(|e| e.kind.topic_type_code())
                    .unwrap_or(0);
                let version = if *board_version > 0 {
                    *board_version
                } else {
                    latest_version
                };
                proto_unpin_group_topic_with_type(
                    &s,
                    &request.group_id,
                    topic_id,
                    topic_type,
                    version,
                )
                .await
            }
            GroupPinAction::MultiUnpin {
                topic_ids,
                board_version,
            } => {
                proto_multi_unpin_group_topics(&s, &request.group_id, topic_ids, *board_version)
                    .await
            }
            GroupPinAction::Reorder {
                topic_ids,
                board_version,
            } => {
                proto_reorder_group_pinned_topics(&s, &request.group_id, topic_ids, *board_version)
                    .await
            }
        };

        match rpc_result {
            Ok(()) => {
                self.refresh_group_board_and_pins(
                    &s,
                    &start_uin,
                    start_epoch,
                    &request.group_id,
                    true,
                )
                .await;
                Ok(())
            }
            Err(err) => Err(self
                .handle_board_rpc_error(
                    "update_group_pins",
                    scope_id,
                    &start_uin,
                    start_epoch,
                    &err,
                )
                .await),
        }
    }

    pub async fn list_reminder_responses(
        self: &Arc<Self>,
        event_id: String,
    ) -> Result<ReminderResponses, CoreErrorDto> {
        let scope_id = Some(event_id.clone());
        if event_id.trim().is_empty() {
            return Err(self.emit_board_invalid_reason(
                "list_reminder_responses",
                scope_id,
                alolite_common::error::CoreErrorReason::InvalidReminderId,
                "invalid reminder id",
            ));
        }

        let (s, start_uin, start_epoch) = self.session_rpc_context();
        match proto_list_reminder_responses(&s, &event_id).await {
            Ok(responses) => {
                if self.store.matches_account_epoch(&start_uin, start_epoch) {
                    self.emit(CoreEvent::ReminderResponsesLoaded {
                        responses: responses.clone(),
                    });
                }
                Ok(responses)
            }
            Err(err) => Err(self
                .handle_board_rpc_error(
                    "list_reminder_responses",
                    scope_id,
                    &start_uin,
                    start_epoch,
                    &err,
                )
                .await),
        }
    }

    pub async fn respond_to_reminder(
        self: &Arc<Self>,
        group_id: String,
        event_id: String,
        response_type: i32,
    ) -> Result<(), CoreErrorDto> {
        let scope_id = Some(group_id.clone());
        if group_id.trim().is_empty() || event_id.trim().is_empty() {
            return Err(self.emit_board_invalid_reason(
                "respond_to_reminder",
                scope_id,
                alolite_common::error::CoreErrorReason::InvalidReminderId,
                "invalid group id or reminder id",
            ));
        }

        let (s, start_uin, start_epoch) = self.session_rpc_context();
        match proto_respond_to_reminder(&s, &group_id, &event_id, response_type).await {
            Ok(()) => {
                if self.store.matches_account_epoch(&start_uin, start_epoch) {
                    if let Ok(responses) = proto_list_reminder_responses(&s, &event_id).await {
                        if self.store.matches_account_epoch(&start_uin, start_epoch) {
                            self.emit(CoreEvent::ReminderResponsesLoaded { responses });
                        }
                    }
                    self.refresh_group_board_and_pins(
                        &s,
                        &start_uin,
                        start_epoch,
                        &group_id,
                        false,
                    )
                    .await;
                }
                Ok(())
            }
            Err(err) => Err(self
                .handle_board_rpc_error(
                    "respond_to_reminder",
                    scope_id,
                    &start_uin,
                    start_epoch,
                    &err,
                )
                .await),
        }
    }

    pub async fn pin_message(
        self: &Arc<Self>,
        thread_id: String,
        is_group: bool,
        msg: ChatMessage,
    ) -> Result<(), CoreErrorDto> {
        let scope_id = Some(thread_id.clone());
        let (s, start_uin, start_epoch) = self.session_rpc_context();
        match proto_pin_chat_message(&s, &thread_id, is_group, &msg, &start_uin).await {
            Ok(()) => {
                if is_group {
                    self.refresh_group_board_and_pins(
                        &s,
                        &start_uin,
                        start_epoch,
                        &thread_id,
                        true,
                    )
                    .await;
                } else {
                    self.sync_thread_pinned_messages(
                        &s,
                        &start_uin,
                        start_epoch,
                        &thread_id,
                        false,
                    )
                    .await;
                }
                Ok(())
            }
            Err(err) => Err(self
                .handle_board_rpc_error("pin_message", scope_id, &start_uin, start_epoch, &err)
                .await),
        }
    }

    pub async fn unpin_message(
        self: &Arc<Self>,
        thread_id: String,
        is_group: bool,
        msg: ChatMessage,
    ) -> Result<(), CoreErrorDto> {
        let scope_id = Some(thread_id.clone());
        let (s, start_uin, start_epoch) = self.session_rpc_context();
        match proto_unpin_chat_message(&s, &thread_id, is_group, &msg).await {
            Ok(()) => {
                if is_group {
                    self.refresh_group_board_and_pins(
                        &s,
                        &start_uin,
                        start_epoch,
                        &thread_id,
                        true,
                    )
                    .await;
                } else {
                    self.sync_thread_pinned_messages(
                        &s,
                        &start_uin,
                        start_epoch,
                        &thread_id,
                        false,
                    )
                    .await;
                }
                Ok(())
            }
            Err(err) => Err(self
                .handle_board_rpc_error("unpin_message", scope_id, &start_uin, start_epoch, &err)
                .await),
        }
    }

    pub async fn list_oneone_reminders(
        self: &Arc<Self>,
        thread_id: String,
    ) -> Result<Vec<OneOnOneReminder>, CoreErrorDto> {
        let scope_id = Some(thread_id.clone());
        if thread_id.trim().is_empty() {
            return Err(self.emit_board_invalid_reason(
                "list_oneone_reminders",
                scope_id,
                alolite_common::error::CoreErrorReason::InvalidOneOnOneThreadId,
                "invalid 1:1 conversation id",
            ));
        }
        let (s, start_uin, start_epoch) = self.session_rpc_context();
        match proto_list_oneone_reminders(&s, &thread_id, 1, 20).await {
            Ok(reminders) => {
                if self.store.matches_account_epoch(&start_uin, start_epoch) {
                    self.emit(CoreEvent::OneOnOneRemindersLoaded {
                        thread_id,
                        reminders: reminders.clone(),
                    });
                }
                Ok(reminders)
            }
            Err(err) => Err(self
                .handle_board_rpc_error(
                    "list_oneone_reminders",
                    scope_id,
                    &start_uin,
                    start_epoch,
                    &err,
                )
                .await),
        }
    }

    async fn refresh_oneone_reminders(
        self: &Arc<Self>,
        s: &alolite_protocol::Session,
        thread_id: String,
        start_uin: &str,
        start_epoch: u64,
    ) {
        if !self.store.matches_account_epoch(start_uin, start_epoch) {
            return;
        }
        match proto_list_oneone_reminders(s, &thread_id, 1, 20).await {
            Ok(reminders) => {
                if self.store.matches_account_epoch(start_uin, start_epoch) {
                    self.emit(CoreEvent::OneOnOneRemindersLoaded {
                        thread_id,
                        reminders,
                    });
                }
            }
            Err(err) => {
                alolite_common::logger::log_error(
                    "core::oneone_reminders::refresh",
                    &err.to_string(),
                );
            }
        }
    }

    async fn refresh_personal_todos(
        self: &Arc<Self>,
        s: &alolite_protocol::Session,
        start_uin: &str,
        start_epoch: u64,
    ) {
        if !self.store.matches_account_epoch(start_uin, start_epoch) {
            return;
        }
        match proto_list_personal_todos(s).await {
            Ok(page) => {
                if self.store.matches_account_epoch(start_uin, start_epoch) {
                    self.emit(CoreEvent::PersonalTodosLoaded {
                        todos: page.todos,
                        scroll_id: page.scroll_id,
                        feature_disabled: page.feature_disabled,
                    });
                }
            }
            Err(err) => {
                alolite_common::logger::log_error(
                    "core::personal_todos::refresh",
                    &err.to_string(),
                );
            }
        }
    }

    pub async fn save_oneone_reminder(
        self: &Arc<Self>,
        request: SaveOneOnOneReminderRequest,
    ) -> Result<OneOnOneReminder, CoreErrorDto> {
        let scope_id = Some(request.thread_id.clone());
        if let Err(err) = request.validate() {
            return Err(self.emit_board_invalid_input(
                "save_oneone_reminder",
                scope_id,
                err.to_string(),
            ));
        }
        let (s, start_uin, start_epoch) = self.session_rpc_context();
        match proto_save_oneone_reminder(&s, &request).await {
            Ok(reminder) => {
                self.refresh_oneone_reminders(&s, request.thread_id, &start_uin, start_epoch)
                    .await;
                Ok(reminder)
            }
            Err(err) => Err(self
                .handle_board_rpc_error(
                    "save_oneone_reminder",
                    scope_id,
                    &start_uin,
                    start_epoch,
                    &err,
                )
                .await),
        }
    }

    pub async fn remove_oneone_reminder(
        self: &Arc<Self>,
        thread_id: String,
        reminder_id: String,
    ) -> Result<(), CoreErrorDto> {
        let scope_id = Some(thread_id.clone());
        if thread_id.trim().is_empty() || reminder_id.trim().is_empty() {
            return Err(self.emit_board_invalid_reason(
                "remove_oneone_reminder",
                scope_id,
                alolite_common::error::CoreErrorReason::InvalidReminderId,
                "invalid thread id or reminder id",
            ));
        }
        let (s, start_uin, start_epoch) = self.session_rpc_context();
        match proto_remove_oneone_reminder(&s, &thread_id, &reminder_id).await {
            Ok(()) => {
                self.refresh_oneone_reminders(&s, thread_id, &start_uin, start_epoch)
                    .await;
                Ok(())
            }
            Err(err) => Err(self
                .handle_board_rpc_error(
                    "remove_oneone_reminder",
                    scope_id,
                    &start_uin,
                    start_epoch,
                    &err,
                )
                .await),
        }
    }

    pub async fn list_personal_todos(
        self: &Arc<Self>,
    ) -> Result<PersonalTodoVerifyPage, CoreErrorDto> {
        let scope_id = Some(PERSONAL_TODOS_SCOPE.to_string());
        let (s, start_uin, start_epoch) = self.session_rpc_context();
        match proto_list_personal_todos(&s).await {
            Ok(page) => {
                if self.store.matches_account_epoch(&start_uin, start_epoch) {
                    self.emit(CoreEvent::PersonalTodosLoaded {
                        todos: page.todos.clone(),
                        scroll_id: page.scroll_id.clone(),
                        feature_disabled: page.feature_disabled,
                    });
                }
                Ok(page)
            }
            Err(err) => Err(self
                .handle_board_rpc_error(
                    "list_personal_todos",
                    scope_id,
                    &start_uin,
                    start_epoch,
                    &err,
                )
                .await),
        }
    }

    pub async fn save_personal_todo(
        self: &Arc<Self>,
        request: SavePersonalTodoRequest,
    ) -> Result<PersonalTodo, CoreErrorDto> {
        let scope_id = Some(PERSONAL_TODOS_SCOPE.to_string());
        if let Err(err) = request.validate() {
            return Err(self.emit_board_invalid_input(
                "save_personal_todo",
                scope_id,
                err.to_string(),
            ));
        }
        let (s, start_uin, start_epoch) = self.session_rpc_context();
        match proto_save_personal_todo(&s, &request).await {
            Ok(todo) => {
                self.refresh_personal_todos(&s, &start_uin, start_epoch)
                    .await;
                Ok(todo)
            }
            Err(err) => Err(self
                .handle_board_rpc_error(
                    "save_personal_todo",
                    scope_id,
                    &start_uin,
                    start_epoch,
                    &err,
                )
                .await),
        }
    }

    pub async fn update_personal_todo_status(
        self: &Arc<Self>,
        task_id: String,
        status: i32,
    ) -> Result<(), CoreErrorDto> {
        let scope_id = Some(PERSONAL_TODOS_SCOPE.to_string());
        if task_id.trim().is_empty() {
            return Err(self.emit_board_invalid_reason(
                "update_personal_todo_status",
                scope_id,
                alolite_common::error::CoreErrorReason::InvalidTodoId,
                "invalid todo task id",
            ));
        }
        if !matches!(status, 0 | 1) {
            return Err(self.emit_board_invalid_reason(
                "update_personal_todo_status",
                scope_id,
                alolite_common::error::CoreErrorReason::InvalidTodoStatus,
                "invalid todo status",
            ));
        }
        let (s, start_uin, start_epoch) = self.session_rpc_context();
        match proto_update_personal_todo_status(&s, &task_id, status).await {
            Ok(()) => {
                self.refresh_personal_todos(&s, &start_uin, start_epoch)
                    .await;
                Ok(())
            }
            Err(err) => Err(self
                .handle_board_rpc_error(
                    "update_personal_todo_status",
                    scope_id,
                    &start_uin,
                    start_epoch,
                    &err,
                )
                .await),
        }
    }

    pub async fn delete_personal_todo(
        self: &Arc<Self>,
        task_id: String,
    ) -> Result<(), CoreErrorDto> {
        let scope_id = Some(PERSONAL_TODOS_SCOPE.to_string());
        if task_id.trim().is_empty() {
            return Err(self.emit_board_invalid_reason(
                "delete_personal_todo",
                scope_id,
                alolite_common::error::CoreErrorReason::InvalidTodoId,
                "invalid todo task id",
            ));
        }
        let (s, start_uin, start_epoch) = self.session_rpc_context();
        match proto_delete_personal_todo(&s, &task_id).await {
            Ok(()) => {
                self.refresh_personal_todos(&s, &start_uin, start_epoch)
                    .await;
                Ok(())
            }
            Err(err) => Err(self
                .handle_board_rpc_error(
                    "delete_personal_todo",
                    scope_id,
                    &start_uin,
                    start_epoch,
                    &err,
                )
                .await),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::events::{CoreEvent, CoreEventSink};
    use crate::core::ipc::CoreErrorCode;
    use alolite_protocol::messaging::group_board::BoardItemKind;
    use std::sync::Mutex;

    struct RecordingSink {
        events: Mutex<Vec<CoreEvent>>,
    }

    impl RecordingSink {
        fn new() -> Self {
            Self {
                events: Mutex::new(Vec::new()),
            }
        }
    }

    impl CoreEventSink for RecordingSink {
        fn emit(&self, event: CoreEvent) {
            self.events.lock().unwrap().push(event);
        }
    }

    fn build_engine() -> (Arc<CoreEngine>, Arc<RecordingSink>) {
        let session = Session::new(
            alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        let sink = Arc::new(RecordingSink::new());
        let engine = CoreEngine::builder(session)
            .db_path(":memory:")
            .sink(sink.clone())
            .call_audio_mode(crate::core::CallAudioMode::Null)
            .persist_settings(false)
            .build();
        (engine, sink)
    }

    #[tokio::test]
    async fn board_save_rejects_empty_title_and_emits_action_failed() {
        let (engine, sink) = build_engine();
        let err = engine
            .save_group_topic(SaveGroupTopicRequest {
                group_id: "g123".to_string(),
                kind: BoardItemKind::Note,
                title: "   ".to_string(),
                ..Default::default()
            })
            .await
            .unwrap_err();
        assert_eq!(err.code, CoreErrorCode::InvalidInput);
        let events = sink.events.lock().unwrap();
        assert!(events.iter().any(|ev| matches!(
            ev,
            CoreEvent::BoardActionFailed { action, .. } if action == "save_group_topic"
        )));
    }

    #[tokio::test]
    async fn board_update_pins_rejects_empty_topic_list() {
        let (engine, sink) = build_engine();
        let err = engine
            .update_group_pins(UpdateGroupPinsRequest {
                group_id: "g123".to_string(),
                action: GroupPinAction::Reorder {
                    topic_ids: vec![],
                    board_version: 1,
                },
            })
            .await
            .unwrap_err();
        assert_eq!(err.code, CoreErrorCode::InvalidInput);
        let events = sink.events.lock().unwrap();
        assert!(events.iter().any(|ev| matches!(
            ev,
            CoreEvent::BoardActionFailed { action, .. } if action == "update_group_pins"
        )));
    }

    #[tokio::test]
    async fn board_list_reminder_responses_rejects_empty_event_id() {
        let (engine, _) = build_engine();
        let err = engine
            .list_reminder_responses("  ".to_string())
            .await
            .unwrap_err();
        assert_eq!(err.code, CoreErrorCode::InvalidInput);
    }

    #[tokio::test]
    async fn board_save_oneone_reminder_rejects_invalid_start_time() {
        let (engine, _) = build_engine();
        let err = engine
            .save_oneone_reminder(SaveOneOnOneReminderRequest {
                thread_id: "user-2".to_string(),
                title: "Nhắc hẹn".to_string(),
                start_time: 0,
                ..Default::default()
            })
            .await
            .unwrap_err();
        assert_eq!(err.code, CoreErrorCode::InvalidInput);
    }

    #[tokio::test]
    async fn board_save_personal_todo_rejects_empty_content() {
        let (engine, _) = build_engine();
        let err = engine
            .save_personal_todo(SavePersonalTodoRequest {
                content: "   ".to_string(),
                ..Default::default()
            })
            .await
            .unwrap_err();
        assert_eq!(err.code, CoreErrorCode::InvalidInput);
    }

    #[tokio::test]
    async fn board_update_personal_todo_status_rejects_invalid_status() {
        let (engine, sink) = build_engine();
        let err = engine
            .update_personal_todo_status("todo-1".to_string(), 5)
            .await
            .unwrap_err();
        assert_eq!(err.code, CoreErrorCode::InvalidInput);
        let events = sink.events.lock().unwrap();
        assert!(events.iter().any(|ev| matches!(
            ev,
            CoreEvent::BoardActionFailed { action, scope_id, .. }
                if action == "update_personal_todo_status"
                    && scope_id.as_deref() == Some(PERSONAL_TODOS_SCOPE)
        )));
    }

    #[tokio::test]
    async fn board_remove_oneone_reminder_rejects_empty_ids() {
        let (engine, _) = build_engine();
        let err = engine
            .remove_oneone_reminder("peer-1".to_string(), "  ".to_string())
            .await
            .unwrap_err();
        assert_eq!(err.code, CoreErrorCode::InvalidInput);
    }
}
