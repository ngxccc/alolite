use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::Result;

use crate::core::engine::CoreEngine;
use crate::core::events::CoreEvent;
use crate::core::ipc::{BusinessCommand, BusinessEvent};
use alolite_protocol::business::{
    create_catalog, create_product, create_server_auto_reply, delete_catalog, delete_products,
    delete_server_auto_reply, get_biz_account, get_enterprise_profiles, list_catalogs,
    list_products, list_server_auto_replies, register_catalog, update_catalog, update_product,
    update_server_auto_reply, upload_product_photo_from_path, view_product, BizAccountProfile,
    CatalogListPage, CatalogListQuery, CatalogMutationResult, EnterpriseProfileRecord,
    ProductCatalogItem, ProductDeleteResult, ProductDraft, ProductListPage, ProductListQuery,
    ProductMutationResult, ProductUpdateInput, ServerAutoReplyDraft, ServerAutoReplyRule,
    ServerAutoReplySnapshot, UploadedProductPhoto,
};
use alolite_protocol::session::Session;

const BIZ_ACCOUNT_CACHE_MAX: usize = 128;
const BIZ_ACCOUNT_CACHE_TTL: Duration = Duration::from_secs(300);

fn upsert_rule(snapshot: &mut ServerAutoReplySnapshot, rule: ServerAutoReplyRule) {
    if let Some(existing) = snapshot.rules.iter_mut().find(|r| r.id == rule.id) {
        *existing = rule;
    } else {
        snapshot.rules.push(rule);
    }
}

impl CoreEngine {
    pub fn server_auto_reply_snapshot(&self) -> ServerAutoReplySnapshot {
        self.server_autoreply_rules
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub(super) fn replace_server_auto_reply_rules(&self, snapshot: ServerAutoReplySnapshot) {
        if let Ok(mut g) = self.server_autoreply_rules.lock() {
            *g = snapshot;
        }
    }

    pub(super) fn clear_server_auto_reply_rules(&self) {
        if let Ok(mut g) = self.server_autoreply_rules.lock() {
            *g = ServerAutoReplySnapshot::default();
        }
    }

    fn capture_server_auto_reply_ctx(&self) -> (Session, String, u64) {
        let s = self.session_snapshot();
        let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
        let epoch = self.store.current_epoch();
        (s, uin, epoch)
    }

    fn apply_synced_server_auto_replies(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        snapshot: ServerAutoReplySnapshot,
    ) {
        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return;
        }
        self.replace_server_auto_reply_rules(snapshot.clone());
        self.emit(CoreEvent::ServerAutoReplyRulesSynced(snapshot));
    }

    pub async fn sync_server_auto_reply_rules(&self) -> Result<ServerAutoReplySnapshot> {
        let _guard = self.server_autoreply_lock.lock().await;
        let (s, uin, epoch) = self.capture_server_auto_reply_ctx();
        let snapshot = list_server_auto_replies(&s, 0, None).await?;
        self.apply_synced_server_auto_replies(&uin, epoch, snapshot.clone());
        Ok(snapshot)
    }

    pub async fn create_server_auto_reply_rule(
        &self,
        draft: ServerAutoReplyDraft,
    ) -> Result<ServerAutoReplyRule> {
        let _guard = self.server_autoreply_lock.lock().await;
        let (s, uin, epoch) = self.capture_server_auto_reply_ctx();
        let created = create_server_auto_reply(&s, &draft, None).await?;
        let mut next = self.server_auto_reply_snapshot();
        upsert_rule(&mut next, created.clone());
        self.apply_synced_server_auto_replies(&uin, epoch, next);
        Ok(created)
    }

    pub async fn update_server_auto_reply_rule(
        &self,
        id: i64,
        draft: ServerAutoReplyDraft,
    ) -> Result<ServerAutoReplyRule> {
        let _guard = self.server_autoreply_lock.lock().await;
        let (s, uin, epoch) = self.capture_server_auto_reply_ctx();
        let updated = update_server_auto_reply(&s, id, &draft, None).await?;
        let mut next = self.server_auto_reply_snapshot();
        upsert_rule(&mut next, updated.clone());
        self.apply_synced_server_auto_replies(&uin, epoch, next);
        Ok(updated)
    }

    pub async fn delete_server_auto_reply_rule(&self, id: i64) -> Result<i64> {
        let _guard = self.server_autoreply_lock.lock().await;
        let (s, uin, epoch) = self.capture_server_auto_reply_ctx();
        let deleted_id = delete_server_auto_reply(&s, id, None).await?;
        let mut next = self.server_auto_reply_snapshot();
        next.rules.retain(|r| r.id != deleted_id);
        self.apply_synced_server_auto_replies(&uin, epoch, next);
        Ok(deleted_id)
    }

    pub(super) fn clear_biz_account_cache(&self) {
        if let Ok(mut g) = self.biz_account_cache.lock() {
            g.clear();
        }
    }

    fn emit_business_event(&self, expected_uin: &str, expected_epoch: u64, event: BusinessEvent) {
        if self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            self.emit(CoreEvent::Business(event));
        }
    }

    pub async fn get_biz_account(&self, friend_id: &str) -> Result<BizAccountProfile> {
        let key = friend_id.trim();
        if !key.is_empty() {
            if let Ok(mut g) = self.biz_account_cache.lock() {
                if let Some((cached, ts)) = g.get_mut(key) {
                    if ts.elapsed() < BIZ_ACCOUNT_CACHE_TTL {
                        *ts = Instant::now();
                        return Ok(cached.clone());
                    }
                }
            }
        }
        let (s, uin, epoch) = self.capture_server_auto_reply_ctx();
        let profile = get_biz_account(&s, friend_id).await?;
        if self.store.matches_account_epoch(&uin, epoch) {
            if let Ok(mut g) = self.biz_account_cache.lock() {
                if g.len() >= BIZ_ACCOUNT_CACHE_MAX {
                    if let Some(oldest_key) = g
                        .iter()
                        .min_by_key(|(_, (_, ts))| *ts)
                        .map(|(k, _)| k.clone())
                    {
                        g.remove(&oldest_key);
                    }
                }
                g.insert(profile.user_id.clone(), (profile.clone(), Instant::now()));
            }
        }
        Ok(profile)
    }

    pub async fn get_enterprise_profiles(
        &self,
        uids: &[String],
    ) -> Result<Vec<EnterpriseProfileRecord>> {
        let s = self.session_snapshot();
        get_enterprise_profiles(&s, uids).await
    }

    pub async fn register_catalog(&self, enable: bool) -> Result<()> {
        let s = self.session_snapshot();
        register_catalog(&s, enable).await
    }

    pub async fn list_catalogs(&self, query: CatalogListQuery) -> Result<CatalogListPage> {
        let s = self.session_snapshot();
        list_catalogs(&s, &query).await
    }

    pub async fn create_catalog(
        &self,
        catalog_name: &str,
        catalog_photo: Option<&str>,
    ) -> Result<CatalogMutationResult> {
        let s = self.session_snapshot();
        create_catalog(&s, catalog_name, catalog_photo).await
    }

    pub async fn update_catalog(
        &self,
        catalog_id: &str,
        catalog_name: &str,
        catalog_photo: Option<&str>,
    ) -> Result<CatalogMutationResult> {
        let s = self.session_snapshot();
        update_catalog(&s, catalog_id, catalog_name, catalog_photo).await
    }

    pub async fn delete_catalog(&self, catalog_id: &str) -> Result<String> {
        let s = self.session_snapshot();
        delete_catalog(&s, catalog_id).await
    }

    pub async fn list_products(&self, query: ProductListQuery) -> Result<ProductListPage> {
        let s = self.session_snapshot();
        list_products(&s, &query).await
    }

    pub async fn view_product(&self, product_id: &str) -> Result<ProductCatalogItem> {
        let s = self.session_snapshot();
        view_product(&s, product_id).await
    }

    pub async fn create_product(&self, draft: ProductDraft) -> Result<ProductMutationResult> {
        let s = self.session_snapshot();
        create_product(&s, &draft).await
    }

    pub async fn update_product(&self, input: ProductUpdateInput) -> Result<ProductMutationResult> {
        let s = self.session_snapshot();
        update_product(&s, &input).await
    }

    pub async fn delete_products(
        &self,
        catalog_id: &str,
        product_ids: Vec<String>,
    ) -> Result<ProductDeleteResult> {
        let s = self.session_snapshot();
        delete_products(&s, catalog_id, &product_ids).await
    }

    pub async fn upload_product_photo_from_path(
        &self,
        path: PathBuf,
    ) -> Result<UploadedProductPhoto> {
        let s = self.session_snapshot();
        upload_product_photo_from_path(&s, path).await
    }

    pub(super) async fn dispatch_business_command(&self, cmd: BusinessCommand) -> Result<()> {
        let uin = self
            .session
            .lock()
            .ok()
            .and_then(|s| s.login.as_ref().map(|l| l.uin.clone()))
            .unwrap_or_default();
        let epoch = self.store.current_epoch();
        match cmd {
            BusinessCommand::GetBizAccount {
                request_id,
                friend_id,
            } => {
                let profile = self.get_biz_account(&friend_id).await?;
                self.emit_business_event(
                    &uin,
                    epoch,
                    BusinessEvent::BizAccountLoaded {
                        request_id,
                        profile,
                    },
                );
            }
            BusinessCommand::RegisterCatalog { request_id, enable } => {
                self.register_catalog(enable).await?;
                self.emit_business_event(
                    &uin,
                    epoch,
                    BusinessEvent::CatalogRegistered { request_id, enable },
                );
            }
            BusinessCommand::ListCatalogs { request_id, query } => {
                let page = self.list_catalogs(query).await?;
                self.emit_business_event(
                    &uin,
                    epoch,
                    BusinessEvent::CatalogsLoaded { request_id, page },
                );
            }
            BusinessCommand::CreateCatalog {
                request_id,
                catalog_name,
                catalog_photo,
            } => {
                let result = self
                    .create_catalog(&catalog_name, catalog_photo.as_deref())
                    .await?;
                self.emit_business_event(
                    &uin,
                    epoch,
                    BusinessEvent::CatalogMutated { request_id, result },
                );
            }
            BusinessCommand::UpdateCatalog {
                request_id,
                catalog_id,
                catalog_name,
                catalog_photo,
            } => {
                let result = self
                    .update_catalog(&catalog_id, &catalog_name, catalog_photo.as_deref())
                    .await?;
                self.emit_business_event(
                    &uin,
                    epoch,
                    BusinessEvent::CatalogMutated { request_id, result },
                );
            }
            BusinessCommand::DeleteCatalog {
                request_id,
                catalog_id,
            } => {
                let deleted = self.delete_catalog(&catalog_id).await?;
                self.emit_business_event(
                    &uin,
                    epoch,
                    BusinessEvent::CatalogDeleted {
                        request_id,
                        catalog_id: deleted,
                    },
                );
            }
            BusinessCommand::ListProducts { request_id, query } => {
                let catalog_id = query.catalog_id.trim().to_string();
                let page = self.list_products(query).await?;
                self.emit_business_event(
                    &uin,
                    epoch,
                    BusinessEvent::ProductsLoaded {
                        request_id,
                        catalog_id,
                        page,
                    },
                );
            }
            BusinessCommand::ViewProduct {
                request_id,
                product_id,
            } => {
                let item = self.view_product(&product_id).await?;
                self.emit_business_event(
                    &uin,
                    epoch,
                    BusinessEvent::ProductLoaded { request_id, item },
                );
            }
            BusinessCommand::CreateProduct { request_id, draft } => {
                let result = self.create_product(draft).await?;
                self.emit_business_event(
                    &uin,
                    epoch,
                    BusinessEvent::ProductMutated { request_id, result },
                );
            }
            BusinessCommand::UpdateProduct { request_id, input } => {
                let result = self.update_product(input).await?;
                self.emit_business_event(
                    &uin,
                    epoch,
                    BusinessEvent::ProductMutated { request_id, result },
                );
            }
            BusinessCommand::DeleteProducts {
                request_id,
                catalog_id,
                product_ids,
            } => {
                let trimmed_cid = catalog_id.trim().to_string();
                let result = self.delete_products(&trimmed_cid, product_ids).await?;
                self.emit_business_event(
                    &uin,
                    epoch,
                    BusinessEvent::ProductsDeleted {
                        request_id,
                        catalog_id: trimmed_cid,
                        result,
                    },
                );
            }
            BusinessCommand::UploadProductPhoto { request_id, path } => {
                let photo = self
                    .upload_product_photo_from_path(PathBuf::from(path))
                    .await?;
                self.emit_business_event(
                    &uin,
                    epoch,
                    BusinessEvent::ProductPhotoUploaded { request_id, photo },
                );
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use serde_json::json;

    use crate::core::engine::CoreEngine;
    use crate::core::events::{CoreEvent, CoreEventSink};
    use crate::core::ipc::{CoreCommand, CoreErrorCode};
    use alolite_common::data_dir::AppPaths;
    use alolite_protocol::business::{ServerAutoReplyDraft, ServerAutoReplyScope};
    use alolite_protocol::session::{LoginInfo, Session};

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
            std::mem::take(&mut *self.events.lock().expect("lock events"))
        }
    }

    impl CoreEventSink for RecordingSink {
        fn emit(&self, event: CoreEvent) {
            self.events.lock().expect("lock events").push(event);
        }
    }

    fn spawn_mock_sequence(responses: Vec<String>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        std::thread::spawn(move || {
            for body in responses {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut buf = [0u8; 4096];
                    let _n = stream.read(&mut buf).unwrap_or(0);
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    stream
                        .write_all(resp.as_bytes())
                        .expect("write mock response");
                    stream.flush().expect("flush mock response");
                }
            }
        });
        format!("http://{addr}")
    }

    fn make_engine(
        base_url: Option<String>,
        logged_in: bool,
    ) -> (Arc<CoreEngine>, Arc<RecordingSink>, tempfile::TempDir) {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = AppPaths::new(dir.path().to_path_buf());
        let mut session = Session::new(paths.clone(), false, false).expect("create session");
        if logged_in {
            session.secret_key = Some(TEST_KEY.to_vec());
            session.zpw_sek = Some("mock-sek".into());
            let mut login = LoginInfo::default();
            login.uin = "biz-1".into();
            login.display_name = "Biz".into();
            session.login = Some(login);
        }
        session.domains.skip_builtin_candidates = true;
        if let Some(url) = base_url {
            session
                .domains
                .service_map_candidates
                .insert("auto_reply".into(), vec![url]);
        }

        let sink = Arc::new(RecordingSink::new());
        let engine = CoreEngine::builder(session)
            .paths(paths)
            .sink(sink.clone())
            .persist_settings(false)
            .build();
        (engine, sink, dir)
    }

    #[tokio::test]
    async fn server_auto_reply_commands_reject_when_not_logged_in() {
        let (engine, _sink, _dir) = make_engine(None, false);
        let err = engine
            .dispatch_command(CoreCommand::SyncServerAutoReplyRules)
            .await
            .expect_err("unauthenticated sync must fail");
        assert_eq!(err.code, CoreErrorCode::NotLoggedIn);
    }

    #[tokio::test]
    async fn server_auto_reply_commands_manage_remote_rules_without_touching_local_mcp_rules() {
        let list_body = json!({
            "error_code": 0,
            "data": {
                "version": 1,
                "items": [{
                    "id": 10,
                    "enable": true,
                    "content": "Initial",
                    "startTime": 0,
                    "endTime": 0,
                    "recurrence": [],
                    "scope": 0,
                    "uids": []
                }]
            }
        })
        .to_string();
        let create_body = json!({ "error_code": 0, "data": { "id": 11 } }).to_string();
        let update_body = json!({ "error_code": 0, "data": { "id": 11 } }).to_string();
        let delete_body = json!({ "error_code": 0, "data": { "id": 11 } }).to_string();

        let base_url = spawn_mock_sequence(vec![list_body, create_body, update_body, delete_body]);
        let (engine, sink, _dir) = make_engine(Some(base_url), true);

        engine
            .add_autoreply_rule("giá", "100k", "contains")
            .await
            .expect("add local rule");
        let local_before = engine.autoreply_rules();
        assert_eq!(local_before.len(), 1);

        engine
            .dispatch_command(CoreCommand::SyncServerAutoReplyRules)
            .await
            .expect("sync server rules");
        assert_eq!(engine.server_auto_reply_snapshot().rules.len(), 1);

        let draft = ServerAutoReplyDraft {
            enable: true,
            content: "Outside office hours".into(),
            start_time: 100,
            end_time: 200,
            recurrence: vec!["RRULE:FREQ=DAILY;".into()],
            scope: ServerAutoReplyScope::SpecificFriends,
            uids: vec!["user-1".into()],
        };
        engine
            .dispatch_command(CoreCommand::CreateServerAutoReplyRule {
                draft: draft.clone(),
            })
            .await
            .expect("create server rule");
        assert_eq!(engine.server_auto_reply_snapshot().rules.len(), 2);

        let mut updated_draft = draft;
        updated_draft.content = "Updated away message".into();
        engine
            .dispatch_command(CoreCommand::UpdateServerAutoReplyRule {
                id: 11,
                draft: updated_draft,
            })
            .await
            .expect("update server rule");
        assert_eq!(
            engine
                .server_auto_reply_snapshot()
                .rules
                .iter()
                .find(|r| r.id == 11)
                .expect("updated rule present")
                .content,
            "Updated away message"
        );

        engine
            .dispatch_command(CoreCommand::DeleteServerAutoReplyRule { id: 11 })
            .await
            .expect("delete server rule");
        assert_eq!(engine.server_auto_reply_snapshot().rules.len(), 1);

        let synced_events = sink
            .take_events()
            .into_iter()
            .filter(|ev| matches!(ev, CoreEvent::ServerAutoReplyRulesSynced(_)))
            .count();
        assert_eq!(synced_events, 4);
        assert_eq!(engine.autoreply_rules(), local_before);

        engine.clear_server_auto_reply_rules();
        assert!(engine.server_auto_reply_snapshot().rules.is_empty());
        assert_eq!(engine.autoreply_rules(), local_before);
    }

    #[tokio::test]
    async fn business_command_caches_biz_account_echoes_request_id_and_classifies_non_business_error(
    ) {
        let biz_resp = json!({
            "error_code": 0,
            "data": {"pkgId": 2, "biz": {"desc": "Shop", "cate": 5, "addr": "HCM", "website": "", "email": ""}}
        })
        .to_string();
        let err_resp = json!({
            "error_code": 0,
            "data": {"error_code": 12038, "error_message": "zBusiness account required"}
        })
        .to_string();
        let base = spawn_mock_sequence(vec![biz_resp, err_resp]);

        let dir = tempfile::tempdir().expect("tempdir");
        let paths = AppPaths::new(dir.path().to_path_buf());
        let mut session = Session::new(paths.clone(), false, false).expect("create session");
        session.secret_key = Some(TEST_KEY.to_vec());
        session.zpw_sek = Some("mock-sek".into());
        let mut login = LoginInfo::default();
        login.uin = "biz-1".into();
        session.login = Some(login);
        session.domains.skip_builtin_candidates = true;
        session.domains.profile.clear();
        session.domains.file.clear();
        session
            .domains
            .service_map_candidates
            .insert("profile".into(), vec![base.clone()]);
        session
            .domains
            .service_map_candidates
            .insert("catalog".into(), vec![base]);

        let sink = Arc::new(RecordingSink::new());
        let engine = CoreEngine::builder(session)
            .paths(paths)
            .sink(sink.clone())
            .persist_settings(false)
            .build();

        engine
            .dispatch_command(CoreCommand::Business(
                crate::core::ipc::BusinessCommand::GetBizAccount {
                    request_id: "req-1".into(),
                    friend_id: "777".into(),
                },
            ))
            .await
            .expect("first lookup");
        // Second call hits bounded cache without touching the mock server.
        engine
            .dispatch_command(CoreCommand::Business(
                crate::core::ipc::BusinessCommand::GetBizAccount {
                    request_id: "req-2".into(),
                    friend_id: "777".into(),
                },
            ))
            .await
            .expect("cached lookup");

        let events = sink.take_events();
        assert_eq!(events.len(), 2);
        assert!(matches!(
            &events[0],
            CoreEvent::Business(crate::core::ipc::BusinessEvent::BizAccountLoaded { request_id, profile })
                if request_id == "req-1" && profile.is_business && profile.pkg_id == 2
        ));
        assert!(matches!(
            &events[1],
            CoreEvent::Business(crate::core::ipc::BusinessEvent::BizAccountLoaded { request_id, .. })
                if request_id == "req-2"
        ));

        let err = engine
            .dispatch_command(CoreCommand::Business(
                crate::core::ipc::BusinessCommand::ListCatalogs {
                    request_id: "req-3".into(),
                    query: alolite_protocol::business::CatalogListQuery::default(),
                },
            ))
            .await
            .expect_err("non-business rejected");
        assert_eq!(err.code, CoreErrorCode::BusinessAccountRequired);

        engine.clear_biz_account_cache();
        assert!(engine.biz_account_cache.lock().expect("lock").is_empty());
    }
}
