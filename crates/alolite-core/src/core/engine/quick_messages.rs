use anyhow::Result;

use crate::core::engine::lifecycle::AtomicFlagGuard;
use crate::core::engine::store_handle::StoreError;
use crate::core::engine::CoreEngine;
use crate::core::events::CoreEvent;
use crate::protocol::business::{
    create_quick_message, delete_quick_messages, is_item_not_found_error, list_quick_messages,
    sort_quick_messages, update_quick_message, QuickMessageCreateDraft, QuickMessageItem,
    QuickMessageListResult, QuickMessageMediaUpdate, QuickMessageUpdateDraft,
    QuickMessagesSnapshot,
};
use crate::protocol::session::Session;

fn upsert_quick_message(snapshot: &mut QuickMessagesSnapshot, item: QuickMessageItem) {
    if let Some(existing) = snapshot.items.iter_mut().find(|x| x.id == item.id) {
        *existing = item;
    } else {
        snapshot.items.push(item);
    }
    sort_quick_messages(&mut snapshot.items);
}

impl CoreEngine {
    pub fn quick_messages_snapshot(&self) -> QuickMessagesSnapshot {
        self.quick_messages
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub(super) fn replace_quick_messages_mirror(&self, snapshot: QuickMessagesSnapshot) {
        if let Ok(mut g) = self.quick_messages.lock() {
            *g = snapshot;
        }
    }

    pub(super) fn clear_quick_messages_cache(&self) {
        if let Ok(mut g) = self.quick_messages.lock() {
            *g = QuickMessagesSnapshot::default();
        }
    }

    fn capture_quick_message_ctx(&self) -> (Session, String, u64) {
        let s = self.session_snapshot();
        let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
        let epoch = self.store.current_epoch();
        (s, uin, epoch)
    }

    pub(super) async fn hydrate_quick_messages_local(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
    ) -> QuickMessagesSnapshot {
        match self
            .store
            .load_quick_messages_for(expected_uin, expected_epoch)
            .await
        {
            Ok(snapshot) => {
                if self
                    .store
                    .matches_account_epoch(expected_uin, expected_epoch)
                {
                    self.replace_quick_messages_mirror(snapshot.clone());
                }
                snapshot
            }
            Err(StoreError::StaleEpoch) => QuickMessagesSnapshot::default(),
            Err(StoreError::Storage(err)) => {
                crate::logger::log_error(
                    "core::quick_messages",
                    &format!("hydrate_quick_messages_local failed: {err}"),
                );
                self.quick_messages_snapshot()
            }
        }
    }

    fn apply_synced_quick_messages(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        snapshot: QuickMessagesSnapshot,
    ) {
        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return;
        }
        self.replace_quick_messages_mirror(snapshot.clone());
        self.emit(CoreEvent::QuickMessagesSynced(snapshot));
    }

    async fn ensure_local_snapshot_loaded(
        &self,
        uin: &str,
        epoch: u64,
    ) -> Result<QuickMessagesSnapshot> {
        let current = self.quick_messages_snapshot();
        if current.version > 0 || !current.items.is_empty() {
            return Ok(current);
        }
        match self.store.load_quick_messages_for(uin, epoch).await {
            Ok(loaded) => {
                if self.store.matches_account_epoch(uin, epoch) {
                    self.replace_quick_messages_mirror(loaded.clone());
                }
                Ok(loaded)
            }
            Err(StoreError::StaleEpoch) => Err(StoreError::StaleEpoch.into()),
            Err(StoreError::Storage(err)) => {
                crate::logger::log_error(
                    "core::quick_messages",
                    &format!("load_quick_messages_for failed: {err}"),
                );
                Ok(current)
            }
        }
    }

    async fn sync_quick_messages_locked(
        &self,
        s: &Session,
        uin: &str,
        epoch: u64,
        force_full: bool,
    ) -> Result<QuickMessagesSnapshot> {
        if !self.store.matches_account_epoch(uin, epoch) {
            return Err(StoreError::StaleEpoch.into());
        }
        let local = self.ensure_local_snapshot_loaded(uin, epoch).await?;
        let request_version = if force_full { 0 } else { local.version };

        let first = list_quick_messages(s, request_version, None).await?;
        let resolved = match first {
            QuickMessageListResult::NotModified { version, .. } => {
                crate::logger::log_tag(
                    "core::quick_messages",
                    crate::logger::LogLevel::Info,
                    &format!("sync not_modified version={version}"),
                );
                return Ok(local);
            }
            QuickMessageListResult::FullSnapshot(snap) => snap,
            QuickMessageListResult::AmbiguousOrRegressed { server_version } => {
                crate::logger::log_tag(
                    "core::quick_messages",
                    crate::logger::LogLevel::Warn,
                    &format!(
                        "ambiguous_or_regressed local_ver={} server_ver={server_version}; falling back to version=0",
                        local.version
                    ),
                );
                match list_quick_messages(s, 0, None).await? {
                    QuickMessageListResult::FullSnapshot(snap) => snap,
                    QuickMessageListResult::NotModified { .. }
                    | QuickMessageListResult::AmbiguousOrRegressed { .. } => return Ok(local),
                }
            }
        };

        if !self.store.matches_account_epoch(uin, epoch) {
            return Err(StoreError::StaleEpoch.into());
        }
        self.store
            .replace_quick_messages_for(uin, epoch, resolved.clone())
            .await
            .map_err(anyhow::Error::from)?;
        self.apply_synced_quick_messages(uin, epoch, resolved.clone());
        crate::logger::log_tag(
            "core::quick_messages",
            crate::logger::LogLevel::Info,
            &format!(
                "sync full_replace local_ver={} server_ver={} count={}",
                local.version,
                resolved.version,
                resolved.items.len()
            ),
        );
        Ok(resolved)
    }

    pub async fn sync_quick_messages(&self, force_full: bool) -> Result<QuickMessagesSnapshot> {
        let _guard = self.quick_message_lock.lock().await;
        let (s, uin, epoch) = self.capture_quick_message_ctx();
        self.sync_quick_messages_locked(&s, &uin, epoch, force_full)
            .await
    }

    pub(super) async fn sync_quick_messages_for_session(
        &self,
        s: &Session,
        expected_uin: &str,
        expected_epoch: u64,
    ) {
        let Some(_flag_guard) = AtomicFlagGuard::try_acquire(&self.quick_messages_syncing) else {
            return;
        };
        let _guard = self.quick_message_lock.lock().await;
        if let Err(err) = self
            .sync_quick_messages_locked(s, expected_uin, expected_epoch, false)
            .await
        {
            if !matches!(
                err.downcast_ref::<StoreError>(),
                Some(StoreError::StaleEpoch)
            ) {
                crate::logger::log_tag(
                    "core::quick_messages",
                    crate::logger::LogLevel::Warn,
                    &format!("background sync failed: {err}"),
                );
            }
        }
    }

    pub async fn create_quick_message_item(
        &self,
        draft: QuickMessageCreateDraft,
    ) -> Result<QuickMessageItem> {
        let _guard = self.quick_message_lock.lock().await;
        let (s, uin, epoch) = self.capture_quick_message_ctx();
        if !self.store.matches_account_epoch(&uin, epoch) {
            return Err(StoreError::StaleEpoch.into());
        }
        let mut next = self.ensure_local_snapshot_loaded(&uin, epoch).await?;
        let res = create_quick_message(&s, &draft).await?;
        if !self.store.matches_account_epoch(&uin, epoch) {
            return Err(StoreError::StaleEpoch.into());
        }
        self.store
            .upsert_quick_message_for(&uin, epoch, res.item.clone(), res.version)
            .await
            .map_err(anyhow::Error::from)?;
        if let Some(ver) = res.version {
            next.version = ver;
        }
        upsert_quick_message(&mut next, res.item.clone());
        self.apply_synced_quick_messages(&uin, epoch, next);
        Ok(res.item)
    }

    pub async fn update_quick_message_item(
        &self,
        item_id: i64,
        draft: QuickMessageUpdateDraft,
    ) -> Result<QuickMessageItem> {
        let _guard = self.quick_message_lock.lock().await;
        let (s, uin, epoch) = self.capture_quick_message_ctx();
        if !self.store.matches_account_epoch(&uin, epoch) {
            return Err(StoreError::StaleEpoch.into());
        }
        let mut next = self.ensure_local_snapshot_loaded(&uin, epoch).await?;
        let existing = next.items.iter().find(|x| x.id == item_id).cloned();

        let (resolved_media, preserved_msg_type) = match &draft.media {
            QuickMessageMediaUpdate::PreserveExisting => (
                existing.as_ref().and_then(|e| e.media_json.clone()),
                existing.as_ref().map(|e| e.msg_type),
            ),
            QuickMessageMediaUpdate::Clear => (None, None),
            QuickMessageMediaUpdate::Replace(raw) => (Some(raw.clone()), None),
        };

        let res = match update_quick_message(
            &s,
            item_id,
            &draft.keyword,
            &draft.title,
            resolved_media.as_deref(),
            preserved_msg_type,
        )
        .await
        {
            Ok(ok) => ok,
            Err(err) => {
                if is_item_not_found_error(&err) {
                    if let Err(resync_err) =
                        self.sync_quick_messages_locked(&s, &uin, epoch, true).await
                    {
                        crate::logger::log_tag(
                            "core::quick_messages",
                            crate::logger::LogLevel::Warn,
                            &format!("resync after 212 failed: {resync_err}"),
                        );
                    }
                }
                return Err(err);
            }
        };

        if !self.store.matches_account_epoch(&uin, epoch) {
            return Err(StoreError::StaleEpoch.into());
        }
        self.store
            .upsert_quick_message_for(&uin, epoch, res.item.clone(), res.version)
            .await
            .map_err(anyhow::Error::from)?;
        if let Some(ver) = res.version {
            next.version = ver;
        }
        upsert_quick_message(&mut next, res.item.clone());
        self.apply_synced_quick_messages(&uin, epoch, next);
        Ok(res.item)
    }

    pub async fn delete_quick_message_items(&self, item_ids: Vec<i64>) -> Result<Vec<i64>> {
        let _guard = self.quick_message_lock.lock().await;
        let (s, uin, epoch) = self.capture_quick_message_ctx();
        if !self.store.matches_account_epoch(&uin, epoch) {
            return Err(StoreError::StaleEpoch.into());
        }
        let mut next = self.ensure_local_snapshot_loaded(&uin, epoch).await?;
        let res = match delete_quick_messages(&s, &item_ids).await {
            Ok(ok) => ok,
            Err(err) => {
                if is_item_not_found_error(&err) {
                    if let Err(resync_err) =
                        self.sync_quick_messages_locked(&s, &uin, epoch, true).await
                    {
                        crate::logger::log_tag(
                            "core::quick_messages",
                            crate::logger::LogLevel::Warn,
                            &format!("resync after 212 failed: {resync_err}"),
                        );
                    }
                }
                return Err(err);
            }
        };

        if !self.store.matches_account_epoch(&uin, epoch) {
            return Err(StoreError::StaleEpoch.into());
        }
        self.store
            .delete_quick_messages_for(&uin, epoch, res.item_ids.clone(), res.version)
            .await
            .map_err(anyhow::Error::from)?;
        if let Some(ver) = res.version {
            next.version = ver;
        }
        next.items.retain(|x| !res.item_ids.contains(&x.id));
        self.apply_synced_quick_messages(&uin, epoch, next);
        Ok(res.item_ids)
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use serde_json::{json, Value};

    use crate::common::data_dir::AppPaths;
    use crate::common::keyring_store::{InMemoryKeyringBackend, MasterKeyStore};
    use crate::core::engine::store_handle::StoreError;
    use crate::core::engine::CoreEngine;
    use crate::core::events::{CoreEvent, CoreEventSink};
    use crate::core::ipc::{CoreCommand, CoreErrorCode};
    use crate::protocol::business::{
        QuickMessageCreateDraft, QuickMessageMediaUpdate, QuickMessageUpdateDraft,
    };
    use crate::protocol::crypto::decode_aes;
    use crate::protocol::session::{LoginInfo, Session};

    const TEST_KEY: &[u8] = b"1234567890123456";

    struct RecordingSink {
        events: Mutex<Vec<CoreEvent>>,
    }

    impl RecordingSink {
        fn new() -> Self {
            Self {
                events: Mutex::new(Vec::new()),
            }
        }

        fn take_events(&self) -> Vec<CoreEvent> {
            std::mem::take(&mut *self.events.lock().unwrap())
        }
    }

    impl CoreEventSink for RecordingSink {
        fn emit(&self, event: CoreEvent) {
            self.events.lock().unwrap().push(event);
        }
    }

    fn spawn_mock_sequence(
        responses: Vec<String>,
    ) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let mut captured = Vec::with_capacity(responses.len());
            for body in responses {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut buf = [0u8; 8192];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    captured.push(String::from_utf8_lossy(&buf[..n]).to_string());
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    stream.write_all(resp.as_bytes()).unwrap();
                    stream.flush().unwrap();
                }
            }
            captured
        });
        (format!("http://{addr}"), handle)
    }

    fn extract_params(raw_req: &str) -> Value {
        let first_line = raw_req.lines().next().unwrap_or("");
        let target = first_line.split_whitespace().nth(1).unwrap_or("");
        let parsed = reqwest::Url::parse(&format!("http://localhost{target}")).unwrap();
        let enc = parsed
            .query_pairs()
            .find_map(|(k, v)| (k == "params").then(|| v.into_owned()))
            .unwrap();
        let plain = decode_aes(TEST_KEY, &enc).unwrap();
        serde_json::from_str(&plain).unwrap()
    }

    fn make_engine(
        base_url: Option<String>,
        logged_in: bool,
    ) -> (Arc<CoreEngine>, Arc<RecordingSink>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path().to_path_buf());
        let mut session = Session::new(paths.clone(), false, false).unwrap();
        if logged_in {
            session.secret_key = Some(TEST_KEY.to_vec());
            session.zpw_sek = Some("mock-sek".into());
            session.imei = "imei-qm".into();
            let mut login = LoginInfo::default();
            login.uin = "qm-1".into();
            login.display_name = "QM".into();
            session.login = Some(login);
        }
        session.domains.skip_builtin_candidates = true;
        if let Some(url) = base_url {
            session
                .domains
                .service_map_candidates
                .insert("quick_message".into(), vec![url]);
        }

        let sink = Arc::new(RecordingSink::new());
        let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
        let engine = CoreEngine::builder(session)
            .paths(paths)
            .key_store(key_store)
            .sink(sink.clone())
            .persist_settings(false)
            .build();
        (engine, sink, dir)
    }

    #[tokio::test]
    async fn quick_message_commands_reject_when_not_logged_in() {
        let (engine, _sink, _dir) = make_engine(None, false);
        let err = engine
            .dispatch_command(CoreCommand::SyncQuickMessages { force_full: false })
            .await
            .expect_err("unauthenticated sync must fail");
        assert_eq!(err.code, CoreErrorCode::NotLoggedIn);
    }

    #[tokio::test]
    async fn quick_messages_sync_crud_preserves_media_and_hydrates_bootstrap_inv10() {
        // (INV-10)
        let media_obj = json!({ "items": [{ "type": 0, "photoId": 77, "thumbUrl": "https://cdn.example/t.jpg" }] });
        let list_initial = json!({
            "error_code": 0,
            "data": {
                "cursor": 1,
                "version": 5,
                "items": [{
                    "id": 100,
                    "keyword": "promo",
                    "type": 1,
                    "createdTime": 1000,
                    "lastModified": 1000,
                    "message": { "title": "Ảnh KM", "params": "" },
                    "media": media_obj
                }]
            }
        })
        .to_string();
        let list_noop = json!({
            "error_code": 0,
            "data": { "cursor": 1, "version": 5, "items": [] }
        })
        .to_string();
        let create_resp = json!({
            "error_code": 0,
            "data": {
                "version": 6,
                "item": {
                    "id": 101,
                    "keyword": "hi",
                    "type": 0,
                    "createdTime": 2000,
                    "lastModified": 2000,
                    "message": { "title": "Xin chào", "params": "" },
                    "media": null
                }
            }
        })
        .to_string();
        let update_resp = json!({
            "error_code": 0,
            "data": {
                "version": 7,
                "item": {
                    "id": 100,
                    "keyword": "promo2",
                    "type": 1,
                    "createdTime": 1000,
                    "lastModified": 3000,
                    "message": { "title": "Ảnh KM mới", "params": "" },
                    "media": media_obj
                }
            }
        })
        .to_string();
        let delete_resp = json!({
            "error_code": 0,
            "data": { "itemIds": [101], "version": 8 }
        })
        .to_string();

        let (base_url, handle) = spawn_mock_sequence(vec![
            list_initial,
            list_noop,
            create_resp,
            update_resp,
            delete_resp,
        ]);
        let (engine, sink, _dir) = make_engine(Some(base_url), true);

        engine
            .dispatch_command(CoreCommand::SyncQuickMessages { force_full: false })
            .await
            .unwrap();
        assert_eq!(engine.quick_messages_snapshot().items.len(), 1);
        assert_eq!(engine.quick_messages_snapshot().version, 5);

        sink.take_events();
        engine
            .dispatch_command(CoreCommand::SyncQuickMessages { force_full: false })
            .await
            .unwrap();
        assert_eq!(engine.quick_messages_snapshot().items.len(), 1);
        assert!(sink.take_events().is_empty());

        engine
            .dispatch_command(CoreCommand::CreateQuickMessage {
                draft: QuickMessageCreateDraft {
                    keyword: "hi".into(),
                    title: "Xin chào".into(),
                    media_json: None,
                },
            })
            .await
            .unwrap();
        assert_eq!(engine.quick_messages_snapshot().items.len(), 2);
        assert_eq!(engine.quick_messages_snapshot().version, 6);

        engine
            .dispatch_command(CoreCommand::UpdateQuickMessage {
                item_id: 100,
                draft: QuickMessageUpdateDraft {
                    keyword: "promo2".into(),
                    title: "Ảnh KM mới".into(),
                    media: QuickMessageMediaUpdate::PreserveExisting,
                },
            })
            .await
            .unwrap();

        engine
            .dispatch_command(CoreCommand::DeleteQuickMessages {
                item_ids: vec![101],
            })
            .await
            .unwrap();
        assert_eq!(engine.quick_messages_snapshot().items.len(), 1);
        assert_eq!(engine.quick_messages_snapshot().version, 8);

        // Cold offline bootstrap_snapshot must hydrate from SQLCipher with zero network I/O.
        engine.clear_quick_messages_cache();
        assert!(engine.quick_messages_snapshot().items.is_empty());
        let boot = engine.bootstrap_snapshot().await;
        assert_eq!(boot.quick_messages.version, 8);
        assert_eq!(boot.quick_messages.items.len(), 1);
        assert_eq!(boot.quick_messages.items[0].keyword, "promo2");
        assert!(boot.quick_messages.items[0].media_json.is_some());

        let captured = handle.join().unwrap();
        assert_eq!(captured.len(), 5);
        let update_params = extract_params(&captured[3]);
        assert_eq!(update_params["itemId"], 100);
        assert_eq!(update_params["type"], 1);
        assert_eq!(update_params["media"]["items"][0]["photoId"], 77);

        let synced_events = sink
            .take_events()
            .into_iter()
            .filter(|e| matches!(e, CoreEvent::QuickMessagesSynced(_)))
            .count();
        assert_eq!(synced_events, 3);
    }

    #[tokio::test]
    async fn quick_messages_ambiguous_regressed_falls_back_to_v0_and_never_wipes_on_malformed() {
        let initial_list = json!({
            "error_code": 0,
            "data": {
                "version": 10,
                "items": [{
                    "id": 1,
                    "keyword": "keep",
                    "type": 0,
                    "message": { "title": "Keep me", "params": "" }
                }]
            }
        })
        .to_string();
        let regressed = json!({
            "error_code": 0,
            "data": { "version": 7, "items": [] }
        })
        .to_string();
        let malformed_fallback = json!({
            "error_code": 0,
            "data": { "version": 0 }
        })
        .to_string();

        let (base_url, handle) =
            spawn_mock_sequence(vec![initial_list, regressed, malformed_fallback]);
        let (engine, sink, _dir) = make_engine(Some(base_url), true);

        engine.sync_quick_messages(false).await.unwrap();
        sink.take_events();

        let snap = engine.sync_quick_messages(false).await.unwrap();
        assert_eq!(snap.items.len(), 1);
        assert_eq!(snap.items[0].keyword, "keep");
        assert_eq!(snap.version, 10);
        assert!(sink.take_events().is_empty());

        let captured = handle.join().unwrap();
        assert_eq!(captured.len(), 3);
        assert_eq!(extract_params(&captured[1])["version"], 10);
        assert_eq!(extract_params(&captured[2])["version"], 0);
    }

    #[tokio::test]
    async fn quick_messages_212_resyncs_821_and_stale_epoch_preserve_cache() {
        let initial_list = json!({
            "error_code": 0,
            "data": {
                "version": 3,
                "items": [{
                    "id": 200,
                    "keyword": "stale",
                    "type": 0,
                    "message": { "title": "Old", "params": "" }
                }]
            }
        })
        .to_string();
        let quota_821 = json!({
            "error_code": 821,
            "error_message": ""
        })
        .to_string();
        let update_212 = json!({
            "error_code": 212,
            "error_message": ""
        })
        .to_string();
        let resync_list = json!({
            "error_code": 0,
            "data": { "version": 4, "items": [] }
        })
        .to_string();

        let (base_url, handle) =
            spawn_mock_sequence(vec![initial_list, quota_821, update_212, resync_list]);
        let (engine, sink, _dir) = make_engine(Some(base_url), true);

        engine.sync_quick_messages(false).await.unwrap();
        sink.take_events();

        // 821 quota error must fail closed without mutating cache or emitting events.
        let err_821 = engine
            .dispatch_command(CoreCommand::CreateQuickMessage {
                draft: QuickMessageCreateDraft {
                    keyword: "new".into(),
                    title: "Body".into(),
                    media_json: None,
                },
            })
            .await
            .expect_err("821 must fail");
        assert!(err_821.message.contains("giới hạn"));
        assert_eq!(engine.quick_messages_snapshot().items.len(), 1);
        assert!(sink.take_events().is_empty());

        // 212 on update must classify as NotFound and trigger version=0 resync.
        let err_212 = engine
            .dispatch_command(CoreCommand::UpdateQuickMessage {
                item_id: 200,
                draft: QuickMessageUpdateDraft {
                    keyword: "stale".into(),
                    title: "Updated".into(),
                    media: QuickMessageMediaUpdate::PreserveExisting,
                },
            })
            .await
            .expect_err("212 must propagate");
        assert_eq!(err_212.code, CoreErrorCode::NotFound);
        assert!(engine.quick_messages_snapshot().items.is_empty());
        assert_eq!(engine.quick_messages_snapshot().version, 4);

        // Stale account epoch must be rejected before writing SQLite.
        let stale_epoch = engine.store.current_epoch().saturating_add(99);
        let stale_err = engine
            .store
            .load_quick_messages_for("qm-1", stale_epoch)
            .await
            .expect_err("stale epoch must fail");
        assert!(matches!(stale_err, StoreError::StaleEpoch));

        let captured = handle.join().unwrap();
        assert_eq!(extract_params(&captured[3])["version"], 0);
    }
}
