#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::print_stdout,
    reason = "Opt-in live Zalo read-only contract smoke suite"
)]

use alolite_common::data_dir;
use alolite_protocol::messaging::threads::labels::fetch_conversation_labels;
use alolite_protocol::session::Session;

fn require_live_smoke_opt_in() -> bool {
    if std::env::var("ALOLITE_LIVE_SMOKE").as_deref() == Ok("1") {
        true
    } else {
        println!("SKIP: set ALOLITE_LIVE_SMOKE=1 to run live Zalo read-only contract smoke tests");
        false
    }
}

fn load_live_session() -> Session {
    let paths = data_dir::initialize(&[]).expect("resolve AloLite data directory");
    let session_path = match std::env::var("ALOLITE_QC_UIN") {
        Ok(uin) if !uin.trim().is_empty() => paths.account_session_file(uin.trim()),
        _ => paths.session_file(),
    };
    let mut session = Session::new(paths.clone(), false, false).expect("init session");
    session.load_or_init_device_identity(paths.device_file());
    session
        .load_from_file(&session_path)
        .expect("load saved session (log in via AloLite desktop first)");
    assert!(
        session.login.is_some() && session.has_live_credentials(),
        "saved session is not logged in"
    );
    session
}

#[tokio::test]
#[ignore = "live Zalo read-only contract smoke test; run with ALOLITE_LIVE_SMOKE=1 --ignored"]
async fn live_contract_session_status_valid() {
    if !require_live_smoke_opt_in() {
        return;
    }
    let session = load_live_session();
    let status = session.session_status().await;
    println!("live_contract_session_status_valid: status={status:?}");
    assert!(
        status.is_valid(),
        "expected live session_status to be Valid, got {status:?}"
    );
}

#[tokio::test]
#[ignore = "live Zalo read-only contract smoke test; run with ALOLITE_LIVE_SMOKE=1 --ignored"]
async fn live_contract_profile_me_roundtrip() {
    if !require_live_smoke_opt_in() {
        return;
    }
    let mut session = load_live_session();
    let profile = session
        .sync_profile_me()
        .await
        .expect("live sync_profile_me returned None");
    let (display_name, avatar) = profile;
    println!(
        "live_contract_profile_me_roundtrip: ok name_len={} has_avatar={}",
        display_name.len(),
        !avatar.is_empty()
    );
    assert!(
        !display_name.trim().is_empty(),
        "live profile display_name must be non-empty"
    );
}

#[tokio::test]
#[ignore = "live Zalo read-only contract smoke test; run with ALOLITE_LIVE_SMOKE=1 --ignored"]
async fn live_contract_account_settings_readable() {
    if !require_live_smoke_opt_in() {
        return;
    }
    let session = load_live_session();
    let settings = session
        .fetch_account_settings()
        .await
        .expect("live fetch_account_settings failed");
    println!(
        "live_contract_account_settings_readable: ok show_online_status={:?}",
        settings.show_online_status
    );
}

#[tokio::test]
#[ignore = "live Zalo read-only contract smoke test; run with ALOLITE_LIVE_SMOKE=1 --ignored"]
async fn live_contract_conversation_labels_readable() {
    if !require_live_smoke_opt_in() {
        return;
    }
    let session = load_live_session();
    let snapshot = fetch_conversation_labels(&session)
        .await
        .expect("live fetch_conversation_labels failed");
    println!(
        "live_contract_conversation_labels_readable: ok version={} count={}",
        snapshot.version,
        snapshot.labels.len()
    );
}
