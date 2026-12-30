use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use alolite_common::data_dir::AppPaths;
use alolite_common::keyring_store::{InMemoryKeyringBackend, MasterKeyStore};
use alolite_core::core::ipc::CoreCommand;
use alolite_core::core::{AutoReplyRule, CallAudioMode, CoreEngine, CoreEvent, CoreEventSink};
use alolite_mcp::{
    elect_owner_or_attach, run_mcp_io_with_election, LocalIpcClient, LocalIpcServer, OwnerOrClient,
};
use alolite_protocol::Session;
use alolite_storage::{MessageStore, StoredMessage, StoredThread};
use anyhow::{Context, Result};
use serde_json::{json, Value};
use tokio::io::AsyncReadExt;

struct DesktopTestSink {
    events: Mutex<Vec<CoreEvent>>,
}

impl DesktopTestSink {
    fn new() -> Self {
        Self {
            events: Mutex::new(Vec::new()),
        }
    }
}

impl CoreEventSink for DesktopTestSink {
    fn emit(&self, event: CoreEvent) {
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(event);
    }
}

fn seed_history_db(db_path: &std::path::Path, key_store: &MasterKeyStore) -> Result<()> {
    let mut store = MessageStore::open_with_keyring(db_path, key_store)?;
    store.upsert_thread(&StoredThread {
        thread_id: "t_shared".into(),
        name: "Alice".into(),
        is_group: false,
        last_ts: 1_700_000_002_000,
    })?;
    store.upsert_message(&StoredMessage {
        msg_id: "m_shared_1".into(),
        thread_id: "t_shared".into(),
        sender_id: "u_alice".into(),
        sender_name: "Alice".into(),
        text: "Hello from GUI history".into(),
        msg_type: "chat.text".into(),
        ts: 1_700_000_001_000,
        is_outgoing: false,
        raw_json: String::new(),
        is_recalled: false,
    })?;
    store.upsert_message(&StoredMessage {
        msg_id: "m_shared_2".into(),
        thread_id: "t_shared".into(),
        sender_id: "u_alice".into(),
        sender_name: "Alice".into(),
        text: "Concurrent MCP sync token alpha-205".into(),
        msg_type: "chat.text".into(),
        ts: 1_700_000_002_000,
        is_outgoing: false,
        raw_json: String::new(),
        is_recalled: false,
    })?;
    Ok(())
}

fn build_gui_engine(
    paths: &AppPaths,
    db_path: &std::path::Path,
    key_store: MasterKeyStore,
) -> Result<Arc<CoreEngine>> {
    let session = Session::new(paths.clone(), false, false)?;
    let db_str = db_path
        .to_str()
        .context("temp history db path is not valid UTF-8")?;
    Ok(CoreEngine::builder(session)
        .sink(Arc::new(DesktopTestSink::new()))
        .db_path(db_str)
        .key_store(key_store)
        .call_audio_mode(CallAudioMode::Null)
        .persist_settings(false)
        .build())
}

fn build_headless_engine(
    paths: &AppPaths,
    db_path: &std::path::Path,
    key_store: MasterKeyStore,
) -> Result<Arc<CoreEngine>> {
    let session = Session::new(paths.clone(), false, false)?;
    let db_str = db_path
        .to_str()
        .context("temp history db path is not valid UTF-8")?;
    Ok(CoreEngine::builder(session)
        .db_path(db_str)
        .key_store(key_store)
        .call_audio_mode(CallAudioMode::Null)
        .persist_settings(false)
        .build())
}

fn parse_tool_payload(resp: &Value) -> Result<Value> {
    let text = resp["result"]["content"][0]["text"]
        .as_str()
        .context("missing MCP tool content text")?;
    serde_json::from_str(text).context("invalid JSON inside MCP tool response")
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "end-to-end GUI owner and attached MCP client IPC integration test"
)]
async fn gui_owner_and_attached_mcp_client_share_live_state_without_duplicate_loops() -> Result<()>
{
    let dir = tempfile::tempdir()?;
    let paths = AppPaths::new(dir.path());
    let db_path = dir.path().join("gui_shared_history.db");
    let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
    seed_history_db(&db_path, &key_store)?;

    let gui_engine = build_gui_engine(&paths, &db_path, key_store)?;
    let gui_server = LocalIpcServer::try_bind(&paths, Arc::clone(&gui_engine))?
        .context("GUI failed to acquire CoreOwnerLock and bind local IPC")?;
    gui_engine.start_background_loops(None);
    gui_engine.start_background_loops(None);
    assert!(gui_engine.background_loops_started());

    let mcp_built_engine = Arc::new(AtomicBool::new(false));
    let mcp_built_flag = Arc::clone(&mcp_built_engine);
    let elected = elect_owner_or_attach(&paths, move || {
        mcp_built_flag.store(true, Ordering::SeqCst);
        anyhow::bail!("MCP must attach to running GUI instead of building a second CoreEngine")
    })
    .await?;
    assert!(
        !mcp_built_engine.load(Ordering::SeqCst),
        "build closure must not execute when GUI owns the CoreEngine"
    );
    let OwnerOrClient::Client(mut mcp_client) = elected else {
        anyhow::bail!("expected MCP to attach as Client to running GUI");
    };

    let gui_ref = Arc::clone(&gui_engine);
    let gui_task = async move {
        let status = gui_ref.status().await;
        let threads = gui_ref.list_threads(10).await;
        let msgs = gui_ref.get_messages("t_shared", 10).await?;
        anyhow::Ok((status, threads, msgs))
    };

    let mcp_task = async move {
        let status_resp = mcp_client
            .request(&json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": { "name": "zalo_status", "arguments": {} }
            }))
            .await?;
        let threads_resp = mcp_client
            .request(&json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": { "name": "zalo_list_threads", "arguments": { "limit": 10 } }
            }))
            .await?;
        let msgs_resp = mcp_client
            .request(&json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "zalo_get_messages",
                    "arguments": { "thread_id": "t_shared", "limit": 10 }
                }
            }))
            .await?;
        let search_resp = mcp_client
            .request(&json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": {
                    "name": "zalo_search_messages",
                    "arguments": { "query": "alpha-205", "limit": 10 }
                }
            }))
            .await?;
        let add_rule_resp = mcp_client
            .request(&json!({
                "jsonrpc": "2.0",
                "id": 5,
                "method": "tools/call",
                "params": {
                    "name": "zalo_configure_autoreply",
                    "arguments": {
                        "action": "add",
                        "keyword": "mcp-ping",
                        "reply_text": "mcp-pong",
                        "match_mode": "contains"
                    }
                }
            }))
            .await?;
        anyhow::Ok((
            mcp_client,
            status_resp,
            threads_resp,
            msgs_resp,
            search_resp,
            add_rule_resp,
        ))
    };

    let (
        (gui_status, gui_threads, gui_msgs),
        (mut mcp_client, status_resp, threads_resp, msgs_resp, search_resp, add_rule_resp),
    ) = tokio::try_join!(gui_task, mcp_task)?;

    assert!(gui_status.threads_in_db >= 1);
    assert!(gui_threads.iter().any(|t| t.id == "t_shared"));
    assert_eq!(gui_msgs.len(), 2);

    let status_payload = parse_tool_payload(&status_resp)?;
    assert!(
        status_payload["threads_in_db"].as_u64().unwrap_or(0) >= 1,
        "MCP status should reflect GUI DB state"
    );

    let threads_payload = parse_tool_payload(&threads_resp)?;
    let threads_arr = threads_payload["threads"]
        .as_array()
        .context("zalo_list_threads should return threads array")?;
    assert!(threads_arr.iter().any(|t| t["id"] == "t_shared"));

    let msgs_payload = parse_tool_payload(&msgs_resp)?;
    let msgs_arr = msgs_payload["messages"]
        .as_array()
        .context("zalo_get_messages should return messages array")?;
    assert_eq!(msgs_arr.len(), 2);

    let search_payload = parse_tool_payload(&search_resp)?;
    let search_arr = search_payload["results"]
        .as_array()
        .context("zalo_search_messages should return results array")?;
    assert_eq!(search_arr.len(), 1);
    assert_eq!(search_arr[0]["msg_id"], "m_shared_2");

    let add_payload = parse_tool_payload(&add_rule_resp)?;
    assert_eq!(add_payload["ok"], true);

    let live_gui_rules = gui_engine.autoreply_rules();
    assert!(
        live_gui_rules.iter().any(|r| r.keyword == "mcp-ping"),
        "rule added via MCP must be immediately visible on GUI CoreEngine"
    );

    gui_engine
        .dispatch_command(CoreCommand::SaveAutoreplyRules {
            rules: vec![AutoReplyRule {
                id: "gui_r1".into(),
                keyword: "gui-ping".into(),
                match_mode: "contains".into(),
                reply_text: "gui-pong".into(),
                enabled: true,
                scope: "all".into(),
            }],
        })
        .await
        .map_err(|e| anyhow::anyhow!("GUI SaveAutoreplyRules failed: {}", e.message))?;

    let list_rules_resp = mcp_client
        .request(&json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": { "name": "zalo_configure_autoreply", "arguments": { "action": "list" } }
        }))
        .await?;
    let list_rules_payload = parse_tool_payload(&list_rules_resp)?;
    let rules_arr = list_rules_payload["rules"]
        .as_array()
        .context("zalo_configure_autoreply list should return rules array")?;
    assert!(
        rules_arr.iter().any(|r| r["keyword"] == "gui-ping"),
        "rule saved via GUI CoreCommand must be immediately visible to attached MCP client"
    );

    drop(mcp_client);
    gui_server.shutdown().await;
    gui_engine.shutdown(Duration::from_secs(1)).await;
    Ok(())
}

#[tokio::test]
async fn headless_mcp_hosts_engine_starts_loops_and_releases_lock_on_shutdown() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let paths = AppPaths::new(dir.path());
    let db_path = dir.path().join("headless_history.db");
    let backend = Arc::new(InMemoryKeyringBackend::default());
    let key_store = MasterKeyStore::with_backend(Arc::clone(&backend) as _);
    seed_history_db(&db_path, &key_store)?;

    let captured_engine: Arc<Mutex<Option<Arc<CoreEngine>>>> = Arc::new(Mutex::new(None));
    let captured_ref = Arc::clone(&captured_engine);
    let paths_for_build = paths.clone();
    let db_for_build = db_path.clone();
    let build_key_store = MasterKeyStore::with_backend(Arc::clone(&backend) as _);

    let requests = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"zalo_status","arguments":{}}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"zalo_list_threads","arguments":{"limit":5}}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"zalo_configure_autoreply","arguments":{"action":"add","keyword":"away","reply_text":"brb"}}}"#,
        "\n",
    );
    let (writer_end, mut reader_end) = tokio::io::duplex(64 * 1024);

    run_mcp_io_with_election(
        &paths,
        move || {
            let eng = build_headless_engine(&paths_for_build, &db_for_build, build_key_store)?;
            *captured_ref
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&eng));
            Ok(eng)
        },
        requests.as_bytes(),
        writer_end,
    )
    .await?;

    let engine = captured_engine
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
        .context("headless build closure must run when GUI is closed")?;
    assert!(
        engine.background_loops_started(),
        "headless MCP owner must start CoreEngine background sync loops"
    );

    let mut output = Vec::new();
    reader_end.read_to_end(&mut output).await?;
    let out_str = String::from_utf8(output)?;
    let lines: Vec<Value> = out_str
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(serde_json::from_str)
        .collect::<std::result::Result<_, _>>()?;
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[0]["result"]["serverInfo"]["name"], "alolite-mcp");
    assert!(
        parse_tool_payload(&lines[1])?["threads_in_db"]
            .as_u64()
            .unwrap_or(0)
            >= 1
    );
    assert!(parse_tool_payload(&lines[2])?["threads"]
        .as_array()
        .is_some_and(|arr| arr.iter().any(|t| t["id"] == "t_shared")));
    assert_eq!(parse_tool_payload(&lines[3])?["ok"], true);

    #[cfg(unix)]
    assert!(
        !paths.core_ipc_socket_file().exists(),
        "headless MCP shutdown must clean up Unix socket"
    );

    let gui_engine = build_gui_engine(&paths, &db_path, MasterKeyStore::with_backend(backend))?;
    let gui_server = LocalIpcServer::try_bind(&paths, Arc::clone(&gui_engine))?
        .context("GUI should acquire CoreOwnerLock cleanly after headless MCP exits")?;
    gui_server.shutdown().await;
    gui_engine.shutdown(Duration::from_secs(1)).await;
    Ok(())
}

#[tokio::test]
async fn gui_shutdown_allows_mcp_headless_reelection_and_reverse_handoff() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let paths = AppPaths::new(dir.path());
    let db_path = dir.path().join("handoff_history.db");
    let backend = Arc::new(InMemoryKeyringBackend::default());
    let seed_ks = MasterKeyStore::with_backend(Arc::clone(&backend) as _);
    seed_history_db(&db_path, &seed_ks)?;

    let gui_engine = build_gui_engine(
        &paths,
        &db_path,
        MasterKeyStore::with_backend(Arc::clone(&backend) as _),
    )?;
    let gui_server = LocalIpcServer::try_bind(&paths, Arc::clone(&gui_engine))?
        .context("initial GUI bind must succeed")?;
    gui_engine.start_background_loops(None);

    let mut attached = LocalIpcClient::connect(&paths).await?;
    let resp = attached
        .request(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": "zalo_status", "arguments": {} }
        }))
        .await?;
    assert!(
        parse_tool_payload(&resp)?["threads_in_db"]
            .as_u64()
            .unwrap_or(0)
            >= 1
    );
    drop(attached);

    gui_server.shutdown().await;
    gui_engine.shutdown(Duration::from_secs(1)).await;

    let elected = elect_owner_or_attach(&paths, || {
        build_headless_engine(
            &paths,
            &db_path,
            MasterKeyStore::with_backend(Arc::clone(&backend) as _),
        )
    })
    .await?;
    let OwnerOrClient::Owner(mcp_server) = elected else {
        anyhow::bail!("MCP must become headless Owner after GUI shuts down");
    };
    let mcp_engine = Arc::clone(mcp_server.engine());
    mcp_engine.start_background_loops(None);
    assert!(mcp_engine.background_loops_started());

    let mut second_mcp = LocalIpcClient::connect(&paths).await?;
    let resp2 = second_mcp
        .request(&json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": { "name": "zalo_list_threads", "arguments": { "limit": 5 } }
        }))
        .await?;
    assert!(parse_tool_payload(&resp2)?["threads"]
        .as_array()
        .is_some_and(|arr| arr.iter().any(|t| t["id"] == "t_shared")));
    drop(second_mcp);

    mcp_server.shutdown().await;
    mcp_engine.shutdown(Duration::from_secs(1)).await;

    let gui_engine_2 = build_gui_engine(&paths, &db_path, MasterKeyStore::with_backend(backend))?;
    let gui_server_2 = LocalIpcServer::try_bind(&paths, Arc::clone(&gui_engine_2))?
        .context("GUI must re-acquire ownership after headless MCP shuts down")?;
    gui_server_2.shutdown().await;
    gui_engine_2.shutdown(Duration::from_secs(1)).await;
    Ok(())
}

#[tokio::test]
async fn start_background_loops_is_idempotent_and_noop_after_shutdown() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let paths = AppPaths::new(dir.path());
    let db_path = dir.path().join("idempotent_history.db");

    let engine = build_headless_engine(
        &paths,
        &db_path,
        MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default())),
    )?;
    assert!(!engine.background_loops_started());
    engine.start_background_loops(None);
    assert!(engine.background_loops_started());
    engine.start_background_loops(None);
    assert!(engine.background_loops_started());
    engine.shutdown(Duration::from_secs(1)).await;

    let stopped_engine = build_headless_engine(
        &paths,
        &db_path,
        MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default())),
    )?;
    stopped_engine.shutdown(Duration::from_secs(1)).await;
    stopped_engine.start_background_loops(None);
    assert!(
        !stopped_engine.background_loops_started(),
        "start_background_loops must be a no-op after shutdown"
    );
    Ok(())
}
