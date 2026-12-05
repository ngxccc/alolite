#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::print_stdout,
    reason = "Manual live QC smoke test"
)]

use alolite_core::common::data_dir;
use alolite_core::protocol::business::{
    create_server_auto_reply, delete_server_auto_reply, list_server_auto_replies,
    update_server_auto_reply, ServerAutoReplyDraft, ServerAutoReplyScope,
};
use alolite_core::protocol::session::Session;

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
#[ignore = "live Zalo zBusiness smoke test; run explicitly with --ignored"]
async fn live_list_server_auto_replies() {
    let session = load_live_session();
    let snapshot = list_server_auto_replies(&session, 0, Some("vi"))
        .await
        .expect("12048 /api/autoreply/list failed");
    println!(
        "QC list ok: version={}, rules={}",
        snapshot.version,
        snapshot.rules.len()
    );
    for rule in &snapshot.rules {
        println!(
            "  id={} enable={} scope={:?} start={} end={} uids={}",
            rule.id,
            rule.enable,
            rule.scope,
            rule.start_time,
            rule.end_time,
            rule.uids.len()
        );
    }
}

#[tokio::test]
#[ignore = "live Zalo zBusiness CRUD smoke test; requires ALOLITE_QC_ALLOW_MUTATION=1"]
async fn live_crud_server_auto_reply_roundtrip() {
    assert_eq!(
        std::env::var("ALOLITE_QC_ALLOW_MUTATION").as_deref(),
        Ok("1"),
        "set ALOLITE_QC_ALLOW_MUTATION=1 to permit live create/update/delete on your account"
    );

    let session = load_live_session();
    let before = list_server_auto_replies(&session, 0, Some("vi"))
        .await
        .expect("initial 12048 list failed");
    println!(
        "QC before: version={}, rules={}",
        before.version,
        before.rules.len()
    );

    let draft = ServerAutoReplyDraft {
        enable: false,
        content: "[AloLite QC] Temporary auto-reply rule".into(),
        start_time: 0,
        end_time: 0,
        recurrence: Vec::new(),
        scope: ServerAutoReplyScope::Everyone,
        uids: Vec::new(),
    };
    let created = create_server_auto_reply(&session, &draft, Some("vi"))
        .await
        .expect("12049 create failed");
    println!("QC created: id={}", created.id);

    let mut updated_draft = draft;
    updated_draft.content = "[AloLite QC] Updated temporary auto-reply rule".into();
    let update_res =
        update_server_auto_reply(&session, created.id, &updated_draft, Some("vi")).await;

    // Always clean up the temporary QC rule even if the update step fails.
    let delete_res = delete_server_auto_reply(&session, created.id, Some("vi")).await;

    let updated = update_res.expect("12050 update failed");
    assert_eq!(updated.id, created.id);
    println!("QC updated: id={}", updated.id);

    let deleted_id = delete_res.expect("12051 delete failed");
    assert_eq!(deleted_id, created.id);
    println!("QC deleted: id={deleted_id}");
}
