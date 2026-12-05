use anyhow::Result;

use crate::core::engine::CoreEngine;
use crate::core::events::CoreEvent;
use crate::protocol::business::{
    create_server_auto_reply, delete_server_auto_reply, list_server_auto_replies,
    update_server_auto_reply, ServerAutoReplyDraft, ServerAutoReplyRule, ServerAutoReplySnapshot,
};
use crate::protocol::session::Session;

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
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use serde_json::json;

    use crate::common::data_dir::AppPaths;
    use crate::core::engine::CoreEngine;
    use crate::core::events::{CoreEvent, CoreEventSink};
    use crate::core::ipc::{CoreCommand, CoreErrorCode};
    use crate::protocol::business::{ServerAutoReplyDraft, ServerAutoReplyScope};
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
}
