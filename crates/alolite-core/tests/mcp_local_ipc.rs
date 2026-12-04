use std::sync::Arc;

use alolite_core::common::data_dir::AppPaths;
use alolite_core::common::keyring_store::{InMemoryKeyringBackend, MasterKeyStore};
use alolite_core::core::{CallAudioMode, CoreEngine};
use alolite_core::mcp::{
    elect_owner_or_attach, CoreOwnerLock, IpcEndpoint, LocalIpcClient, LocalIpcServer,
    OwnerOrClient,
};
use alolite_core::protocol::Session;
use anyhow::Result;
use serde_json::json;

fn build_test_engine(paths: &AppPaths) -> Result<Arc<CoreEngine>> {
    let session = Session::new(paths.clone(), false, false)?;
    let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
    Ok(CoreEngine::builder(session)
        .key_store(key_store)
        .call_audio_mode(CallAudioMode::Null)
        .persist_settings(false)
        .build())
}

#[test]
fn owner_lock_allows_single_winner_and_releases_on_drop() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let paths = AppPaths::new(dir.path());

    let first = CoreOwnerLock::try_acquire(&paths)?;
    assert!(first.is_some());

    let second = CoreOwnerLock::try_acquire(&paths)?;
    assert!(second.is_none());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(paths.core_owner_lock_file())?
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    drop(first);

    let reacquired = CoreOwnerLock::try_acquire(&paths)?;
    assert!(reacquired.is_some());
    Ok(())
}

#[tokio::test]
async fn stale_socket_cleanup_permissions_and_owner_election_bridge() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let paths = AppPaths::new(dir.path());
    std::fs::create_dir_all(paths.data_dir())?;

    // Simulate a stale socket file left behind by a crashed owner.
    let stale_sock = paths.core_ipc_socket_file();
    if let Some(parent) = stale_sock.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&stale_sock, b"stale-socket-placeholder")?;
    assert!(stale_sock.exists());

    let first = elect_owner_or_attach(&paths, || build_test_engine(&paths)).await?;
    assert!(matches!(first, OwnerOrClient::Owner(_)));
    let OwnerOrClient::Owner(server) = first else {
        anyhow::bail!("expected Owner");
    };

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert!(matches!(server.endpoint(), IpcEndpoint::UnixSocket(_)));
        if let IpcEndpoint::UnixSocket(sock_path) = server.endpoint() {
            let mode = std::fs::metadata(sock_path)?.permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    let second = elect_owner_or_attach(&paths, || {
        anyhow::bail!("secondary caller must attach instead of building a second CoreEngine")
    })
    .await?;
    assert!(matches!(second, OwnerOrClient::Client(_)));
    let OwnerOrClient::Client(mut client) = second else {
        anyhow::bail!("expected Client");
    };

    let init_resp = client
        .request(&json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" }))
        .await?;
    assert_eq!(init_resp["result"]["serverInfo"]["name"], "alolite-mcp");

    let tools_resp = client
        .request(&json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }))
        .await?;
    let tools = tools_resp["result"]["tools"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("missing tools array"))?;
    assert!(tools.iter().any(|t| t["name"] == "zalo_list_threads"));

    drop(client);
    server.shutdown().await;

    #[cfg(unix)]
    assert!(!stale_sock.exists());
    Ok(())
}

#[tokio::test]
async fn separate_data_dirs_isolate_owners_and_endpoints() -> Result<()> {
    let root = tempfile::tempdir()?;
    let paths_a = AppPaths::new(root.path().join("profiles").join("alpha"));
    let paths_b = AppPaths::new(root.path().join("profiles").join("beta"));

    assert_ne!(
        IpcEndpoint::for_paths(&paths_a),
        IpcEndpoint::for_paths(&paths_b)
    );

    let srv_a = LocalIpcServer::try_bind(&paths_a, build_test_engine(&paths_a)?)?
        .ok_or_else(|| anyhow::anyhow!("srv_a should bind"))?;
    let srv_b = LocalIpcServer::try_bind(&paths_b, build_test_engine(&paths_b)?)?
        .ok_or_else(|| anyhow::anyhow!("srv_b should bind"))?;

    let mut client_a = LocalIpcClient::connect(&paths_a).await?;
    let mut client_b = LocalIpcClient::connect(&paths_b).await?;

    let req_a = json!({ "jsonrpc": "2.0", "id": 10, "method": "initialize" });
    let req_b = json!({ "jsonrpc": "2.0", "id": 11, "method": "initialize" });
    let (resp_a, resp_b) = tokio::try_join!(client_a.request(&req_a), client_b.request(&req_b))?;
    assert_eq!(resp_a["id"], 10);
    assert_eq!(resp_b["id"], 11);

    drop(client_a);
    drop(client_b);
    srv_a.shutdown().await;
    srv_b.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn concurrent_owner_election_elects_single_owner_and_re_elects_after_shutdown() -> Result<()>
{
    let root = tempfile::tempdir()?;
    let paths = Arc::new(AppPaths::new(root.path()));
    let barrier = Arc::new(tokio::sync::Barrier::new(6));

    let mut handles = Vec::new();
    for _ in 0..6 {
        let p = Arc::clone(&paths);
        let b = Arc::clone(&barrier);
        handles.push(tokio::spawn(async move {
            b.wait().await;
            elect_owner_or_attach(&p, || build_test_engine(&p)).await
        }));
    }

    let mut owners = Vec::new();
    let mut clients = Vec::new();
    for h in handles {
        match h.await?? {
            OwnerOrClient::Owner(srv) => owners.push(srv),
            OwnerOrClient::Client(cli) => clients.push(cli),
        }
    }

    assert_eq!(owners.len(), 1);
    assert_eq!(clients.len(), 5);

    // Multi-client concurrent JSON-RPC requests over the same socket
    let req_futures = clients
        .into_iter()
        .enumerate()
        .map(|(idx, mut cli)| async move {
            let resp = cli
                .request(&json!({ "jsonrpc": "2.0", "id": idx + 100, "method": "initialize" }))
                .await?;
            assert_eq!(resp["id"], idx + 100);
            Ok::<(), anyhow::Error>(())
        });
    futures_util::future::try_join_all(req_futures).await?;

    let owner = owners
        .into_iter()
        .next()
        .ok_or_else(|| anyhow::anyhow!("missing owner"))?;
    owner.shutdown().await;

    // Re-election succeeds after previous owner shuts down
    let next_owner = elect_owner_or_attach(&paths, || build_test_engine(&paths)).await?;
    assert!(matches!(next_owner, OwnerOrClient::Owner(_)));
    if let OwnerOrClient::Owner(srv) = next_owner {
        srv.shutdown().await;
    }
    Ok(())
}

#[tokio::test]
async fn forward_io_handles_mcp_notifications_without_deadlock_and_half_closes() -> Result<()> {
    let root = tempfile::tempdir()?;
    let paths = AppPaths::new(root.path());

    let srv = LocalIpcServer::try_bind(&paths, build_test_engine(&paths)?)?
        .ok_or_else(|| anyhow::anyhow!("expected server bind"))?;
    let client = LocalIpcClient::connect(&paths).await?;

    // Send an MCP notification (no `id`, no server response) followed by a normal request, then EOF.
    let input = concat!(
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":7,"method":"initialize"}"#,
        "\n",
    );
    let mut output = Vec::new();
    tokio::time::timeout(
        std::time::Duration::from_secs(3),
        client.forward_io(input.as_bytes(), &mut output),
    )
    .await??;

    let out_str = String::from_utf8(output)?;
    let parsed: serde_json::Value = serde_json::from_str(out_str.trim())?;
    assert_eq!(parsed["id"], 7);
    assert_eq!(parsed["result"]["serverInfo"]["name"], "alolite-mcp");

    srv.shutdown().await;
    Ok(())
}

#[test]
fn core_ipc_socket_file_falls_back_when_data_dir_exceeds_sun_path() -> Result<()> {
    let root = tempfile::tempdir()?;
    let long_dir = root.path().join("a".repeat(120));
    let paths = AppPaths::new(&long_dir);
    let sock = paths.core_ipc_socket_file();
    assert!(sock.as_os_str().len() <= 100);
    assert!(!sock.starts_with(&long_dir));
    Ok(())
}
