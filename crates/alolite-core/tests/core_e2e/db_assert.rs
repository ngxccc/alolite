use alolite_common::keyring_store::MasterKeyStore;
use alolite_storage::{MessageStore, StoredMessage};

fn open_store(db_path: &str) -> MessageStore {
    MessageStore::open_with_keyring(db_path, &MasterKeyStore::default())
        .expect("open SQLCipher store for assertion")
}

pub fn assert_thread_count(db_path: &str, expected: usize) {
    let store = open_store(db_path);
    let threads = store.all_threads().expect("query threads");
    assert_eq!(
        threads.len(),
        expected,
        "expected {expected} threads in SQLCipher, found {}",
        threads.len()
    );
}

pub fn assert_message_exists(db_path: &str, msg_id: &str) -> StoredMessage {
    let store = open_store(db_path);
    store
        .get_message_by_id(msg_id)
        .expect("query message by id")
        .unwrap_or_else(|| panic!("expected message {msg_id} to exist in SQLCipher"))
}

pub fn assert_message_missing(db_path: &str, msg_id: &str) {
    let store = open_store(db_path);
    let found = store
        .get_message_by_id(msg_id)
        .expect("query message by id");
    assert!(
        found.is_none(),
        "expected message {msg_id} to be deleted from SQLCipher, but found {found:?}"
    );
}

pub fn assert_message_recalled(db_path: &str, msg_id: &str) {
    let msg = assert_message_exists(db_path, msg_id);
    assert!(
        msg.is_recalled,
        "expected message {msg_id} to have is_recalled=true in SQLCipher"
    );
}
