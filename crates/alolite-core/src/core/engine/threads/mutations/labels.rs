use crate::core::engine::CoreEngine;
use crate::core::events::CoreEvent;
use alolite_protocol::session::Session;

impl CoreEngine {
    fn reconcile_labels_into_settings(
        &self,
        snapshot: &alolite_protocol::messaging::threads::labels::ConversationLabelsSnapshot,
    ) {
        let mapped =
            alolite_protocol::messaging::threads::labels::build_thread_labels_map(&snapshot.labels);
        let mut changed = false;
        let next_settings = self.settings.update_with(|settings| {
            if settings.thread_labels != mapped {
                settings.thread_labels = mapped;
                changed = true;
            }
        });
        if changed {
            self.emit(CoreEvent::SettingsUpdated(next_settings));
        }
    }

    fn apply_synced_conversation_labels(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        snapshot: alolite_protocol::messaging::threads::labels::ConversationLabelsSnapshot,
    ) {
        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return;
        }
        self.replace_conversation_labels(snapshot.clone());
        self.reconcile_labels_into_settings(&snapshot);
        self.emit(CoreEvent::ConversationLabelsSynced(snapshot));
    }

    pub(in crate::core::engine) async fn sync_conversation_labels_for_session(
        &self,
        s: &Session,
        expected_uin: &str,
        expected_epoch: u64,
    ) {
        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return;
        }
        let _guard = self.label_sync_lock.lock().await;
        match alolite_protocol::messaging::threads::labels::fetch_conversation_labels(s).await {
            Ok(snapshot) => {
                self.apply_synced_conversation_labels(expected_uin, expected_epoch, snapshot);
            }
            Err(e) => {
                alolite_common::logger::log_error("core::sync_conversation_labels", &e.to_string());
            }
        }
    }

    pub async fn sync_conversation_labels(&self) -> anyhow::Result<()> {
        let _guard = self.label_sync_lock.lock().await;
        let s = self.session_snapshot();
        let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
        let epoch = self.store.current_epoch();
        let snapshot =
            alolite_protocol::messaging::threads::labels::fetch_conversation_labels(&s).await?;
        self.apply_synced_conversation_labels(&uin, epoch, snapshot);
        Ok(())
    }

    pub async fn set_thread_label(
        &self,
        thread_id: String,
        is_group: bool,
        label_id: Option<u32>,
    ) -> anyhow::Result<()> {
        let _guard = self.label_sync_lock.lock().await;
        let s = self.session_snapshot();
        let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
        let epoch = self.store.current_epoch();
        let current = Some(self.conversation_labels_snapshot());
        let updated =
            alolite_protocol::messaging::threads::labels::update_conversation_labels_with_retry(
                &s,
                current,
                |labels| {
                    alolite_protocol::messaging::threads::labels::apply_thread_label_assignment(
                        labels, &thread_id, is_group, label_id,
                    );
                },
            )
            .await?;
        self.apply_synced_conversation_labels(&uin, epoch, updated);
        Ok(())
    }

    pub async fn save_label_definition(
        &self,
        id: Option<u32>,
        text: String,
        emoji: String,
        color: String,
    ) -> anyhow::Result<()> {
        let trimmed = text.trim().to_string();
        if trimmed.is_empty() {
            return Err(alolite_common::error::TypedCoreError::with_reason(
                alolite_common::error::CoreErrorCode::InvalidInput,
                alolite_common::error::CoreErrorReason::LabelNameEmpty,
                "label name must not be empty",
            )
            .into());
        }
        let _guard = self.label_sync_lock.lock().await;
        let s = self.session_snapshot();
        let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
        let epoch = self.store.current_epoch();
        let current = Some(self.conversation_labels_snapshot());
        let updated =
            alolite_protocol::messaging::threads::labels::update_conversation_labels_with_retry(
                &s,
                current,
                |labels| {
                    alolite_protocol::messaging::threads::labels::upsert_label_definition(
                        labels,
                        id,
                        trimmed.clone(),
                        emoji.clone(),
                        color.clone(),
                    );
                },
            )
            .await?;
        self.apply_synced_conversation_labels(&uin, epoch, updated);
        Ok(())
    }

    pub async fn delete_label_definition(&self, id: u32) -> anyhow::Result<()> {
        let _guard = self.label_sync_lock.lock().await;
        let s = self.session_snapshot();
        let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
        let epoch = self.store.current_epoch();
        let current = Some(self.conversation_labels_snapshot());
        let updated =
            alolite_protocol::messaging::threads::labels::update_conversation_labels_with_retry(
                &s,
                current,
                |labels| {
                    alolite_protocol::messaging::threads::labels::delete_label_definition(
                        labels, id,
                    );
                },
            )
            .await?;
        self.apply_synced_conversation_labels(&uin, epoch, updated);
        Ok(())
    }
}
