use std::sync::Arc;

use crate::core::events::CoreEvent;
use crate::core::ipc::CoreErrorDto;
use crate::protocol::messaging::polls::{
    add_poll_option as proto_add_poll_option, create_poll as proto_create_poll,
    get_poll_detail as proto_get_poll_detail, lock_poll as proto_lock_poll,
    share_poll as proto_share_poll, vote_poll as proto_vote_poll, CreatePollRequest, PollDetail,
    PollRealtimeUpdate,
};

use super::CoreEngine;

impl CoreEngine {
    pub(super) fn emit_poll_realtime_updates(&self, updates: Vec<PollRealtimeUpdate>) {
        for update in updates {
            let embedded = update.detail.clone();
            self.emit(CoreEvent::PollRealtimeUpdated { update });
            if let Some(poll) = embedded {
                self.emit(CoreEvent::PollUpdated { poll });
            }
        }
    }

    fn emit_poll_invalid_input(
        &self,
        action: &str,
        poll_id: Option<i64>,
        msg: impl Into<String>,
    ) -> CoreErrorDto {
        let error = msg.into();
        self.emit(CoreEvent::PollActionFailed {
            action: action.into(),
            poll_id,
            error: error.clone(),
        });
        CoreErrorDto::invalid_input(error)
    }

    async fn handle_poll_rpc_error(
        self: &Arc<Self>,
        action: &str,
        poll_id: Option<i64>,
        start_uin: &str,
        start_epoch: u64,
        err: &anyhow::Error,
        expiry_notice: &str,
    ) -> CoreErrorDto {
        let err_s = err.to_string();
        crate::logger::log_error(&format!("core::{action}"), &err_s);
        if self.store.matches_account_epoch(start_uin, start_epoch) {
            self.emit(CoreEvent::PollActionFailed {
                action: action.into(),
                poll_id,
                error: err_s.clone(),
            });
            // Best-effort session expiry transition; error is already returned to caller.
            let _ = self
                .handle_rpc_expiry_if_needed(start_uin, start_epoch, err, expiry_notice)
                .await;
        }
        CoreErrorDto::from_error(&err_s)
    }

    pub async fn create_poll(
        self: &Arc<Self>,
        request: CreatePollRequest,
    ) -> Result<PollDetail, CoreErrorDto> {
        if let Err(err) = request.validate() {
            return Err(self.emit_poll_invalid_input("create_poll", None, err.to_string()));
        }

        let (s, start_uin, start_epoch) = self.session_rpc_context();
        match proto_create_poll(&s, &request).await {
            Ok(poll) => {
                if self.store.matches_account_epoch(&start_uin, start_epoch) {
                    self.emit(CoreEvent::PollCreated { poll: poll.clone() });
                }
                Ok(poll)
            }
            Err(err) => Err(self
                .handle_poll_rpc_error(
                    "create_poll",
                    None,
                    &start_uin,
                    start_epoch,
                    &err,
                    "Không thể tạo bình chọn vì phiên zpw_sek đã hết hạn",
                )
                .await),
        }
    }

    pub async fn get_poll_detail(
        self: &Arc<Self>,
        poll_id: i64,
    ) -> Result<PollDetail, CoreErrorDto> {
        if poll_id <= 0 {
            return Err(self.emit_poll_invalid_input(
                "get_poll_detail",
                Some(poll_id),
                "Invalid poll_id: must be > 0",
            ));
        }

        let (s, start_uin, start_epoch) = self.session_rpc_context();
        match proto_get_poll_detail(&s, poll_id).await {
            Ok(poll) => {
                if self.store.matches_account_epoch(&start_uin, start_epoch) {
                    self.emit(CoreEvent::PollDetailLoaded { poll: poll.clone() });
                }
                Ok(poll)
            }
            Err(err) => Err(self
                .handle_poll_rpc_error(
                    "get_poll_detail",
                    Some(poll_id),
                    &start_uin,
                    start_epoch,
                    &err,
                    "Không thể tải bình chọn vì phiên zpw_sek đã hết hạn",
                )
                .await),
        }
    }

    pub async fn vote_poll(
        self: &Arc<Self>,
        poll_id: i64,
        option_ids: Vec<i64>,
    ) -> Result<(), CoreErrorDto> {
        if poll_id <= 0 {
            return Err(self.emit_poll_invalid_input(
                "vote_poll",
                Some(poll_id),
                "Invalid poll_id: must be > 0",
            ));
        }

        let (s, start_uin, start_epoch) = self.session_rpc_context();
        match proto_vote_poll(&s, poll_id, &option_ids).await {
            Ok(maybe_poll) => {
                if !self.store.matches_account_epoch(&start_uin, start_epoch) {
                    return Ok(());
                }
                // Best-effort refresh when `/api/poll/vote` returns an ack without full options.
                let poll = match maybe_poll {
                    Some(p) => Some(p),
                    None => proto_get_poll_detail(&s, poll_id).await.ok(),
                };
                if let Some(poll) = poll {
                    if self.store.matches_account_epoch(&start_uin, start_epoch) {
                        self.emit(CoreEvent::PollUpdated { poll });
                    }
                }
                Ok(())
            }
            Err(err) => Err(self
                .handle_poll_rpc_error(
                    "vote_poll",
                    Some(poll_id),
                    &start_uin,
                    start_epoch,
                    &err,
                    "Không thể bình chọn vì phiên zpw_sek đã hết hạn",
                )
                .await),
        }
    }

    pub async fn add_poll_option(
        self: &Arc<Self>,
        poll_id: i64,
        new_options: Vec<String>,
        voted_option_ids: Vec<i64>,
    ) -> Result<(), CoreErrorDto> {
        if poll_id <= 0 || !new_options.iter().any(|o| !o.trim().is_empty()) {
            return Err(self.emit_poll_invalid_input(
                "add_poll_option",
                Some(poll_id),
                "Invalid poll option request",
            ));
        }

        let (s, start_uin, start_epoch) = self.session_rpc_context();
        match proto_add_poll_option(&s, poll_id, &new_options, &voted_option_ids).await {
            Ok(maybe_poll) => {
                if !self.store.matches_account_epoch(&start_uin, start_epoch) {
                    return Ok(());
                }
                // Best-effort refresh when `/api/poll/option/add` returns an ack without full options.
                let poll = match maybe_poll {
                    Some(p) => Some(p),
                    None => proto_get_poll_detail(&s, poll_id).await.ok(),
                };
                if let Some(poll) = poll {
                    if self.store.matches_account_epoch(&start_uin, start_epoch) {
                        self.emit(CoreEvent::PollUpdated { poll });
                    }
                }
                Ok(())
            }
            Err(err) => Err(self
                .handle_poll_rpc_error(
                    "add_poll_option",
                    Some(poll_id),
                    &start_uin,
                    start_epoch,
                    &err,
                    "Không thể thêm phương án bình chọn vì phiên zpw_sek đã hết hạn",
                )
                .await),
        }
    }

    pub async fn share_poll(self: &Arc<Self>, poll_id: i64) -> Result<(), CoreErrorDto> {
        if poll_id <= 0 {
            return Err(self.emit_poll_invalid_input(
                "share_poll",
                Some(poll_id),
                "Invalid poll_id: must be > 0",
            ));
        }

        let (s, start_uin, start_epoch) = self.session_rpc_context();
        match proto_share_poll(&s, poll_id).await {
            Ok(_) => {
                if self.store.matches_account_epoch(&start_uin, start_epoch) {
                    self.emit(CoreEvent::PollShared { poll_id });
                }
                Ok(())
            }
            Err(err) => Err(self
                .handle_poll_rpc_error(
                    "share_poll",
                    Some(poll_id),
                    &start_uin,
                    start_epoch,
                    &err,
                    "Không thể chia sẻ bình chọn vì phiên zpw_sek đã hết hạn",
                )
                .await),
        }
    }

    pub async fn lock_poll(self: &Arc<Self>, poll_id: i64) -> Result<(), CoreErrorDto> {
        if poll_id <= 0 {
            return Err(self.emit_poll_invalid_input(
                "lock_poll",
                Some(poll_id),
                "Invalid poll_id: must be > 0",
            ));
        }

        let (s, start_uin, start_epoch) = self.session_rpc_context();
        match proto_lock_poll(&s, poll_id).await {
            Ok(_) => {
                if !self.store.matches_account_epoch(&start_uin, start_epoch) {
                    return Ok(());
                }
                self.emit(CoreEvent::PollLocked { poll_id });
                // Best-effort refresh so subscribers receive the locked poll snapshot.
                if let Ok(poll) = proto_get_poll_detail(&s, poll_id).await {
                    if self.store.matches_account_epoch(&start_uin, start_epoch) {
                        self.emit(CoreEvent::PollUpdated { poll });
                    }
                }
                Ok(())
            }
            Err(err) => Err(self
                .handle_poll_rpc_error(
                    "lock_poll",
                    Some(poll_id),
                    &start_uin,
                    start_epoch,
                    &err,
                    "Không thể khóa bình chọn vì phiên zpw_sek đã hết hạn",
                )
                .await),
        }
    }
}
