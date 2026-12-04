use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, LazyLock, Mutex};

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

pub const KEYRING_SERVICE: &str = "alolite";
pub const MASTER_KEY_ACCOUNT: &str = "local-master-key";
const MASTER_KEY_LEN: usize = 32;
const GCM_NONCE_LEN: usize = 12;
const ENCRYPTED_BLOB_VERSION: u8 = 1;

static OS_KEYRING_INIT_LOCK: LazyLock<Arc<Mutex<()>>> = LazyLock::new(|| Arc::new(Mutex::new(())));

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyringError {
    Unavailable(String),
    MissingMasterKey,
    InvalidKeyMaterial(String),
    UnsupportedBlobVersion(u8),
    Crypto(String),
}

impl fmt::Display for KeyringError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(msg) => write!(f, "OS Keyring không khả dụng: {msg}"),
            Self::MissingMasterKey => write!(f, "Không tìm thấy master key trong OS Keyring"),
            Self::InvalidKeyMaterial(msg) => write!(f, "Khóa keyring không hợp lệ: {msg}"),
            Self::UnsupportedBlobVersion(v) => {
                write!(f, "Phiên bản dữ liệu mã hóa không được hỗ trợ: v{v}")
            }
            Self::Crypto(msg) => write!(f, "Lỗi mã hóa cục bộ: {msg}"),
        }
    }
}

impl std::error::Error for KeyringError {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncryptedBlob {
    pub v: u8,
    pub nonce_b64: String,
    pub ciphertext_b64: String,
}

pub trait MasterKeyBackend: Send + Sync {
    fn get_password(
        &self,
        service: &str,
        account: &str,
    ) -> Result<Option<Zeroizing<String>>, KeyringError>;
    fn set_password(&self, service: &str, account: &str, secret: &str) -> Result<(), KeyringError>;
    fn delete_password(&self, service: &str, account: &str) -> Result<(), KeyringError>;
}

#[derive(Debug, Default)]
pub struct OsKeyringBackend;

// Run blocking D-Bus/Secret-Service calls off Tokio worker threads to prevent nested runtime panics.
fn run_os_keyring_op<T, F>(service: &str, account: &str, op: F) -> Result<T, KeyringError>
where
    T: Send + 'static,
    F: FnOnce(String, String) -> Result<T, KeyringError> + Send + 'static,
{
    let service = service.to_owned();
    let account = account.to_owned();
    std::thread::Builder::new()
        .name("alolite-keyring".to_string())
        .spawn(move || op(service, account))
        .map_err(|e| KeyringError::Unavailable(format!("không thể tạo thread keyring: {e}")))?
        .join()
        .map_err(|_err| KeyringError::Unavailable("thread OS Keyring gặp lỗi bất ngờ".into()))?
}

impl MasterKeyBackend for OsKeyringBackend {
    fn get_password(
        &self,
        service: &str,
        account: &str,
    ) -> Result<Option<Zeroizing<String>>, KeyringError> {
        run_os_keyring_op(service, account, |svc, acc| {
            let entry = keyring::Entry::new(&svc, &acc)
                .map_err(|e| KeyringError::Unavailable(e.to_string()))?;
            match entry.get_password() {
                Ok(secret) => Ok(Some(Zeroizing::new(secret))),
                Err(keyring::Error::NoEntry) => Ok(None),
                Err(e) => Err(KeyringError::Unavailable(e.to_string())),
            }
        })
    }

    fn set_password(&self, service: &str, account: &str, secret: &str) -> Result<(), KeyringError> {
        let secret = Zeroizing::new(secret.to_owned());
        run_os_keyring_op(service, account, move |svc, acc| {
            let entry = keyring::Entry::new(&svc, &acc)
                .map_err(|e| KeyringError::Unavailable(e.to_string()))?;
            entry
                .set_password(secret.as_str())
                .map_err(|e| KeyringError::Unavailable(e.to_string()))
        })
    }

    fn delete_password(&self, service: &str, account: &str) -> Result<(), KeyringError> {
        run_os_keyring_op(service, account, |svc, acc| {
            let entry = keyring::Entry::new(&svc, &acc)
                .map_err(|e| KeyringError::Unavailable(e.to_string()))?;
            match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(e) => Err(KeyringError::Unavailable(e.to_string())),
            }
        })
    }
}

#[derive(Debug, Default)]
pub struct InMemoryKeyringBackend {
    entries: Mutex<HashMap<(String, String), Zeroizing<String>>>,
}

impl MasterKeyBackend for InMemoryKeyringBackend {
    fn get_password(
        &self,
        service: &str,
        account: &str,
    ) -> Result<Option<Zeroizing<String>>, KeyringError> {
        let guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard
            .get(&(service.to_string(), account.to_string()))
            .cloned())
    }

    fn set_password(&self, service: &str, account: &str, secret: &str) -> Result<(), KeyringError> {
        let mut guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        guard.insert(
            (service.to_string(), account.to_string()),
            Zeroizing::new(secret.to_string()),
        );
        Ok(())
    }

    fn delete_password(&self, service: &str, account: &str) -> Result<(), KeyringError> {
        let mut guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        guard.remove(&(service.to_string(), account.to_string()));
        Ok(())
    }
}

// Shared in-memory fallback only for unit tests calling `Session::save_to_file`/`load_from_file`
// across `spawn_blocking` without a live D-Bus SecretService; isolated tests should use `with_backend`.
#[cfg(test)]
static TEST_KEYRING: LazyLock<Arc<InMemoryKeyringBackend>> =
    LazyLock::new(|| Arc::new(InMemoryKeyringBackend::default()));

#[cfg(test)]
static TEST_KEYRING_INIT_LOCK: LazyLock<Arc<Mutex<()>>> =
    LazyLock::new(|| Arc::new(Mutex::new(())));

#[derive(Clone)]
pub struct MasterKeyStore {
    backend: Arc<dyn MasterKeyBackend>,
    init_lock: Arc<Mutex<()>>,
    service: String,
    account: String,
}

impl Default for MasterKeyStore {
    fn default() -> Self {
        #[cfg(test)]
        {
            Self {
                backend: Arc::clone(&TEST_KEYRING) as Arc<dyn MasterKeyBackend>,
                init_lock: Arc::clone(&TEST_KEYRING_INIT_LOCK),
                service: KEYRING_SERVICE.to_string(),
                account: MASTER_KEY_ACCOUNT.to_string(),
            }
        }
        #[cfg(not(test))]
        {
            Self::os_default()
        }
    }
}

impl MasterKeyStore {
    pub fn os_default() -> Self {
        Self {
            backend: Arc::new(OsKeyringBackend),
            init_lock: Arc::clone(&OS_KEYRING_INIT_LOCK),
            service: KEYRING_SERVICE.to_string(),
            account: MASTER_KEY_ACCOUNT.to_string(),
        }
    }

    pub fn with_backend(backend: Arc<dyn MasterKeyBackend>) -> Self {
        Self {
            backend,
            init_lock: Arc::new(Mutex::new(())),
            service: KEYRING_SERVICE.to_string(),
            account: MASTER_KEY_ACCOUNT.to_string(),
        }
    }

    pub fn get_or_create_master_key(
        &self,
    ) -> Result<Zeroizing<[u8; MASTER_KEY_LEN]>, KeyringError> {
        if let Some(encoded) = self.backend.get_password(&self.service, &self.account)? {
            return decode_master_key(encoded.as_str());
        }

        // Serialize check-then-act creation so concurrent callers never overwrite each other's key.
        let _guard = self.init_lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(encoded) = self.backend.get_password(&self.service, &self.account)? {
            return decode_master_key(encoded.as_str());
        }

        let mut key = Zeroizing::new([0u8; MASTER_KEY_LEN]);
        getrandom::fill(&mut *key)
            .map_err(|_err| KeyringError::Crypto("không thể sinh khóa ngẫu nhiên CSPRNG".into()))?;
        let encoded = Zeroizing::new(B64.encode(*key));
        self.backend
            .set_password(&self.service, &self.account, &encoded)?;
        Ok(key)
    }

    pub fn delete_master_key(&self) -> Result<(), KeyringError> {
        let _guard = self.init_lock.lock().unwrap_or_else(|e| e.into_inner());
        self.backend.delete_password(&self.service, &self.account)
    }

    pub fn seal_bytes(&self, plaintext: &[u8]) -> Result<EncryptedBlob, KeyringError> {
        let key = self.get_or_create_master_key()?;
        let cipher = Aes256Gcm::new_from_slice(&*key).map_err(|_err| {
            KeyringError::Crypto("không thể khởi tạo bộ mã hóa AES-256-GCM".into())
        })?;

        let mut nonce_bytes = [0u8; GCM_NONCE_LEN];
        getrandom::fill(&mut nonce_bytes).map_err(|_err| {
            KeyringError::Crypto("không thể sinh nonce ngẫu nhiên CSPRNG".into())
        })?;
        let nonce = (&nonce_bytes).into();

        let mut ciphertext = cipher
            .encrypt(nonce, plaintext)
            .map_err(|_err| KeyringError::Crypto("mã hóa AES-256-GCM thất bại".into()))?;
        let blob = EncryptedBlob {
            v: ENCRYPTED_BLOB_VERSION,
            nonce_b64: B64.encode(nonce_bytes),
            ciphertext_b64: B64.encode(&ciphertext),
        };
        ciphertext.zeroize();
        nonce_bytes.zeroize();
        Ok(blob)
    }

    pub fn open_bytes(&self, blob: &EncryptedBlob) -> Result<Zeroizing<Vec<u8>>, KeyringError> {
        if blob.v != ENCRYPTED_BLOB_VERSION {
            return Err(KeyringError::UnsupportedBlobVersion(blob.v));
        }
        let encoded = self
            .backend
            .get_password(&self.service, &self.account)?
            .ok_or(KeyringError::MissingMasterKey)?;
        let key = decode_master_key(encoded.as_str())?;
        let cipher = Aes256Gcm::new_from_slice(&*key).map_err(|_err| {
            KeyringError::Crypto("không thể khởi tạo bộ giải mã AES-256-GCM".into())
        })?;

        let nonce_raw = B64
            .decode(blob.nonce_b64.trim())
            .map_err(|_err| KeyringError::Crypto("dữ liệu nonce base64 không hợp lệ".into()))?;
        let nonce: &Nonce<_> = nonce_raw
            .as_slice()
            .try_into()
            .map_err(|_err| KeyringError::Crypto("độ dài nonce AES-GCM không hợp lệ".into()))?;
        let ciphertext = B64
            .decode(blob.ciphertext_b64.trim())
            .map_err(|_err| KeyringError::Crypto("dữ liệu mã hóa base64 không hợp lệ".into()))?;

        let plaintext = cipher
            .decrypt(nonce, ciphertext.as_slice())
            .map_err(|_err| {
                KeyringError::Crypto("không thể giải mã dữ liệu phiên từ OS Keyring".into())
            })?;
        Ok(Zeroizing::new(plaintext))
    }
}

fn decode_master_key(encoded: &str) -> Result<Zeroizing<[u8; MASTER_KEY_LEN]>, KeyringError> {
    let mut decoded = B64.decode(encoded.trim()).map_err(|_err| {
        KeyringError::InvalidKeyMaterial("không thể giải mã base64 master key".into())
    })?;
    if decoded.len() != MASTER_KEY_LEN {
        let got = decoded.len();
        decoded.zeroize();
        return Err(KeyringError::InvalidKeyMaterial(format!(
            "độ dài khóa phải là {MASTER_KEY_LEN} byte, nhận được {got} byte"
        )));
    }
    let mut key = Zeroizing::new([0u8; MASTER_KEY_LEN]);
    key.copy_from_slice(&decoded);
    decoded.zeroize();
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FailingKeyringBackend;

    impl MasterKeyBackend for FailingKeyringBackend {
        fn get_password(
            &self,
            _: &str,
            _: &str,
        ) -> Result<Option<Zeroizing<String>>, KeyringError> {
            Err(KeyringError::Unavailable(
                "D-Bus secret service offline".into(),
            ))
        }

        fn set_password(&self, _: &str, _: &str, _: &str) -> Result<(), KeyringError> {
            Err(KeyringError::Unavailable(
                "D-Bus secret service offline".into(),
            ))
        }

        fn delete_password(&self, _: &str, _: &str) -> Result<(), KeyringError> {
            Err(KeyringError::Unavailable(
                "D-Bus secret service offline".into(),
            ))
        }
    }

    #[test]
    fn master_key_roundtrips_through_in_memory_keyring_when_stored() {
        let store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
        let first = store.get_or_create_master_key().unwrap();
        let second = store.get_or_create_master_key().unwrap();
        assert_eq!(*first, *second);

        store.delete_master_key().unwrap();
        let third = store.get_or_create_master_key().unwrap();
        assert_ne!(*first, *third);
    }

    #[test]
    fn get_or_create_master_key_returns_same_key_under_concurrent_init() {
        let store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
        let barrier = Arc::new(std::sync::Barrier::new(8));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let s = store.clone();
                let b = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    b.wait();
                    *s.get_or_create_master_key().unwrap()
                })
            })
            .collect();

        let keys: Vec<[u8; MASTER_KEY_LEN]> =
            handles.into_iter().map(|h| h.join().unwrap()).collect();
        for key in &keys[1..] {
            assert_eq!(*key, keys[0]);
        }
    }

    #[test]
    fn seal_and_open_roundtrip_when_using_fresh_nonces() {
        let store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
        let a = store.seal_bytes(b"zpw_sek_secret").unwrap();
        let b = store.seal_bytes(b"zpw_sek_secret").unwrap();
        assert_ne!(a.nonce_b64, b.nonce_b64);
        assert_ne!(a.ciphertext_b64, b.ciphertext_b64);

        let opened = store.open_bytes(&a).unwrap();
        assert_eq!(&*opened, b"zpw_sek_secret");
    }

    #[test]
    fn master_key_store_returns_unavailable_error_when_backend_fails() {
        let store = MasterKeyStore::with_backend(Arc::new(FailingKeyringBackend));
        let err = store.get_or_create_master_key().unwrap_err();
        assert!(matches!(err, KeyringError::Unavailable(_)));
    }

    #[test]
    fn open_bytes_returns_missing_master_key_when_entry_absent() {
        let store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
        let blob = EncryptedBlob {
            v: ENCRYPTED_BLOB_VERSION,
            nonce_b64: "ERERERERERERERER".into(),
            ciphertext_b64: "yRdcTB6p63hX/QwHQks9YPDjFbeCH0gCB3LF".into(),
        };
        assert_eq!(store.open_bytes(&blob), Err(KeyringError::MissingMasterKey));
    }

    #[test]
    fn open_bytes_rejects_payload_when_version_is_unsupported() {
        let store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
        let mut blob = store.seal_bytes(b"secret").unwrap();
        blob.v = 99;
        assert_eq!(
            store.open_bytes(&blob),
            Err(KeyringError::UnsupportedBlobVersion(99))
        );
    }

    #[test]
    fn open_bytes_rejects_payload_when_ciphertext_is_tampered() {
        let store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
        let mut blob = store.seal_bytes(b"secret").unwrap();
        blob.ciphertext_b64 = B64.encode(b"tampered-ciphertext");
        assert!(matches!(
            store.open_bytes(&blob),
            Err(KeyringError::Crypto(_))
        ));
    }

    #[test]
    fn open_bytes_decrypts_hardcoded_known_answer_vector_when_key_is_present() {
        // Hardcoded AES-256-GCM vector for key = [0x42; 32], nonce = [0x11; 12], pt = b"zpw_sek_kat".
        const KAT_NONCE_B64: &str = "ERERERERERERERER";
        const KAT_CIPHERTEXT_B64: &str = "yRdcTB6p63hX/QwHQks9YPDjFbeCH0gCB3LF";

        let backend = Arc::new(InMemoryKeyringBackend::default());
        let fixed_key = [0x42u8; MASTER_KEY_LEN];
        backend
            .set_password(KEYRING_SERVICE, MASTER_KEY_ACCOUNT, &B64.encode(fixed_key))
            .unwrap();
        let store = MasterKeyStore::with_backend(backend);

        let blob = EncryptedBlob {
            v: ENCRYPTED_BLOB_VERSION,
            nonce_b64: KAT_NONCE_B64.into(),
            ciphertext_b64: KAT_CIPHERTEXT_B64.into(),
        };
        let plain = store.open_bytes(&blob).unwrap();
        assert_eq!(&*plain, b"zpw_sek_kat");
    }
}
