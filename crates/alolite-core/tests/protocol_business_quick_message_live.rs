#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "Manual live QC smoke test"
)]

use alolite_core::common::data_dir;
use alolite_core::protocol::business::{
    create_quick_message, delete_quick_messages, list_quick_messages, update_quick_message,
    QuickMessageCreateDraft, QuickMessageListResult,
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
#[ignore = "live Zalo quick message smoke test; run explicitly with --ignored"]
async fn live_quick_message_list_smoke() {
    let session = load_live_session();
    let res = list_quick_messages(&session, 0, None)
        .await
        .expect("12025 /api/quickmessage/list failed");
    assert!(matches!(res, QuickMessageListResult::FullSnapshot(_)));
}

#[tokio::test]
#[ignore = "live Zalo quick message CRUD smoke test; requires ALOLITE_QC_ALLOW_MUTATION=1"]
async fn live_quick_message_crud_roundtrip() {
    assert_eq!(
        std::env::var("ALOLITE_QC_ALLOW_MUTATION").as_deref(),
        Ok("1"),
        "set ALOLITE_QC_ALLOW_MUTATION=1 to permit live create/update/delete on your account"
    );

    let session = load_live_session();
    let created = create_quick_message(
        &session,
        &QuickMessageCreateDraft {
            keyword: "alolite_qc_tmp".into(),
            title: "[AloLite QC] Temporary quick message".into(),
            media_json: None,
        },
    )
    .await
    .expect("12029 create failed");

    let update_res = update_quick_message(
        &session,
        created.item.id,
        "alolite_qc_tmp",
        "[AloLite QC] Updated temporary quick message",
        None,
        None,
    )
    .await;

    // Always clean up the temporary QC item even if the update step fails.
    let delete_res = delete_quick_messages(&session, &[created.item.id]).await;

    let updated = update_res.expect("12026 update failed");
    assert_eq!(updated.item.id, created.item.id);
    let deleted = delete_res.expect("12032 delete failed");
    assert!(deleted.item_ids.contains(&created.item.id));
}
