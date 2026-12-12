#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::let_underscore_must_use,
    reason = "Integration test helpers"
)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use alolite_core::common::keyring_store::{InMemoryKeyringBackend, MasterKeyStore};
use alolite_core::core::autoreply::{load_autoreply_rules, save_autoreply_rules, AutoReplyRule};
use alolite_core::core::engine::CoreEngine;
use alolite_core::core::events::{CoreEvent, CoreEventSink};
use alolite_core::core::settings::AppSettings;
use alolite_core::core::stickers::{
    builtin_pack_stickers, export_custom_stickers_template, load_custom_sticker_packs,
};
use alolite_core::data_dir::{self, AppPaths};
use alolite_core::messaging::{ChatMessage, Thread};
use alolite_core::services::account_manager::{
    delete_saved_account, list_saved_accounts, save_current_account_snapshot, switch_to_account,
};
use alolite_core::session::{LoginInfo, Session};
use alolite_core::storage::{load_threads_cache_with_keyring, save_threads_cache_with_keyring};

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let seq = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("{prefix}-{}-{nonce}-{seq}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct NoopSink;
impl CoreEventSink for NoopSink {
    fn emit(&self, _event: CoreEvent) {}
}

#[test]
fn initialize_returns_app_paths_without_mutating_process_cwd() {
    let cwd_before = std::env::current_dir().unwrap();
    let dir_a = TempDir::new("alolite-init-a");
    let dir_b = TempDir::new("alolite-init-b");

    let paths_a = data_dir::initialize(&[
        "--data-dir".into(),
        dir_a.path().to_string_lossy().into_owned(),
    ])
    .unwrap();
    assert_eq!(std::env::current_dir().unwrap(), cwd_before);
    assert_eq!(paths_a.data_dir(), dir_a.path());

    let paths_b = data_dir::initialize(&[
        "--data-dir".into(),
        dir_b.path().to_string_lossy().into_owned(),
    ])
    .unwrap();
    assert_eq!(std::env::current_dir().unwrap(), cwd_before);
    assert_eq!(paths_b.data_dir(), dir_b.path());
    assert_ne!(paths_a.session_file(), paths_b.session_file());
}

#[tokio::test]
async fn concurrent_engines_isolate_sessions_settings_caches_and_stores_without_touching_cwd() {
    let cwd_before = std::env::current_dir().unwrap();
    let dir_a = TempDir::new("alolite-conc-a");
    let dir_b = TempDir::new("alolite-conc-b");

    let paths_a = AppPaths::new(dir_a.path());
    let paths_b = AppPaths::new(dir_b.path());

    let run_isolated = |paths: AppPaths,
                        uin: &'static str,
                        name: &'static str,
                        keyword: &'static str| async move {
        let mut session = Session::new(paths.clone(), false, false).unwrap();
        session.load_or_init_device_identity(paths.device_file());
        session.zpw_sek = Some(format!("sek-{uin}"));
        session.session_key = Some(format!("key-{uin}"));
        session.login = Some(LoginInfo {
            uin: uin.into(),
            display_name: name.into(),
            zpw_enk: String::new(),
            zpw_sek: String::new(),
            send2me_id: String::new(),
            avatar: String::new(),
        });
        let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
        session
            .save_to_file_with_keyring(paths.session_file(), &key_store)
            .unwrap();

        let settings = AppSettings {
            multi_profile_name: format!("profile-{uin}"),
            ..Default::default()
        };
        settings.save(paths.settings_file());

        save_autoreply_rules(
            paths.autoreply_file(),
            &[AutoReplyRule {
                id: format!("rule-{uin}"),
                keyword: keyword.into(),
                match_mode: "contains".into(),
                reply_text: format!("reply-{uin}"),
                enabled: true,
                scope: "all".into(),
            }],
        )
        .unwrap();

        export_custom_stickers_template(paths.custom_stickers_file()).unwrap();
        let custom_packs = load_custom_sticker_packs(paths.custom_stickers_file());
        assert_eq!(custom_packs.len(), 1);
        assert!(builtin_pack_stickers(custom_packs[0].cate_id, &custom_packs).is_some());

        let engine = CoreEngine::builder(session)
            .paths(paths.clone())
            .key_store(key_store.clone())
            .sink(Arc::new(NoopSink))
            .call_audio_mode(alolite_core::CallAudioMode::Null)
            .build();
        assert_eq!(engine.paths(), &paths);
        assert_eq!(engine.autoreply_rules().len(), 1);
        assert_eq!(engine.autoreply_rules()[0].keyword, keyword);

        let thread = Thread {
            id: format!("thread-{uin}"),
            name: name.into(),
            is_group: false,
            messages: vec![ChatMessage {
                id: format!("msg-{uin}-1"),
                sender: name.into(),
                text: format!("hello from {uin}"),
                ts: 1_700_000_001_000,
                is_outgoing: false,
                ..Default::default()
            }],
            ..Default::default()
        };
        engine.persist_threads(vec![thread.clone()]).await;

        save_threads_cache_with_keyring(&paths, uin, &[thread], &key_store);
        let cached = load_threads_cache_with_keyring(&paths, uin, &key_store);
        assert_eq!(cached.len(), 1);
        assert_eq!(cached[0].id, format!("thread-{uin}"));

        save_current_account_snapshot(&paths, uin).unwrap();
        let accounts = list_saved_accounts(&paths, uin);
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].uin, uin);
        assert!(accounts[0].is_current);

        let snap = engine.bootstrap_snapshot().await;
        assert_eq!(snap.uin, uin);
        assert_eq!(snap.settings.multi_profile_name, format!("profile-{uin}"));
        assert!(snap
            .active_db_path
            .starts_with(paths.data_dir().to_str().unwrap()));

        let stored_msgs = engine
            .get_messages(&format!("thread-{uin}"), 10)
            .await
            .unwrap();
        assert_eq!(stored_msgs.len(), 1);
        assert_eq!(stored_msgs[0].text, format!("hello from {uin}"));
        drop(engine);

        assert!(paths.account_history_db(uin).exists());
        switch_to_account(&paths, uin, uin).unwrap();
        assert!(paths.session_file().exists());
        assert!(!paths.legacy_history_db().exists());
        assert!(!paths.threads_cache_file().exists());
        assert!(paths.account_history_db(uin).exists());
        assert!(paths.account_threads_cache_file(uin).exists());
        delete_saved_account(&paths, uin).unwrap();
        assert!(list_saved_accounts(&paths, uin).is_empty());
        assert!(!paths.account_history_db(uin).exists());
        assert!(!paths.session_file().exists());

        let loaded_settings = AppSettings::load(paths.settings_file());
        assert_eq!(loaded_settings.multi_profile_name, format!("profile-{uin}"));
        let loaded_rules = load_autoreply_rules(paths.autoreply_file());
        assert_eq!(loaded_rules.len(), 1);
        assert_eq!(loaded_rules[0].keyword, keyword);
    };

    tokio::join!(
        run_isolated(paths_a.clone(), "10001", "Alice", "kw-alpha"),
        run_isolated(paths_b.clone(), "20002", "Bob", "kw-beta"),
    );

    assert_eq!(std::env::current_dir().unwrap(), cwd_before);
    assert!(!paths_a.session_file().exists());
    assert!(!paths_b.session_file().exists());
    assert!(paths_a.settings_file().exists());
    assert!(paths_b.settings_file().exists());
    assert!(!paths_a.legacy_history_db().exists());
    assert!(!paths_b.legacy_history_db().exists());
    assert!(!paths_a.account_history_db("20002").exists());
    assert!(!paths_b.account_history_db("10001").exists());
}
