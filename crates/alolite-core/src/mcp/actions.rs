use std::future::Future;
use std::sync::Arc;

use serde_json::{json, Value};

use crate::core::{AutoReplyRule, CoreEngine, CoreStatus};
use crate::protocol::messaging::Thread;
use crate::protocol::wire::SendMessageReceipt;
use crate::storage::{MessageCursor, MessagePage, StoredMessage};

const MAX_THREADS_LIMIT: usize = 500;
const MAX_MESSAGES_LIMIT: usize = 500;
const MAX_SEARCH_LIMIT: usize = 200;

pub(crate) trait McpBackend: Send + Sync {
    fn status(&self) -> impl Future<Output = CoreStatus> + Send;
    fn list_threads(&self, preload_msgs: usize) -> impl Future<Output = Vec<Thread>> + Send;
    fn get_messages_page(
        &self,
        thread_id: &str,
        cursor: Option<MessageCursor>,
        limit: usize,
    ) -> impl Future<Output = anyhow::Result<MessagePage>> + Send;
    fn search_messages(
        &self,
        query: &str,
        limit: usize,
    ) -> impl Future<Output = anyhow::Result<Vec<StoredMessage>>> + Send;
    fn send_text(
        &self,
        to_id: &str,
        text: &str,
        is_group: bool,
    ) -> impl Future<Output = anyhow::Result<SendMessageReceipt>> + Send;
    fn autoreply_rules(&self) -> Vec<AutoReplyRule>;
    fn add_autoreply_rule(
        &self,
        keyword: &str,
        reply_text: &str,
        match_mode: &str,
    ) -> impl Future<Output = anyhow::Result<Vec<AutoReplyRule>>> + Send;
    fn clear_autoreply_rules(
        &self,
    ) -> impl Future<Output = anyhow::Result<Vec<AutoReplyRule>>> + Send;
    fn save_autoreply_rules(
        &self,
        rules: Vec<AutoReplyRule>,
    ) -> impl Future<Output = anyhow::Result<()>> + Send;
}

impl McpBackend for CoreEngine {
    fn status(&self) -> impl Future<Output = CoreStatus> + Send {
        CoreEngine::status(self)
    }

    fn list_threads(&self, preload_msgs: usize) -> impl Future<Output = Vec<Thread>> + Send {
        CoreEngine::list_threads(self, preload_msgs)
    }

    fn get_messages_page(
        &self,
        thread_id: &str,
        cursor: Option<MessageCursor>,
        limit: usize,
    ) -> impl Future<Output = anyhow::Result<MessagePage>> + Send {
        CoreEngine::get_messages_page(self, thread_id, cursor, limit)
    }

    fn search_messages(
        &self,
        query: &str,
        limit: usize,
    ) -> impl Future<Output = anyhow::Result<Vec<StoredMessage>>> + Send {
        CoreEngine::search_messages(self, query, limit)
    }

    fn send_text(
        &self,
        to_id: &str,
        text: &str,
        is_group: bool,
    ) -> impl Future<Output = anyhow::Result<SendMessageReceipt>> + Send {
        CoreEngine::send_text(self, to_id, text, is_group)
    }

    fn autoreply_rules(&self) -> Vec<AutoReplyRule> {
        CoreEngine::autoreply_rules(self)
    }

    fn add_autoreply_rule(
        &self,
        keyword: &str,
        reply_text: &str,
        match_mode: &str,
    ) -> impl Future<Output = anyhow::Result<Vec<AutoReplyRule>>> + Send {
        CoreEngine::add_autoreply_rule(self, keyword, reply_text, match_mode)
    }

    fn clear_autoreply_rules(
        &self,
    ) -> impl Future<Output = anyhow::Result<Vec<AutoReplyRule>>> + Send {
        CoreEngine::clear_autoreply_rules(self)
    }

    fn save_autoreply_rules(
        &self,
        rules: Vec<AutoReplyRule>,
    ) -> impl Future<Output = anyhow::Result<()>> + Send {
        CoreEngine::save_autoreply_rules(self, rules)
    }
}

impl<B: McpBackend + ?Sized> McpBackend for Arc<B> {
    fn status(&self) -> impl Future<Output = CoreStatus> + Send {
        (**self).status()
    }

    fn list_threads(&self, preload_msgs: usize) -> impl Future<Output = Vec<Thread>> + Send {
        (**self).list_threads(preload_msgs)
    }

    fn get_messages_page(
        &self,
        thread_id: &str,
        cursor: Option<MessageCursor>,
        limit: usize,
    ) -> impl Future<Output = anyhow::Result<MessagePage>> + Send {
        (**self).get_messages_page(thread_id, cursor, limit)
    }

    fn search_messages(
        &self,
        query: &str,
        limit: usize,
    ) -> impl Future<Output = anyhow::Result<Vec<StoredMessage>>> + Send {
        (**self).search_messages(query, limit)
    }

    fn send_text(
        &self,
        to_id: &str,
        text: &str,
        is_group: bool,
    ) -> impl Future<Output = anyhow::Result<SendMessageReceipt>> + Send {
        (**self).send_text(to_id, text, is_group)
    }

    fn autoreply_rules(&self) -> Vec<AutoReplyRule> {
        (**self).autoreply_rules()
    }

    fn add_autoreply_rule(
        &self,
        keyword: &str,
        reply_text: &str,
        match_mode: &str,
    ) -> impl Future<Output = anyhow::Result<Vec<AutoReplyRule>>> + Send {
        (**self).add_autoreply_rule(keyword, reply_text, match_mode)
    }

    fn clear_autoreply_rules(
        &self,
    ) -> impl Future<Output = anyhow::Result<Vec<AutoReplyRule>>> + Send {
        (**self).clear_autoreply_rules()
    }

    fn save_autoreply_rules(
        &self,
        rules: Vec<AutoReplyRule>,
    ) -> impl Future<Output = anyhow::Result<()>> + Send {
        (**self).save_autoreply_rules(rules)
    }
}

#[derive(Debug)]
pub(crate) enum ActionError {
    InvalidInput(String),
    Rejected(Value),
    Internal(String),
}

impl ActionError {
    pub(crate) fn into_mcp_payload(self) -> Value {
        match self {
            Self::InvalidInput(msg) | Self::Internal(msg) => json!({ "error": msg }),
            Self::Rejected(payload) => payload,
        }
    }

    pub(crate) fn into_rest_response(self) -> (u16, Value) {
        match self {
            Self::InvalidInput(msg) | Self::Internal(msg) => (400, json!({ "error": msg })),
            Self::Rejected(payload) => (400, payload),
        }
    }
}

pub(crate) type ActionResult = std::result::Result<Value, ActionError>;

pub(crate) fn require_arg<'a>(val: Option<&'a str>, name: &str) -> Result<&'a str, ActionError> {
    val.ok_or_else(|| ActionError::InvalidInput(format!("Missing required argument: {name}")))
}

pub(crate) async fn status<B: McpBackend + ?Sized>(backend: &B) -> Value {
    let st = backend.status().await;
    json!({
        "ok": true,
        "app": st.app,
        "version": st.version,
        "logged_in": st.logged_in,
        "uin": st.uin,
        "display_name": st.display_name,
        "threads_in_db": st.threads_in_db,
    })
}

pub(crate) async fn list_threads<B: McpBackend + ?Sized>(backend: &B, limit: usize) -> Value {
    let clamped = limit.min(MAX_THREADS_LIMIT);
    let threads = backend.list_threads(5).await;
    let items: Vec<Value> = threads
        .into_iter()
        .filter(|t| !t.presentation.hidden)
        .take(clamped)
        .map(|t| {
            json!({
                "id": t.id,
                "name": t.name,
                "is_group": t.is_group,
                "preview": t.preview,
                "time": t.time,
                "message_count": t.messages.len(),
            })
        })
        .collect();
    json!({ "threads": items })
}

pub(crate) async fn get_messages<B: McpBackend + ?Sized>(
    backend: &B,
    thread_id: &str,
    cursor: Option<MessageCursor>,
    limit: usize,
) -> ActionResult {
    let clamped = limit.min(MAX_MESSAGES_LIMIT);
    match backend.get_messages_page(thread_id, cursor, clamped).await {
        Ok(page) => Ok(json!({
            "thread_id": thread_id,
            "messages": page.messages,
            "has_more": page.has_more,
            "next_cursor": page.next_cursor,
        })),
        Err(e) => Err(ActionError::Internal(e.to_string())),
    }
}

pub(crate) async fn search_messages<B: McpBackend + ?Sized>(
    backend: &B,
    query: &str,
    limit: usize,
) -> ActionResult {
    let clamped = limit.min(MAX_SEARCH_LIMIT);
    match backend.search_messages(query, clamped).await {
        Ok(hits) => Ok(json!({ "query": query, "results": hits })),
        Err(e) => Err(ActionError::Internal(e.to_string())),
    }
}

pub(crate) async fn send_message<B: McpBackend + ?Sized>(
    backend: &B,
    to_id: &str,
    text: &str,
    is_group: bool,
) -> ActionResult {
    match backend.send_text(to_id, text, is_group).await {
        Ok(receipt) => {
            let payload = json!({
                "ok": receipt.is_ok(),
                "to_id": to_id,
                "receipt": receipt,
            });
            if receipt.is_ok() {
                Ok(payload)
            } else {
                Err(ActionError::Rejected(payload))
            }
        }
        Err(e) => Err(ActionError::Internal(e.to_string())),
    }
}

pub(crate) fn list_autoreply_rules<B: McpBackend + ?Sized>(backend: &B) -> Value {
    json!({ "ok": true, "rules": backend.autoreply_rules() })
}

pub(crate) async fn configure_autoreply<B: McpBackend + ?Sized>(
    backend: &B,
    action: &str,
    keyword: &str,
    reply_text: &str,
    match_mode: &str,
) -> ActionResult {
    match action {
        "list" => Ok(json!({ "rules": backend.autoreply_rules() })),
        "clear" => match backend.clear_autoreply_rules().await {
            Ok(rules) => Ok(json!({ "ok": true, "rules": rules })),
            Err(e) => Err(ActionError::Internal(e.to_string())),
        },
        "add" => match backend
            .add_autoreply_rule(keyword, reply_text, match_mode)
            .await
        {
            Ok(rules) => Ok(json!({ "ok": true, "rules": rules })),
            Err(e) => Err(ActionError::Internal(e.to_string())),
        },
        _ => Err(ActionError::InvalidInput(format!(
            "Unsupported action: {action}"
        ))),
    }
}

pub(crate) async fn replace_autoreply_rules<B: McpBackend + ?Sized>(
    backend: &B,
    rules: Vec<AutoReplyRule>,
) -> anyhow::Result<Vec<AutoReplyRule>> {
    backend.save_autoreply_rules(rules.clone()).await?;
    Ok(rules)
}

pub(crate) async fn export_snapshot<B: McpBackend + ?Sized>(backend: &B) -> Value {
    let threads = backend.list_threads(1000).await;
    let autoreply = backend.autoreply_rules();
    json!({
        "ok": true,
        "exported_at": crate::clock::unix_now(),
        "version": env!("CARGO_PKG_VERSION"),
        "threads": threads,
        "autoreply_rules": autoreply,
    })
}

pub(crate) async fn read_resource<B: McpBackend + ?Sized>(backend: &B, uri: &str) -> String {
    match uri {
        "zalo://threads" => {
            let threads = backend.list_threads(20).await;
            serde_json::to_string_pretty(&threads).unwrap_or_else(|_| "[]".into())
        }
        "zalo://autoreply" => {
            let rules = backend.autoreply_rules();
            serde_json::to_string_pretty(&rules).unwrap_or_else(|_| "[]".into())
        }
        _ => json!({ "error": format!("Unknown resource URI: {uri}") }).to_string(),
    }
}

#[cfg(test)]
pub(super) mod test_support {
    use std::sync::Mutex;

    use super::*;

    pub(crate) struct FakeBackend {
        pub status: CoreStatus,
        pub threads: Vec<Thread>,
        pub messages: Vec<StoredMessage>,
        pub rules: Mutex<Vec<AutoReplyRule>>,
        pub send_receipt: Mutex<Option<anyhow::Result<SendMessageReceipt>>>,
        pub fail_search: Option<String>,
        pub fail_save_rules: Option<String>,
    }

    impl Default for FakeBackend {
        fn default() -> Self {
            Self {
                status: CoreStatus {
                    app: "alolite",
                    version: "0.4.1-test",
                    logged_in: true,
                    uin: "u_test".into(),
                    display_name: "Test User".into(),
                    threads_in_db: 1,
                },
                threads: vec![Thread {
                    id: "t_1".into(),
                    name: "Alice".into(),
                    is_group: false,
                    preview: "Hello".into(),
                    time: "1700000000000".into(),
                    messages: Vec::new(),
                    ..Thread::default()
                }],
                messages: vec![StoredMessage {
                    msg_id: "m_1".into(),
                    thread_id: "t_1".into(),
                    sender_id: "u_alice".into(),
                    sender_name: "Alice".into(),
                    text: "Hello MCP".into(),
                    msg_type: "chat.text".into(),
                    ts: 1_700_000_000_000,
                    is_outgoing: false,
                    raw_json: String::new(),
                    is_recalled: false,
                }],
                rules: Mutex::new(Vec::new()),
                send_receipt: Mutex::new(None),
                fail_search: None,
                fail_save_rules: None,
            }
        }
    }

    impl McpBackend for FakeBackend {
        async fn status(&self) -> CoreStatus {
            self.status.clone()
        }

        async fn list_threads(&self, _preload_msgs: usize) -> Vec<Thread> {
            self.threads.clone()
        }

        async fn get_messages_page(
            &self,
            thread_id: &str,
            _cursor: Option<MessageCursor>,
            limit: usize,
        ) -> anyhow::Result<MessagePage> {
            let messages: Vec<StoredMessage> = self
                .messages
                .iter()
                .filter(|m| m.thread_id == thread_id)
                .take(limit)
                .cloned()
                .collect();
            Ok(MessagePage {
                messages,
                has_more: false,
                next_cursor: None,
            })
        }

        async fn search_messages(
            &self,
            query: &str,
            limit: usize,
        ) -> anyhow::Result<Vec<StoredMessage>> {
            if let Some(ref err) = self.fail_search {
                anyhow::bail!("{err}");
            }
            Ok(self
                .messages
                .iter()
                .filter(|m| m.text.contains(query))
                .take(limit)
                .cloned()
                .collect())
        }

        async fn send_text(
            &self,
            _to_id: &str,
            _text: &str,
            _is_group: bool,
        ) -> anyhow::Result<SendMessageReceipt> {
            if let Some(res) = self
                .send_receipt
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take()
            {
                return res;
            }
            Ok(SendMessageReceipt {
                msg_id: "sent_1".into(),
                error_code: None,
                error_message: None,
            })
        }

        fn autoreply_rules(&self) -> Vec<AutoReplyRule> {
            self.rules
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone()
        }

        async fn add_autoreply_rule(
            &self,
            keyword: &str,
            reply_text: &str,
            match_mode: &str,
        ) -> anyhow::Result<Vec<AutoReplyRule>> {
            if keyword.is_empty() || reply_text.is_empty() {
                anyhow::bail!("keyword and reply_text are required");
            }
            let mut guard = self
                .rules
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let id = format!("rule_{}", guard.len() + 1);
            guard.push(AutoReplyRule {
                id,
                keyword: keyword.into(),
                match_mode: match_mode.into(),
                reply_text: reply_text.into(),
                enabled: true,
                scope: "all".into(),
            });
            Ok(guard.clone())
        }

        async fn clear_autoreply_rules(&self) -> anyhow::Result<Vec<AutoReplyRule>> {
            let mut guard = self
                .rules
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.clear();
            Ok(Vec::new())
        }

        async fn save_autoreply_rules(&self, rules: Vec<AutoReplyRule>) -> anyhow::Result<()> {
            if let Some(ref err) = self.fail_save_rules {
                anyhow::bail!("{err}");
            }
            let mut guard = self
                .rules
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *guard = rules;
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::FakeBackend;
    use super::*;

    #[tokio::test]
    async fn send_message_maps_failed_receipt_to_rejected_payload() {
        let backend = FakeBackend::default();
        *backend
            .send_receipt
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Ok(SendMessageReceipt {
            msg_id: String::new(),
            error_code: Some(114),
            error_message: Some("rejected".into()),
        }));

        let err = send_message(&backend, "u_2", "hi", false)
            .await
            .err()
            .unwrap_or_else(|| ActionError::InvalidInput("expected rejection".into()));
        let (status, payload) = err.into_rest_response();
        assert_eq!(status, 400);
        assert_eq!(payload["ok"], false);
        assert_eq!(payload["to_id"], "u_2");
        assert_eq!(payload["receipt"]["error_code"], 114);
    }

    #[tokio::test]
    async fn configure_autoreply_rejects_unsupported_action() {
        let backend = FakeBackend::default();
        let res = configure_autoreply(&backend, "delete", "", "", "contains").await;
        assert!(matches!(res, Err(ActionError::InvalidInput(_))));
    }

    #[tokio::test]
    async fn read_resource_handles_known_and_unknown_uris() {
        let backend = FakeBackend::default();
        let threads_json = read_resource(&backend, "zalo://threads").await;
        assert!(threads_json.contains("t_1"));

        let rules_json = read_resource(&backend, "zalo://autoreply").await;
        assert_eq!(rules_json, "[]");

        let unknown = read_resource(&backend, "zalo://nope").await;
        assert!(unknown.contains("Unknown resource URI: zalo://nope"));
    }
}
