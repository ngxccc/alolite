use super::CoreEngine;
use crate::core::events::CoreEvent;
use crate::protocol::social::friends::{
    accept_friend_request, check_friendship_status, dismiss_friend_recommendation,
    find_user_by_phone, get_incoming_friend_requests, get_user_online_status,
    reject_friend_request, send_friend_request, undo_friend_request, FriendshipStatus,
};

impl CoreEngine {
    pub async fn check_friend_status(&self, user_id: String) {
        let s = self.session.lock().await.clone();
        let status_res = check_friendship_status(&s, &user_id).await;
        let online_opt = get_user_online_status(&s, &user_id).await.ok();
        if let Ok(status) = status_res {
            self.emit(CoreEvent::FriendStatusChecked {
                user_id,
                status,
                online: online_opt,
            });
        }
    }

    pub async fn accept_friend(&self, user_id: String, user_name: String) {
        let s = self.session.lock().await.clone();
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
        let s = self.session.lock().await.clone();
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
        let s = self.session.lock().await.clone();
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
        let s = self.session.lock().await.clone();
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
        let s = self.session.lock().await.clone();
        match find_user_by_phone(&s, &phone).await {
            Ok(profile) => self.emit(CoreEvent::PhoneLookupSuccess(profile)),
            Err(e) => {
                crate::logger::log_error("core::lookup_phone", &e.to_string());
                self.emit(CoreEvent::PhoneLookupFailed(e.to_string()));
            }
        }
    }

    pub async fn dismiss_recommendation(&self, user_id: String) {
        let s = self.session.lock().await.clone();
        if dismiss_friend_recommendation(&s, &user_id).await.is_ok() {
            self.emit(CoreEvent::FriendStatusChecked {
                user_id,
                status: FriendshipStatus::Stranger,
                online: None,
            });
        }
    }

    pub async fn get_friend_requests(&self) {
        let s = self.session.lock().await.clone();
        match get_incoming_friend_requests(&s).await {
            Ok(requests) => self.emit(CoreEvent::FriendRequestsLoaded(requests)),
            Err(e) => {
                crate::logger::log_error("core::get_friend_requests", &e.to_string());
                self.emit(CoreEvent::FriendRequestsLoaded(Vec::new()));
            }
        }
    }
}

use std::collections::HashMap;

use super::store_handle::StoreHandle;
use crate::protocol::messaging::Thread;
use crate::protocol::session::Session;
use crate::protocol::social::aliases::{
    apply_contact_aliases_to_threads, fetch_contact_aliases, remove_contact_alias,
    update_contact_alias,
};
use crate::protocol::social::groups::get_mini_profiles;

fn restore_original_names_for_uids(
    threads: &mut [Thread],
    restored: &HashMap<String, String>,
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
        if !t.presentation.last_sender_id.is_empty() {
            if let Some(name) = restored.get(&t.presentation.last_sender_id) {
                t.presentation.last_sender = name.clone();
            }
        }
        let msg_senders: HashMap<String, String> = t
            .messages
            .iter()
            .filter_map(|m| {
                let uid = m.sender_id.as_deref()?;
                restored.get(uid).map(|name| (m.id.clone(), name.clone()))
            })
            .collect();
        for msg in &mut t.messages {
            if let Some(uid) = msg.sender_id.as_deref() {
                if let Some(name) = restored.get(uid) {
                    msg.sender = name.clone();
                }
            }
            if let Some(reply_id) = msg.reply_to_id.as_deref() {
                if let Some(name) = msg_senders.get(reply_id) {
                    msg.reply_to_sender = Some(name.clone());
                }
            }
        }
    }
}

impl CoreEngine {
    pub(super) async fn sync_contact_aliases_from_server(
        &self,
        s: &Session,
        uin: &str,
        expected_epoch: u64,
        src: i32,
    ) {
        let new_aliases = match fetch_contact_aliases(s, src).await {
            Ok(map) => map,
            Err(e) => {
                crate::logger::log_error("core::sync_contact_aliases", &e.to_string());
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

        let restored = if removed_uids.is_empty() {
            HashMap::new()
        } else {
            get_mini_profiles(s, &removed_uids)
                .await
                .unwrap_or_default()
                .into_iter()
                .filter_map(|(uid, profile)| profile.display_name().map(|name| (uid, name)))
                .collect()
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
        restore_original_names_for_uids(&mut threads, &restored, send2me_id);
        apply_contact_aliases_to_threads(&mut threads, &new_aliases, send2me_id);
        self.store.persist_threads(threads.clone()).await;
        self.set_known_threads_from_threads(&threads);
        self.emit(CoreEvent::ContactAliasesSynced(new_aliases));
        self.emit(CoreEvent::ThreadsUpdated(threads));
    }

    pub async fn set_contact_alias(&self, friend_id: String, alias: String) -> anyhow::Result<()> {
        let friend_id = friend_id.trim().to_string();
        if friend_id.is_empty() {
            anyhow::bail!("Thiếu ID liên hệ");
        }
        let trimmed = alias.trim().to_string();
        let s = self.session.lock().await.clone();
        let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
        let send2me_id = s
            .login
            .as_ref()
            .map(|l| l.send2me_id.clone())
            .unwrap_or_default();
        let epoch = self.store.current_epoch();

        let mut restored = HashMap::new();
        if trimmed.is_empty() {
            remove_contact_alias(&s, &friend_id).await?;
            if let Ok(profiles) = get_mini_profiles(&s, std::slice::from_ref(&friend_id)).await {
                if let Some(name) = profiles.get(&friend_id).and_then(|p| p.display_name()) {
                    restored.insert(friend_id.clone(), name);
                }
            }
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
        restore_original_names_for_uids(&mut threads, &restored, &send2me_id);
        apply_contact_aliases_to_threads(&mut threads, &aliases, &send2me_id);
        self.store.persist_threads(threads.clone()).await;
        self.set_known_threads_from_threads(&threads);
        self.emit(CoreEvent::ContactAliasesSynced(aliases));
        self.emit(CoreEvent::ThreadsUpdated(threads));
        Ok(())
    }
}
