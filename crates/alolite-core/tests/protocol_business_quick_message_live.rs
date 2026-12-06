#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "Ignored live QC smoke test"
)]

use alolite_core::common::data_dir::AppPaths;
use alolite_core::protocol::business::{
    create_quick_message, delete_quick_messages, list_quick_messages, update_quick_message,
    QuickMessageCreateDraft, QuickMessageListResult,
};
use alolite_core::protocol::session::Session;

fn load_live_session() -> Session {
    let paths = AppPaths::default();
    let mut session = Session::new(paths, false, false).expect("init session");
    session
        .load_saved()
        .expect("saved desktop session must exist for live QC");
    session
}

#[tokio::test]
#[ignore = "requires live Zalo session in local AppPaths"]
async fn live_quick_message_list_smoke() {
    let session = load_live_session();
    let res = list_quick_messages(&session, 0, None)
        .await
        .expect("list_quick_messages must succeed");
    assert!(matches!(res, QuickMessageListResult::FullSnapshot(_)));
}

#[tokio::test]
#[ignore = "requires live Zalo session and ALOLITE_QC_ALLOW_MUTATION=1"]
async fn live_quick_message_crud_roundtrip() {
    if std::env::var("ALOLITE_QC_ALLOW_MUTATION").as_deref() != Ok("1") {
        return;
    }
    let session = load_live_session();
    let created = create_quick_message(
        &session,
        &QuickMessageCreateDraft {
            keyword: "alolite_qc_tmp".into(),
            title: "AloLite QC temporary quick message".into(),
            media_json: None,
        },
    )
    .await
    .expect("create quick message");

    let update_res = update_quick_message(
        &session,
        created.item.id,
        "alolite_qc_tmp",
        "AloLite QC updated",
        None,
        None,
    )
    .await;

    let delete_res = delete_quick_messages(&session, &[created.item.id]).await;
    update_res.expect("update quick message");
    delete_res.expect("delete quick message");
}
