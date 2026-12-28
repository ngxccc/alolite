use anyhow::Result;
use rusqlite::Connection;

use alolite_common::data_dir::AppPaths;
use alolite_common::keyring_store::MasterKeyStore;

use super::*;
use crate::migrations::CURRENT_SCHEMA_VERSION;
use crate::models::MessageStore;
use crate::models::StoredThread;
use alolite_common::keyring_store::{InMemoryKeyringBackend, KeyringError, MasterKeyBackend};
use std::sync::{Arc, Barrier};
use zeroize::Zeroizing;

#[test]
fn encrypted_db_lacks_plaintext_header_when_created() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("encrypted_header.db");
    let store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));

    let mut ms = MessageStore::open_with_keyring(&db_path, &store).unwrap();
    ms.upsert_thread(&StoredThread {
        thread_id: "t1".into(),
        name: "Secret Chat".into(),
        is_group: false,
        last_ts: 1000,
    })
    .unwrap();
    drop(ms);

    let raw = std::fs::read(&db_path).unwrap();
    assert!(!raw.starts_with(b"SQLite format 3"));
}

#[test]
fn encrypted_db_rejects_plaintext_or_wrong_key_when_reopened() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("encrypted_reject.db");
    let store_a = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
    {
        let mut ms = MessageStore::open_with_keyring(&db_path, &store_a).unwrap();
        ms.upsert_thread(&StoredThread {
            thread_id: "t1".into(),
            name: "Secret Chat".into(),
            is_group: false,
            last_ts: 1000,
        })
        .unwrap();
    }

    let raw_conn = Connection::open(&db_path).unwrap();
    assert!(raw_conn
        .query_row("SELECT count(*) FROM sqlite_master", [], |r| r
            .get::<_, i64>(0))
        .is_err());

    let store_b = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
    assert!(MessageStore::open_with_keyring(&db_path, &store_b).is_err());
}

#[test]
fn encrypted_db_roundtrips_with_same_keyring_when_reopened() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("encrypted_roundtrip.db");
    let store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
    {
        let mut ms = MessageStore::open_with_keyring(&db_path, &store).unwrap();
        ms.upsert_thread(&StoredThread {
            thread_id: "t1".into(),
            name: "Secret Chat".into(),
            is_group: false,
            last_ts: 1000,
        })
        .unwrap();
    }

    let reopened = MessageStore::open_with_keyring(&db_path, &store).unwrap();
    let threads = reopened.all_threads().unwrap();
    assert_eq!(threads.len(), 1);
    assert_eq!(threads[0].name, "Secret Chat");
}

#[test]
fn plaintext_db_migrates_to_sqlcipher_when_opened_with_keyring() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("legacy_history.db");

    {
        let mut plain = MessageStore::open_unencrypted_rw_for_test(&db_path).unwrap();
        plain
            .upsert_thread(&StoredThread {
                thread_id: "t_legacy".into(),
                name: "Legacy Thread".into(),
                is_group: false,
                last_ts: 2000,
            })
            .unwrap();
    }
    assert!(std::fs::read(&db_path)
        .unwrap()
        .starts_with(b"SQLite format 3"));

    let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
    let migrated = MessageStore::open_with_keyring(&db_path, &key_store).unwrap();
    assert!(!std::fs::read(&db_path)
        .unwrap()
        .starts_with(b"SQLite format 3"));

    let threads = migrated.all_threads().unwrap();
    assert_eq!(threads.len(), 1);
    assert_eq!(threads[0].name, "Legacy Thread");
}

#[test]
fn migrate_all_history_dbs_encrypts_legacy_and_account_dbs_when_plaintext() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    std::fs::create_dir_all(paths.accounts_dir()).unwrap();

    let targets = [
        paths.legacy_history_db(),
        paths.account_history_db("111"),
        paths.account_history_db("222"),
    ];
    for (idx, p) in targets.iter().enumerate() {
        let mut plain = MessageStore::open_unencrypted_rw_for_test(p).unwrap();
        plain
            .upsert_thread(&StoredThread {
                thread_id: format!("t_{idx}"),
                name: format!("Thread {idx}"),
                is_group: false,
                last_ts: 1000 + idx as i64,
            })
            .unwrap();
        assert!(std::fs::read(p).unwrap().starts_with(b"SQLite format 3"));
    }

    let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
    let count = MessageStore::migrate_all_history_dbs_with_keyring(&paths, &key_store).unwrap();
    assert_eq!(count, 3);
    assert_eq!(
        MessageStore::migrate_all_history_dbs_with_keyring(&paths, &key_store).unwrap(),
        0
    );

    for (idx, p) in targets.iter().enumerate() {
        assert!(!std::fs::read(p).unwrap().starts_with(b"SQLite format 3"));
        let store = MessageStore::open_with_keyring(p, &key_store).unwrap();
        let threads = store.all_threads().unwrap();
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0].name, format!("Thread {idx}"));
    }
}

#[test]
fn open_with_keyring_fails_cleanly_without_creating_files_when_keyring_unavailable() {
    struct FailingBackend;
    impl MasterKeyBackend for FailingBackend {
        fn get_password(
            &self,
            _: &str,
            _: &str,
        ) -> Result<Option<Zeroizing<String>>, KeyringError> {
            Err(KeyringError::Unavailable("offline".into()))
        }
        fn set_password(&self, _: &str, _: &str, _: &str) -> Result<(), KeyringError> {
            Err(KeyringError::Unavailable("offline".into()))
        }
        fn delete_password(&self, _: &str, _: &str) -> Result<(), KeyringError> {
            Err(KeyringError::Unavailable("offline".into()))
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("failing_keyring.db");
    let failing_store = MasterKeyStore::with_backend(Arc::new(FailingBackend));

    assert!(MessageStore::open_with_keyring(&db_path, &failing_store).is_err());
    assert!(!db_path.exists());
}

#[test]
fn open_unencrypted_is_strictly_read_only_and_never_mutates_backup() {
    let dir = tempfile::tempdir().unwrap();
    let backup_path = dir.path().join("backup.db");
    {
        let conn = Connection::open(&backup_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE threads (thread_id TEXT PRIMARY KEY, name TEXT, is_group INTEGER, last_ts INTEGER);
             INSERT INTO threads VALUES ('t_ro', 'Backup', 0, 123);",
        )
        .unwrap();
    }
    let bytes_before = std::fs::read(&backup_path).unwrap();

    let store = MessageStore::open_unencrypted(&backup_path).unwrap();
    let write_res = store
        .conn
        .execute("INSERT INTO threads VALUES ('t2', 'Mutate', 0, 456)", []);
    assert!(write_res.is_err());
    drop(store);

    let bytes_after = std::fs::read(&backup_path).unwrap();
    assert_eq!(bytes_before, bytes_after);
}

#[cfg(unix)]
#[test]
fn encrypted_db_enforces_0600_permissions_on_create_and_migration() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));

    let fresh_path = dir.path().join("fresh.db");
    let _fresh = MessageStore::open_with_keyring(&fresh_path, &key_store).unwrap();
    let fresh_mode = std::fs::metadata(&fresh_path).unwrap().permissions().mode() & 0o777;
    assert_eq!(fresh_mode, 0o600);

    let legacy_path = dir.path().join("legacy_perm.db");
    {
        let _plain = MessageStore::open_unencrypted_rw_for_test(&legacy_path).unwrap();
    }
    std::fs::set_permissions(&legacy_path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let _migrated = MessageStore::open_with_keyring(&legacy_path, &key_store).unwrap();
    let migrated_mode = std::fs::metadata(&legacy_path)
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(migrated_mode, 0o600);
}

#[test]
fn concurrent_plaintext_migration_succeeds_without_leaking_tmp_files() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("concurrent_migrate.db");
    {
        let mut plain = MessageStore::open_unencrypted_rw_for_test(&db_path).unwrap();
        plain
            .upsert_thread(&StoredThread {
                thread_id: "t_conc".into(),
                name: "Concurrent".into(),
                is_group: false,
                last_ts: 42,
            })
            .unwrap();
    }

    let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
    let barrier = Arc::new(Barrier::new(6));
    let handles: Vec<_> = (0..6)
        .map(|_| {
            let p = db_path.clone();
            let ks = key_store.clone();
            let b = Arc::clone(&barrier);
            std::thread::spawn(move || {
                b.wait();
                let ms = MessageStore::open_with_keyring(&p, &ks).unwrap();
                ms.all_threads().unwrap()
            })
        })
        .collect();

    for h in handles {
        let threads = h.join().unwrap();
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0].name, "Concurrent");
    }

    let leftover_tmps: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(leftover_tmps.is_empty());
}

#[test]
fn bulk_migration_continues_past_failing_db_and_migrates_remaining_accounts() {
    let dir = tempfile::tempdir().unwrap();
    let bad_future = dir.path().join("100_history.db");
    {
        let conn = Connection::open(&bad_future).unwrap();
        conn.execute_batch(&format!(
            "CREATE TABLE messages (msg_id TEXT PRIMARY KEY); PRAGMA user_version = {};",
            CURRENT_SCHEMA_VERSION + 9
        ))
        .unwrap();
    }
    let good_db = dir.path().join("200_history.db");
    {
        let mut plain = MessageStore::open_unencrypted_rw_for_test(&good_db).unwrap();
        plain
            .upsert_thread(&StoredThread {
                thread_id: "t_good".into(),
                name: "Good".into(),
                is_group: false,
                last_ts: 99,
            })
            .unwrap();
    }

    let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
    let count = MessageStore::migrate_history_db_paths_with_keyring(
        &[bad_future.clone(), good_db.clone()],
        &key_store,
    )
    .unwrap();
    assert_eq!(count, 1);
    assert!(std::fs::read(&bad_future)
        .unwrap()
        .starts_with(b"SQLite format 3"));
    assert!(!std::fs::read(&good_db)
        .unwrap()
        .starts_with(b"SQLite format 3"));
}

#[test]
fn with_immediate_tx_rolls_back_on_error_and_preserves_primary_error() {
    let mut store = MessageStore::open_in_memory().unwrap();
    let err = store
        .with_immediate_tx(|s| -> Result<()> {
            s.upsert_thread(&StoredThread {
                thread_id: "t_rollback".into(),
                name: "Should Rollback".into(),
                is_group: false,
                last_ts: 100,
            })?;
            anyhow::bail!("primary write failure")
        })
        .unwrap_err();
    assert!(err.to_string().contains("primary write failure"));
    assert!(store.is_autocommit());
    assert!(store.all_threads().unwrap().is_empty());
}

#[test]
fn with_immediate_tx_rolls_back_on_panic_and_rejects_nested_tx() {
    let mut store = MessageStore::open_in_memory().unwrap();
    let nested_err = store
        .with_immediate_tx(|s| s.with_immediate_tx(|_| Ok(())))
        .unwrap_err();
    assert!(nested_err.to_string().contains("nested"));
    assert!(store.is_autocommit());

    let panic_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        store.with_immediate_tx(|s| -> Result<()> {
            s.upsert_thread(&StoredThread {
                thread_id: "t_panic".into(),
                name: "Should Rollback On Panic".into(),
                is_group: false,
                last_ts: 200,
            })?;
            #[allow(clippy::panic, reason = "explicit panic-rollback test")]
            {
                panic!("simulated panic inside tx");
            }
        })
    }));
    assert!(panic_res.is_err());
    assert!(store.is_autocommit());
    assert!(store.all_threads().unwrap().is_empty());
}

#[test]
fn open_readonly_snapshot_opens_wal_mode_db_without_sidecars() {
    let dir = tempfile::tempdir().unwrap();
    let src_path = dir.path().join("wal_source.db");
    {
        let conn = Connection::open(&src_path).unwrap();
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE items (id TEXT PRIMARY KEY, val TEXT);
             INSERT INTO items VALUES ('k1', 'v1');
             PRAGMA wal_checkpoint(TRUNCATE);",
        )
        .unwrap();
    }
    let raw_bytes = std::fs::read(&src_path).unwrap();
    let tmp = PrivateTempFile::from_bytes("wal_snap", &raw_bytes).unwrap();
    let tmp_path = tmp.path().to_path_buf();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&tmp_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    {
        let conn = open_readonly_snapshot(tmp.path()).unwrap();
        let val: String = conn
            .query_row("SELECT val FROM items WHERE id = 'k1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(val, "v1");
        assert!(conn
            .execute("INSERT INTO items VALUES ('k2', 'v2')", [])
            .is_err());
    }
    drop(tmp);
    assert!(!tmp_path.exists());
}
