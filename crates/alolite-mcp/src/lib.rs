mod actions;
pub mod cli;
pub mod http;
pub mod ipc_bridge;
pub mod jsonrpc;
pub mod rest;

pub use cli::{extract_mcp_invocation_args, run_mcp_cli, run_mcp_cli_blocking};
pub use http::{run_local_http_server, serve_http_listener, DEFAULT_API_PORT};
pub use ipc_bridge::{
    elect_owner_or_attach, run_mcp_io_with_election, run_mcp_stdio_with_election, CoreOwnerLock,
    IpcEndpoint, LocalIpcClient, LocalIpcServer, OwnerOrClient,
};
pub use jsonrpc::{
    handle_mcp_request, run_mcp_stdio_server, serve_mcp_io, McpParamsWireData, McpRequestWireData,
    ToolArgsWireData,
};
pub use rest::handle_rest_request;

#[cfg(test)]
mod tests {
    use super::*;
    use alolite_common::keyring_store::{InMemoryKeyringBackend, MasterKeyStore};
    use alolite_core::{CallAudioMode, CoreEngine};
    use alolite_protocol::Session;
    use alolite_storage::{self as storage, MessageStore};
    use serde_json::json;
    use std::sync::Arc;

    #[tokio::test]
    async fn mcp_and_rest_handlers_expose_tools_and_search() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let db_file = std::env::temp_dir().join(format!("alolite-mcp-test-{nonce}.db"));
        let db_path = db_file.to_str().unwrap();
        let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));

        {
            let mut store = MessageStore::open_with_keyring(db_path, &key_store).unwrap();
            store
                .upsert_message(&storage::StoredMessage {
                    msg_id: "m_mcp_1".into(),
                    thread_id: "t_mcp".into(),
                    sender_id: "u1".into(),
                    sender_name: "Alice".into(),
                    text: "Tích hợp MCP và REST API thành công".into(),
                    msg_type: "chat.text".into(),
                    ts: 123456,
                    is_outgoing: false,
                    raw_json: String::new(),
                    is_recalled: false,
                })
                .unwrap();
        }

        let session = Session::new(
            alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        let engine = CoreEngine::builder(session)
            .key_store(key_store)
            .db_path(db_path)
            .call_audio_mode(CallAudioMode::Null)
            .persist_settings(false)
            .build();

        let init_resp = handle_mcp_request(
            &engine,
            &json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" }),
        )
        .await
        .unwrap();
        assert_eq!(init_resp["result"]["serverInfo"]["name"], "alolite-mcp");

        let tools_resp = handle_mcp_request(
            &engine,
            &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
        )
        .await
        .unwrap();
        let tools = tools_resp["result"]["tools"].as_array().unwrap();
        assert!(tools.iter().any(|t| t["name"] == "zalo_search_messages"));
        assert!(!tools.iter().any(|t| t["name"] == "zalo_schedule_message"));

        let (status, search_val) =
            handle_rest_request(&engine, "GET", "/api/v1/search?q=MCP", "").await;
        assert_eq!(status, 200);
        assert_eq!(search_val["results"].as_array().unwrap().len(), 1);

        drop(std::fs::remove_file(&db_file));
    }
}
