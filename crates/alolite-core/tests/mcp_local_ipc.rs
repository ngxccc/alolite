use std::sync::Arc;

use alolite_core::common::data_dir::AppPaths;
use alolite_core::common::keyring_store::{InMemoryKeyringBackend, MasterKeyStore};
use alolite_core::core::{CallAudioMode, CoreEngine};
use alolite_core::mcp::{
    elect_owner_or_attach, CoreOwnerLock, IpcEndpoint, LocalIpcClient, LocalIpcServer,
    OwnerOrClient,
};
use alolite_core::protocol::Session;
use serde_json::json;

fn build_test_engine(paths: &AppPaths) -> anyhow::Result<Arc<CoreEngine>> {
    let session = Session::new(paths.clone(), false, false)?;
    let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
    Ok(CoreEngine::builder(session)
        .key_store(key_store)
        .call_audio_mode(CallAudioMode::Null)
        .persist_settings(false)
        .build())
}

#[test]
fn owner_lock_allows_single_winner_and_releases_on_drop() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());

    let first = CoreOwnerLock::try_acquire(&paths).unwrap();
    assert!(first.is_some());

    let second = CoreOwnerLock::try_acquire(&paths).unwrap();
    assert!(second.is_none());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(paths.core_owner_lock_file())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    drop(first);

    let reacquired = CoreOwnerLock::try_acquire(&paths).unwrap();
    assert!(reacquired.is_some());
}

#[tokio::test]
async fn stale_socket_cleanup_permissions_and_owner_election_bridge() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    std::fs::create_dir_all(paths.data_dir()).unwrap();

    // Simulate a stale socket file left behind by a crashed owner.
    let stale_sock = paths.core_ipc_socket_file();
    if let Some(parent) = stale_sock.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(&stale_sock, b"stale-socket-placeholder").unwrap();
    assert!(stale_sock.exists());

    let first = elect_owner_or_attach(&paths, || build_test_engine(&paths))
        .await
        .unwrap();
    assert!(matches!(first, OwnerOrClient::Owner(_)));
    let OwnerOrClient::Owner(server) = first else {
        return;
    };

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert!(matches!(server.endpoint(), IpcEndpoint::UnixSocket(_)));
        if let IpcEndpoint::UnixSocket(sock_path) = server.endpoint() {
            let mode = std::fs::metadata(sock_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    let second = elect_owner_or_attach(&paths, || {
        anyhow::bail!("secondary caller must attach instead of building a second CoreEngine")
    })
    .await
    .unwrap();
    assert!(matches!(second, OwnerOrClient::Client(_)));
    let OwnerOrClient::Client(mut client) = second else {
        return;
    };

    let init_resp = client
        .request(&json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" }))
        .await
        .unwrap();
    assert_eq!(init_resp["result"]["serverInfo"]["name"], "alolite-mcp");

    let tools_resp = client
        .request(&json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }))
        .await
        .unwrap();
    let tools = tools_resp["result"]["tools"].as_array().unwrap();
    assert!(tools.iter().any(|t| t["name"] == "zalo_list_threads"));

    drop(client);
    server.shutdown().await;

    #[cfg(unix)]
    assert!(!stale_sock.exists());
}

#[tokio::test]
async fn separate_data_dirs_isolate_owners_and_endpoints() {
    let root = tempfile::tempdir().unwrap();
    let paths_a = AppPaths::new(root.path().join("profiles").join("alpha"));
    let paths_b = AppPaths::new(root.path().join("profiles").join("beta"));

    assert_ne!(
        IpcEndpoint::for_paths(&paths_a),
        IpcEndpoint::for_paths(&paths_b)
    );

    let srv_a = LocalIpcServer::try_bind(&paths_a, build_test_engine(&paths_a).unwrap())
        .unwrap()
        .unwrap();
    let srv_b = LocalIpcServer::try_bind(&paths_b, build_test_engine(&paths_b).unwrap())
        .unwrap()
        .unwrap();

    let mut client_a = LocalIpcClient::connect(&paths_a).await.unwrap();
    let mut client_b = LocalIpcClient::connect(&paths_b).await.unwrap();

    let resp_a = client_a
        .request(&json!({ "jsonrpc": "2.0", "id": 10, "method": "initialize" }))
        .await
        .unwrap();
    let resp_b = client_b
        .request(&json!({ "jsonrpc": "2.0", "id": 11, "method": "initialize" }))
        .await
        .unwrap();
    assert_eq!(resp_a["id"], 10);
    assert_eq!(resp_b["id"], 11);

    drop(client_a);
    drop(client_b);
    srv_a.shutdown().await;
    srv_b.shutdown().await;
}
