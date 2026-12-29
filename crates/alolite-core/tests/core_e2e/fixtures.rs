use std::path::Path;
use std::sync::Arc;

use alolite_common::data_dir::AppPaths;
use alolite_common::keyring_store::MasterKeyStore;
use alolite_core::{CallAudioMode, CoreEngine, CoreEventSink};
use alolite_protocol::messaging::ChatMessage;
use alolite_protocol::session::{LoginInfo, Session};
use alolite_storage::{MessageStore, StoredMessage, StoredThread};
use tempfile::TempDir;

use crate::crypto::TEST_ZPW_KEY;
use crate::event_sink::RecordingEventSink;
use crate::http_server::{FakeZaloServer, RouteHandler};

pub const SELF_UIN: &str = "900001";
pub const PEER_THREAD_ID: &str = "800002";
pub const SEEDED_OUTGOING_MSG_ID: &str = "7001";
pub const SEEDED_INCOMING_MSG_ID: &str = "7002";
pub const SEEDED_OUTGOING_TS: i64 = 1_710_000_000_000;
pub const SEEDED_INCOMING_TS: i64 = 1_710_000_001_000;

pub struct HermeticHarness {
    _dir: TempDir,
    pub db_path: String,
    pub engine: Arc<CoreEngine>,
    pub sink: Arc<RecordingEventSink>,
    pub server: FakeZaloServer,
}

impl HermeticHarness {
    pub async fn start(handler: RouteHandler) -> Self {
        let dir = tempfile::tempdir().expect("create tempdir");
        let db_path = dir
            .path()
            .join("core-e2e.db")
            .to_string_lossy()
            .into_owned();
        seed_thread_and_messages(&db_path);

        let server = FakeZaloServer::start(handler).await;
        let session = build_authenticated_session(dir.path(), &server.base_url());
        let sink = Arc::new(RecordingEventSink::new());

        let sink_trait: Arc<dyn CoreEventSink> = Arc::clone(&sink) as Arc<dyn CoreEventSink>;
        let engine = CoreEngine::builder(session)
            .db_path(&db_path)
            .sink(sink_trait)
            .call_audio_mode(CallAudioMode::Null)
            .persist_settings(false)
            .build();

        Self {
            _dir: dir,
            db_path,
            engine,
            sink,
            server,
        }
    }
}

pub fn seeded_outgoing_chat_message() -> ChatMessage {
    ChatMessage {
        id: SEEDED_OUTGOING_MSG_ID.into(),
        client_message_id: "1710000000111".into(),
        sender: "Tôi".into(),
        sender_id: Some(SELF_UIN.into()),
        text: "Hermetic outgoing seed".into(),
        ts: SEEDED_OUTGOING_TS,
        is_outgoing: true,
        ..Default::default()
    }
}

fn build_authenticated_session(dir: &Path, base_url: &str) -> Session {
    let mut session = Session::new(AppPaths::new(dir), false, false).expect("build session");
    let mut login = LoginInfo::default();
    login.uin = SELF_UIN.into();
    session.login = Some(login);
    session.set_zpw_sek("test-zpw-sek-cookie".into());
    session.imei = "imei-core-e2e".into();
    session.secret_key = Some(TEST_ZPW_KEY.to_vec());
    session.domains.skip_builtin_candidates = true;
    session.domains.chat = base_url.to_string();
    session.domains.group = base_url.to_string();
    session.domains.voice_call = base_url.to_string();
    session
        .domains
        .service_map_candidates
        .insert("reaction".into(), vec![base_url.to_string()]);
    session
        .domains
        .service_map_candidates
        .insert("voice_call".into(), vec![base_url.to_string()]);
    session
}

fn seed_thread_and_messages(db_path: &str) {
    let mut store = MessageStore::open_with_keyring(db_path, &MasterKeyStore::default())
        .expect("open SQLCipher store for seeding");
    store
        .upsert_thread(&StoredThread {
            thread_id: PEER_THREAD_ID.into(),
            name: "Bob".into(),
            is_group: false,
            last_ts: SEEDED_INCOMING_TS,
        })
        .expect("seed thread");
    store
        .upsert_message(&StoredMessage {
            msg_id: SEEDED_OUTGOING_MSG_ID.into(),
            thread_id: PEER_THREAD_ID.into(),
            sender_id: SELF_UIN.into(),
            sender_name: "Tôi".into(),
            text: "Hermetic outgoing seed".into(),
            msg_type: "chat.text".into(),
            ts: SEEDED_OUTGOING_TS,
            is_outgoing: true,
            raw_json: String::new(),
            is_recalled: false,
        })
        .expect("seed outgoing message");
    store
        .upsert_message(&StoredMessage {
            msg_id: SEEDED_INCOMING_MSG_ID.into(),
            thread_id: PEER_THREAD_ID.into(),
            sender_id: PEER_THREAD_ID.into(),
            sender_name: "Bob".into(),
            text: "Hermetic incoming reply".into(),
            msg_type: "chat.text".into(),
            ts: SEEDED_INCOMING_TS,
            is_outgoing: false,
            raw_json: String::new(),
            is_recalled: false,
        })
        .expect("seed incoming message");
}
