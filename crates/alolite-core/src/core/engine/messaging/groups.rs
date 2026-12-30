use super::super::CoreEngine;
use crate::core::events::CoreEvent;

impl CoreEngine {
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

    pub(in crate::core::engine) async fn remove_dispersed_or_left_group(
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

    pub(in crate::core::engine) async fn refresh_group_thread(&self, group_id: &str) {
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
}
