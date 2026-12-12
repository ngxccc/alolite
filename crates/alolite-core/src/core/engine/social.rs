use super::CoreEngine;
use crate::core::events::CoreEvent;
use crate::core::ipc::{CoreErrorCode, CoreErrorDto, CoreErrorReason};
use alolite_protocol::social::friends::{
    accept_friend_request, block_user, check_friendship_status, dismiss_friend_recommendation,
    find_user_by_phone, get_incoming_friend_requests, get_user_online_status, get_user_profile,
    reject_friend_request, remove_friend, report_user, send_friend_request, unblock_user,
    undo_friend_request, FriendshipStatus, UserProfileDetail,
};

impl CoreEngine {
    pub async fn fetch_user_profile(
        &self,
        user_id: String,
    ) -> Result<UserProfileDetail, crate::core::ipc::CoreErrorDto> {
        let s = self.session_snapshot();
        get_user_profile(&s, &user_id)
            .await
            .map_err(crate::core::ipc::CoreErrorDto::from_anyhow)
    }

    pub async fn update_my_profile(
        &self,
        name: String,
        gender: i64,
        dob: String,
        status: Option<String>,
    ) -> Result<(), crate::core::ipc::CoreErrorDto> {
        let s = self.session_snapshot();
        let ack = alolite_protocol::social::friends::update_my_profile(
            &s,
            &name,
            gender,
            &dob,
            status.as_deref(),
        )
        .await
        .map_err(crate::core::ipc::CoreErrorDto::from_anyhow)?;
        let code = ack.error_code.unwrap_or(0);
        if code == 0 {
            Ok(())
        } else {
            let msg = ack
                .error_message
                .as_deref()
                .map(str::trim)
                .filter(|m| !m.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("Cập nhật thông tin thất bại (mã {code})"));
            Err(crate::core::ipc::CoreErrorDto::from_error(msg))
        }
    }

    pub async fn block_user(&self, user_id: String) -> Result<(), CoreErrorDto> {
        let s = self.session_snapshot();
        let ack = block_user(&s, &user_id)
            .await
            .map_err(CoreErrorDto::from_anyhow)?;
        if !ack.is_ok() {
            return Err(match ack.error_message {
                Some(msg) if !msg.trim().is_empty() => {
                    CoreErrorDto::new(CoreErrorCode::Protocol, msg)
                }
                _ => CoreErrorDto::with_reason(
                    CoreErrorCode::Protocol,
                    CoreErrorReason::BlockUserFailed,
                    "failed to block user",
                ),
            });
        }
        Ok(())
    }

    pub async fn unblock_user(&self, user_id: String) -> Result<(), CoreErrorDto> {
        let s = self.session_snapshot();
        let ack = unblock_user(&s, &user_id)
            .await
            .map_err(CoreErrorDto::from_anyhow)?;
        if !ack.is_ok() {
            return Err(match ack.error_message {
                Some(msg) if !msg.trim().is_empty() => {
                    CoreErrorDto::new(CoreErrorCode::Protocol, msg)
                }
                _ => CoreErrorDto::with_reason(
                    CoreErrorCode::Protocol,
                    CoreErrorReason::UnblockUserFailed,
                    "failed to unblock user",
                ),
            });
        }
        Ok(())
    }

    pub async fn remove_friend(&self, user_id: String) -> Result<(), CoreErrorDto> {
        let s = self.session_snapshot();
        let ack = remove_friend(&s, &user_id)
            .await
            .map_err(CoreErrorDto::from_anyhow)?;
        if !ack.is_ok() {
            return Err(match ack.error_message {
                Some(msg) if !msg.trim().is_empty() => {
                    CoreErrorDto::new(CoreErrorCode::Protocol, msg)
                }
                _ => CoreErrorDto::with_reason(
                    CoreErrorCode::Protocol,
                    CoreErrorReason::RemoveFriendFailed,
                    "failed to remove friend",
                ),
            });
        }
        self.emit(CoreEvent::FriendStatusChecked {
            user_id,
            status: FriendshipStatus::Stranger,
            online: None,
        });
        Ok(())
    }

    pub async fn report_user(
        &self,
        user_id: String,
        reason: i64,
        content: Option<String>,
    ) -> Result<(), CoreErrorDto> {
        let s = self.session_snapshot();
        let ack = report_user(&s, &user_id, reason, content.as_deref())
            .await
            .map_err(CoreErrorDto::from_anyhow)?;
        if !ack.is_ok() {
            return Err(match ack.error_message {
                Some(msg) if !msg.trim().is_empty() => {
                    CoreErrorDto::new(CoreErrorCode::Protocol, msg)
                }
                _ => CoreErrorDto::with_reason(
                    CoreErrorCode::Protocol,
                    CoreErrorReason::ReportUserFailed,
                    "failed to report user",
                ),
            });
        }
        Ok(())
    }

    pub async fn check_friend_status(&self, user_id: String) {
        let s = self.session_snapshot();
        let show_online_status = self.settings().show_online_status;
        let status_res = check_friendship_status(&s, &user_id).await;
        let online_opt = if show_online_status {
            get_user_online_status(&s, &user_id).await.ok()
        } else {
            Some((false, String::new()))
        };
        if let Ok(status) = status_res {
            self.emit(CoreEvent::FriendStatusChecked {
                user_id,
                status,
                online: online_opt,
            });
        }
    }

    pub async fn accept_friend(&self, user_id: String, user_name: String) {
        let s = self.session_snapshot();
        match accept_friend_request(&s, &user_id).await {
            Ok(_) => {
                self.emit(CoreEvent::FriendStatusChecked {
                    user_id,
                    status: FriendshipStatus::Friend,
                    online: None,
                });
                self.emit(CoreEvent::StatusUpdate(format!(
                    "Đã đồng ý kết bạn với {user_name}!"
                )));
            }
            Err(e) => {
                self.emit(CoreEvent::StatusUpdate(format!(
                    "Không thể đồng ý kết bạn với {user_name}: {e}"
                )));
            }
        }
    }

    pub async fn reject_friend(&self, user_id: String, user_name: String) {
        let s = self.session_snapshot();
        if reject_friend_request(&s, &user_id).await.is_ok() {
            self.emit(CoreEvent::FriendStatusChecked {
                user_id,
                status: FriendshipStatus::Stranger,
                online: None,
            });
            self.emit(CoreEvent::StatusUpdate(format!(
                "Đã từ chối lời mời kết bạn của {user_name}."
            )));
        }
    }

    pub async fn undo_friend(&self, user_id: String, user_name: String) {
        let s = self.session_snapshot();
        if undo_friend_request(&s, &user_id).await.is_ok() {
            self.emit(CoreEvent::FriendStatusChecked {
                user_id,
                status: FriendshipStatus::Stranger,
                online: None,
            });
            self.emit(CoreEvent::StatusUpdate(format!(
                "Đã hủy lời mời kết bạn tới {user_name}."
            )));
        }
    }

    pub async fn add_friend(&self, user_id: String, user_name: String) {
        let s = self.session_snapshot();
        if accept_friend_request(&s, &user_id).await.is_ok() {
            self.emit(CoreEvent::FriendStatusChecked {
                user_id,
                status: FriendshipStatus::Friend,
                online: None,
            });
            self.emit(CoreEvent::StatusUpdate(format!(
                "Đã đồng ý kết bạn với {user_name}!"
            )));
            return;
        }
        match send_friend_request(&s, &user_id, "Xin chào, kết bạn với mình nhé!").await {
            Ok(_) => {
                self.emit(CoreEvent::FriendStatusChecked {
                    user_id: user_id.clone(),
                    status: FriendshipStatus::OutgoingPending,
                    online: None,
                });
                self.emit(CoreEvent::StatusUpdate(format!(
                    "Đã gửi lời mời kết bạn tới {user_name} ({user_id})."
                )));
            }
            Err(e) => {
                self.emit(CoreEvent::StatusUpdate(format!(
                    "Không thể gửi lời mời kết bạn tới {user_name}: {e}"
                )));
            }
        }
    }

    pub async fn lookup_phone(&self, phone: String) {
        let s = self.session_snapshot();
        match find_user_by_phone(&s, &phone).await {
            Ok(profile) => self.emit(CoreEvent::PhoneLookupSuccess(profile)),
            Err(e) => {
                alolite_common::logger::log_error("core::lookup_phone", &e.to_string());
                let dto = crate::core::ipc::CoreErrorDto::from_anyhow(e);
                self.emit(CoreEvent::PhoneLookupFailed {
                    error: dto.message,
                    reason: dto.reason,
                    params: dto.params,
                });
            }
        }
    }

    pub async fn dismiss_recommendation(&self, user_id: String) {
        let s = self.session_snapshot();
        if dismiss_friend_recommendation(&s, &user_id).await.is_ok() {
            self.emit(CoreEvent::FriendStatusChecked {
                user_id,
                status: FriendshipStatus::Stranger,
                online: None,
            });
        }
    }

    pub async fn get_friend_requests(&self) {
        let s = self.session_snapshot();
        match get_incoming_friend_requests(&s).await {
            Ok(requests) => self.emit(CoreEvent::FriendRequestsLoaded(requests)),
            Err(e) => {
                alolite_common::logger::log_error("core::get_friend_requests", &e.to_string());
                self.emit(CoreEvent::FriendRequestsLoaded(Vec::new()));
            }
        }
    }
}

use std::collections::HashMap;

use super::store_handle::StoreHandle;
use alolite_protocol::messaging::Thread;
use alolite_protocol::session::Session;
use alolite_protocol::social::aliases::{
    apply_contact_aliases_to_threads, fetch_contact_aliases, remove_contact_alias,
    update_contact_alias,
};
use alolite_protocol::social::groups::get_mini_profiles;

fn restore_original_names_for_uids(
    threads: &mut [Thread],
    restored: &HashMap<String, String>,
    removed_old_aliases: &HashMap<String, String>,
    send2me_id: &str,
) {
    if restored.is_empty() {
        return;
    }
    for t in threads.iter_mut() {
        let is_cloud = !send2me_id.is_empty() && t.id == send2me_id;
        if !t.is_group && !is_cloud && !t.name.contains("Cloud của tôi") {
            if let Some(name) = restored.get(&t.id) {
                t.name = name.clone();
            }
        }
        for member in &mut t.presentation.members {
            if let Some(name) = restored.get(&member.id) {
                member.name = name.clone();
            }
        }
        let resolved_last_sender_id = if !t.presentation.last_sender_id.is_empty() {
            Some(t.presentation.last_sender_id.clone())
        } else {
            t.messages
                .last()
                .and_then(|m| m.sender_id.as_deref())
                .filter(|id| !id.is_empty())
                .or_else(|| {
                    (!t.presentation.last_sender.is_empty()
                        && t.presentation
                            .last_sender
                            .chars()
                            .all(|c| c.is_ascii_digit()))
                    .then_some(t.presentation.last_sender.as_str())
                })
                .or_else(|| {
                    (!t.is_group && !t.presentation.last_outgoing && !is_cloud)
                        .then_some(t.id.as_str())
                })
                .map(str::to_string)
        };
        if let Some(uid) = resolved_last_sender_id {
            if let Some(name) = restored.get(&uid) {
                t.presentation.last_sender = name.clone();
                if t.presentation.last_sender_id.is_empty() {
                    t.presentation.last_sender_id = uid;
                }
            }
        }
        let msg_senders: HashMap<String, String> = t
            .messages
            .iter()
            .filter_map(|m| {
                let uid = m
                    .sender_id
                    .as_deref()
                    .filter(|id| !id.is_empty())
                    .or_else(|| {
                        (!m.sender.is_empty() && m.sender.chars().all(|c| c.is_ascii_digit()))
                            .then_some(m.sender.as_str())
                    })?;
                restored.get(uid).map(|name| (m.id.clone(), name.clone()))
            })
            .collect();
        for msg in &mut t.messages {
            let uid = msg
                .sender_id
                .as_deref()
                .filter(|id| !id.is_empty())
                .or_else(|| {
                    (!msg.sender.is_empty() && msg.sender.chars().all(|c| c.is_ascii_digit()))
                        .then_some(msg.sender.as_str())
                });
            if let Some(uid) = uid {
                if let Some(name) = restored.get(uid) {
                    msg.sender = name.clone();
                }
            }
            if let Some(reply_sender) = msg.reply_to_sender.as_deref() {
                if !reply_sender.is_empty() && reply_sender.chars().all(|c| c.is_ascii_digit()) {
                    if let Some(name) = restored.get(reply_sender) {
                        msg.reply_to_sender = Some(name.clone());
                        continue;
                    }
                }
            }
            if let Some(reply_id) = msg.reply_to_id.as_deref() {
                if let Some(name) = msg_senders.get(reply_id) {
                    msg.reply_to_sender = Some(name.clone());
                    continue;
                }
            }
            if let Some(reply_sender) = msg.reply_to_sender.as_deref() {
                if let Some(uid) = removed_old_aliases.get(reply_sender) {
                    if let Some(name) = restored.get(uid) {
                        msg.reply_to_sender = Some(name.clone());
                    }
                }
            }
        }
    }
}

async fn fetch_restored_names_chunked(
    s: &Session,
    removed_uids: &[String],
) -> HashMap<String, String> {
    let mut restored = HashMap::new();
    for chunk in removed_uids.chunks(50) {
        if let Ok(profiles) = get_mini_profiles(s, chunk).await {
            for (uid, profile) in profiles {
                if let Some(name) = profile.display_name() {
                    restored.insert(uid, name);
                }
            }
        }
    }
    restored
}

impl CoreEngine {
    pub(super) async fn sync_contact_aliases_from_server(
        &self,
        s: &Session,
        uin: &str,
        expected_epoch: u64,
        src: i32,
    ) {
        let _alias_guard = self.alias_sync_lock.lock().await;
        let new_aliases = match fetch_contact_aliases(s, src).await {
            Ok(map) => map,
            Err(e) => {
                alolite_common::logger::log_error("core::sync_contact_aliases", &e.to_string());
                return;
            }
        };
        if !self.store.matches_account_epoch(uin, expected_epoch) {
            return;
        }
        let prev_aliases = self.contact_aliases_snapshot();
        let removed_uids: Vec<String> = prev_aliases
            .keys()
            .filter(|uid| !new_aliases.contains_key(*uid))
            .cloned()
            .collect();
        let removed_old_aliases: HashMap<String, String> = removed_uids
            .iter()
            .filter_map(|uid| prev_aliases.get(uid).map(|old| (old.clone(), uid.clone())))
            .collect();

        let restored = if removed_uids.is_empty() {
            HashMap::new()
        } else {
            fetch_restored_names_chunked(s, &removed_uids).await
        };
        if !self.store.matches_account_epoch(uin, expected_epoch) {
            return;
        }

        self.replace_contact_aliases(new_aliases.clone());
        let send2me_id = s
            .login
            .as_ref()
            .map(|l| l.send2me_id.as_str())
            .unwrap_or_default();
        let mut threads = self.list_threads(StoreHandle::PRELOAD_MSGS).await;
        if !self.store.matches_account_epoch(uin, expected_epoch) {
            return;
        }
        restore_original_names_for_uids(&mut threads, &restored, &removed_old_aliases, send2me_id);
        apply_contact_aliases_to_threads(&mut threads, &new_aliases, send2me_id);
        let Ok(threads) = self
            .store
            .persist_alias_updates_for(uin, expected_epoch, threads)
            .await
        else {
            return;
        };
        super::sync_pipeline::merge_known_threads(&self.known_threads, &threads);
        self.emit(CoreEvent::ContactAliasesSynced(new_aliases));
        self.emit(CoreEvent::ThreadsUpdated(threads));
    }

    pub async fn set_contact_alias(&self, friend_id: String, alias: String) -> anyhow::Result<()> {
        let friend_id = friend_id.trim().to_string();
        if friend_id.is_empty() {
            return Err(alolite_common::error::TypedCoreError::with_reason(
                alolite_common::error::CoreErrorCode::InvalidInput,
                alolite_common::error::CoreErrorReason::InvalidUserId,
                "missing contact id",
            )
            .into());
        }
        let trimmed = alias.trim().to_string();
        let _alias_guard = self.alias_sync_lock.lock().await;
        let s = self.session_snapshot();
        let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
        let send2me_id = s
            .login
            .as_ref()
            .map(|l| l.send2me_id.as_str())
            .unwrap_or_default();
        let epoch = self.store.current_epoch();

        let mut restored = HashMap::new();
        let mut removed_old_aliases = HashMap::new();
        if trimmed.is_empty() {
            remove_contact_alias(&s, &friend_id).await?;
            if let Some(old_alias) = self.contact_aliases_snapshot().get(&friend_id).cloned() {
                removed_old_aliases.insert(old_alias, friend_id.clone());
            }
            restored = fetch_restored_names_chunked(&s, std::slice::from_ref(&friend_id)).await;
        } else {
            update_contact_alias(&s, &friend_id, &trimmed).await?;
        }

        if !self.store.matches_account_epoch(&uin, epoch) {
            return Ok(());
        }

        let mut aliases = self.contact_aliases_snapshot();
        if trimmed.is_empty() {
            aliases.remove(&friend_id);
        } else {
            aliases.insert(friend_id.clone(), trimmed);
        }
        self.replace_contact_aliases(aliases.clone());

        let mut threads = self.list_threads(StoreHandle::PRELOAD_MSGS).await;
        if !self.store.matches_account_epoch(&uin, epoch) {
            return Ok(());
        }
        restore_original_names_for_uids(&mut threads, &restored, &removed_old_aliases, send2me_id);
        apply_contact_aliases_to_threads(&mut threads, &aliases, send2me_id);
        let Ok(threads) = self
            .store
            .persist_alias_updates_for(&uin, epoch, threads)
            .await
        else {
            return Ok(());
        };
        super::sync_pipeline::merge_known_threads(&self.known_threads, &threads);
        self.emit(CoreEvent::ContactAliasesSynced(aliases));
        self.emit(CoreEvent::ThreadsUpdated(threads));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alolite_protocol::messaging::threads::{ChatMessage, SidebarMember, SidebarPresentation};

    #[test]
    fn restores_original_names_across_threads_members_last_sender_and_replies() {
        let mut threads = vec![
            Thread {
                id: "1001".into(),
                name: "Anh Minh".into(),
                is_group: false,
                presentation: SidebarPresentation {
                    last_sender: "Anh Minh".into(),
                    last_sender_id: String::new(),
                    last_outgoing: false,
                    ..Default::default()
                },
                messages: vec![ChatMessage {
                    id: "m1".into(),
                    sender: "1001".into(),
                    sender_id: None,
                    text: "hi".into(),
                    ..Default::default()
                }],
                ..Default::default()
            },
            Thread {
                id: "g_200".into(),
                name: "Team".into(),
                is_group: true,
                presentation: SidebarPresentation {
                    members: vec![SidebarMember {
                        id: "1001".into(),
                        name: "Anh Minh".into(),
                        avatar: None,
                    }],
                    last_sender: "Anh Minh".into(),
                    last_sender_id: "1001".into(),
                    ..Default::default()
                },
                messages: vec![ChatMessage {
                    id: "m2".into(),
                    sender: "Em Lan".into(),
                    sender_id: Some("1002".into()),
                    reply_to_id: Some("old_msg".into()),
                    reply_to_sender: Some("Anh Minh".into()),
                    text: "ok".into(),
                    ..Default::default()
                }],
                ..Default::default()
            },
        ];
        let restored = HashMap::from([("1001".to_string(), "Nguyen Van A".to_string())]);
        let removed_old = HashMap::from([("Anh Minh".to_string(), "1001".to_string())]);
        restore_original_names_for_uids(&mut threads, &restored, &removed_old, "");
        assert_eq!(threads[0].name, "Nguyen Van A");
        assert_eq!(threads[0].presentation.last_sender, "Nguyen Van A");
        assert_eq!(threads[0].messages[0].sender, "Nguyen Van A");
        assert_eq!(threads[1].presentation.members[0].name, "Nguyen Van A");
        assert_eq!(threads[1].presentation.last_sender, "Nguyen Van A");
        assert_eq!(
            threads[1].messages[0].reply_to_sender.as_deref(),
            Some("Nguyen Van A")
        );
    }
}
