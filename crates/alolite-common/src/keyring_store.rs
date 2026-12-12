use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, LazyLock, Mutex};

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use hmac::{Hmac, KeyInit as HmacKeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use zeroize::{Zeroize, Zeroizing};

pub const KEYRING_SERVICE: &str = "alolite";
pub const MASTER_KEY_ACCOUNT: &str = "local-master-key";
const MASTER_KEY_LEN: usize = 32;
const GCM_NONCE_LEN: usize = 12;
const ENCRYPTED_BLOB_VERSION: u8 = 1;
const SQLCIPHER_HKDF_INFO: &[u8] = b"alolite/sqlcipher-history-db/v1";

type HmacSha256 = Hmac<Sha256>;
type MasterKeyCache = Arc<Mutex<Option<Zeroizing<[u8; MASTER_KEY_LEN]>>>>;

static OS_KEYRING_INIT_LOCK: LazyLock<Arc<Mutex<()>>> = LazyLock::new(|| Arc::new(Mutex::new(())));
// Cache the loaded OS Keyring master key in zeroized memory so hot-path DB opens avoid
// spawning an OS thread and performing Secret-Service/Keychain IPC on every operation.
static OS_KEYRING_CACHE: LazyLock<MasterKeyCache> = LazyLock::new(|| Arc::new(Mutex::new(None)));

/// Validated, zeroized 64-character lowercase hex key for SQLCipher `PRAGMA key`.
#[derive(Clone)]
pub struct SqlCipherKey(Zeroizing<String>);

impl SqlCipherKey {
    #[must_use]
    pub fn from_raw_key(raw: &[u8; MASTER_KEY_LEN]) -> Self {
        let hex = crate::hex_lower(raw);
        debug_assert_eq!(hex.len(), MASTER_KEY_LEN * 2);
        Self(Zeroizing::new(hex))
    }

    pub fn from_hex(hex: impl Into<String>) -> Result<Self, KeyringError> {
        let hex = Zeroizing::new(hex.into());
        if hex.len() != MASTER_KEY_LEN * 2 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(KeyringError::InvalidKeyMaterial(
                "SQLCipher key must be 64 ASCII hex characters".into(),
            ));
        }
        Ok(Self(Zeroizing::new(hex.to_ascii_lowercase())))
    }

    #[must_use]
    pub fn as_hex(&self) -> &str {
        self.0.as_str()
    }

    #[must_use]
    pub fn pragma_key_sql(&self) -> Zeroizing<String> {
        Zeroizing::new(format!("PRAGMA key = \"x\'{}\'\";", self.0.as_str()))
    }

    #[must_use]
    pub fn attach_encrypted_sql(&self, escaped_path: &str) -> Zeroizing<String> {
        Zeroizing::new(format!(
            "ATTACH DATABASE \'{escaped_path}\' AS encrypted KEY \"x\'{}\'\";",
            self.0.as_str()
        ))
    }
}

impl fmt::Debug for SqlCipherKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SqlCipherKey(\"[REDACTED]\")")
    }
}

/// RFC 5869 HKDF-SHA256 deriving a 32-byte (single-block) key.
fn hkdf_sha256_derive_32(
    salt: &[u8],
    ikm: &[u8],
    info: &[u8],
) -> Result<Zeroizing<[u8; 32]>, KeyringError> {
    let zero_salt = [0u8; 32];
    let effective_salt = if salt.is_empty() {
        &zero_salt[..]
    } else {
        salt
    };
    let mut extract = <HmacSha256 as HmacKeyInit>::new_from_slice(effective_salt)
        .map_err(|_err| KeyringError::Crypto("HMAC-SHA256 extract init failed".into()))?;
    extract.update(ikm);
    let mut prk = Zeroizing::new([0u8; 32]);
    prk.copy_from_slice(&extract.finalize().into_bytes());

    let mut expand = <HmacSha256 as HmacKeyInit>::new_from_slice(&*prk)
        .map_err(|_err| KeyringError::Crypto("HMAC-SHA256 expand init failed".into()))?;
    expand.update(info);
    expand.update(&[0x01]);
    let mut okm = Zeroizing::new([0u8; 32]);
    okm.copy_from_slice(&expand.finalize().into_bytes());
    prk.zeroize();
    Ok(okm)
}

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

const KEYRING_OP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
const KEYRING_QUEUE_CAPACITY: usize = 4;

enum KeyringOp {
    Get {
        service: String,
        account: String,
    },
    Set {
        service: String,
        account: String,
        secret: Zeroizing<String>,
    },
    Delete {
        service: String,
        account: String,
    },
}

type KeyringReply = Result<Option<Zeroizing<String>>, KeyringError>;
type KeyringJob = (
    KeyringOp,
    std::sync::mpsc::SyncSender<KeyringReply>,
    Arc<std::sync::atomic::AtomicBool>,
);

fn start_keyring_worker<F>(execute: F) -> Result<std::sync::mpsc::SyncSender<KeyringJob>, String>
where
    F: Fn(KeyringOp) -> KeyringReply + Send + 'static,
{
    let (tx, rx) = std::sync::mpsc::sync_channel::<KeyringJob>(KEYRING_QUEUE_CAPACITY);
    std::thread::Builder::new()
        .name("alolite-keyring".to_string())
        .spawn(move || {
            while let Ok((op, reply, cancelled)) = rx.recv() {
                if cancelled.load(std::sync::atomic::Ordering::Acquire) {
                    continue;
                }
                #[allow(
                    clippy::let_underscore_must_use,
                    reason = "caller may have timed out and dropped receiver"
                )]
                let _ = reply.send(execute(op));
            }
        })
        .map_err(|e| format!("failed to spawn OS Keyring worker: {e}"))?;
    Ok(tx)
}

fn execute_os_keyring_op(op: KeyringOp) -> KeyringReply {
    match op {
        KeyringOp::Get { service, account } => {
            let entry = keyring::Entry::new(&service, &account)
                .map_err(|e| KeyringError::Unavailable(e.to_string()))?;
            match entry.get_password() {
                Ok(secret) => Ok(Some(Zeroizing::new(secret))),
                Err(keyring::Error::NoEntry) => Ok(None),
                Err(e) => Err(KeyringError::Unavailable(e.to_string())),
            }
        }
        KeyringOp::Set {
            service,
            account,
            secret,
        } => {
            let entry = keyring::Entry::new(&service, &account)
                .map_err(|e| KeyringError::Unavailable(e.to_string()))?;
            entry
                .set_password(secret.as_str())
                .map_err(|e| KeyringError::Unavailable(e.to_string()))?;
            Ok(None)
        }
        KeyringOp::Delete { service, account } => {
            let entry = keyring::Entry::new(&service, &account)
                .map_err(|e| KeyringError::Unavailable(e.to_string()))?;
            match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(None),
                Err(e) => Err(KeyringError::Unavailable(e.to_string())),
            }
        }
    }
}

fn keyring_worker() -> Result<&'static std::sync::mpsc::SyncSender<KeyringJob>, KeyringError> {
    static WORKER: std::sync::OnceLock<Result<std::sync::mpsc::SyncSender<KeyringJob>, String>> =
        std::sync::OnceLock::new();
    WORKER
        .get_or_init(|| start_keyring_worker(execute_os_keyring_op))
        .as_ref()
        .map_err(|msg| KeyringError::Unavailable(msg.clone()))
}

// Run blocking D-Bus/Secret-Service calls sequentially on a dedicated worker with bounded timeout.
fn request_keyring_with(
    worker: &std::sync::mpsc::SyncSender<KeyringJob>,
    op: KeyringOp,
    timeout: std::time::Duration,
) -> KeyringReply {
    let (reply_tx, reply_rx) = std::sync::mpsc::sync_channel(1);
    let cancelled = Arc::new(std::sync::atomic::AtomicBool::new(false));
    worker
        .try_send((op, reply_tx, Arc::clone(&cancelled)))
        .map_err(|_err| KeyringError::Unavailable("OS Keyring worker queue is busy".into()))?;
    match reply_rx.recv_timeout(timeout) {
        Ok(res) => res,
        Err(_) => {
            cancelled.store(true, std::sync::atomic::Ordering::Release);
            Err(KeyringError::Unavailable(
                "OS Keyring operation timed out".into(),
            ))
        }
    }
}

impl MasterKeyBackend for OsKeyringBackend {
    fn get_password(
        &self,
        service: &str,
        account: &str,
    ) -> Result<Option<Zeroizing<String>>, KeyringError> {
        let worker = keyring_worker()?;
        request_keyring_with(
            worker,
            KeyringOp::Get {
                service: service.to_owned(),
                account: account.to_owned(),
            },
            KEYRING_OP_TIMEOUT,
        )
    }

    fn set_password(&self, service: &str, account: &str, secret: &str) -> Result<(), KeyringError> {
        let worker = keyring_worker()?;
        request_keyring_with(
            worker,
            KeyringOp::Set {
                service: service.to_owned(),
                account: account.to_owned(),
                secret: Zeroizing::new(secret.to_owned()),
            },
            KEYRING_OP_TIMEOUT,
        )?;
        Ok(())
    }

    fn delete_password(&self, service: &str, account: &str) -> Result<(), KeyringError> {
        let worker = keyring_worker()?;
        request_keyring_with(
            worker,
            KeyringOp::Delete {
                service: service.to_owned(),
                account: account.to_owned(),
            },
            KEYRING_OP_TIMEOUT,
        )?;
        Ok(())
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
#[cfg(any(test, feature = "test-utils"))]
static TEST_KEYRING: LazyLock<Arc<InMemoryKeyringBackend>> =
    LazyLock::new(|| Arc::new(InMemoryKeyringBackend::default()));

#[cfg(any(test, feature = "test-utils"))]
static TEST_KEYRING_INIT_LOCK: LazyLock<Arc<Mutex<()>>> =
    LazyLock::new(|| Arc::new(Mutex::new(())));

#[cfg(any(test, feature = "test-utils"))]
static TEST_KEYRING_CACHE: LazyLock<MasterKeyCache> = LazyLock::new(|| Arc::new(Mutex::new(None)));

#[derive(Clone)]
pub struct MasterKeyStore {
    backend: Arc<dyn MasterKeyBackend>,
    init_lock: Arc<Mutex<()>>,
    key_cache: MasterKeyCache,
    service: String,
    account: String,
}

impl Default for MasterKeyStore {
    fn default() -> Self {
        #[cfg(any(test, feature = "test-utils"))]
        {
            Self {
                backend: Arc::clone(&TEST_KEYRING) as Arc<dyn MasterKeyBackend>,
                init_lock: Arc::clone(&TEST_KEYRING_INIT_LOCK),
                key_cache: Arc::clone(&TEST_KEYRING_CACHE),
                service: KEYRING_SERVICE.to_string(),
                account: MASTER_KEY_ACCOUNT.to_string(),
            }
        }
        #[cfg(not(any(test, feature = "test-utils")))]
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
            key_cache: Arc::clone(&OS_KEYRING_CACHE),
            service: KEYRING_SERVICE.to_string(),
            account: MASTER_KEY_ACCOUNT.to_string(),
        }
    }

    pub fn with_backend(backend: Arc<dyn MasterKeyBackend>) -> Self {
        Self {
            backend,
            init_lock: Arc::new(Mutex::new(())),
            key_cache: Arc::new(Mutex::new(None)),
            service: KEYRING_SERVICE.to_string(),
            account: MASTER_KEY_ACCOUNT.to_string(),
        }
    }

    fn cached_master_key(&self) -> Option<Zeroizing<[u8; MASTER_KEY_LEN]>> {
        self.key_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn store_cached_master_key(&self, key: &Zeroizing<[u8; MASTER_KEY_LEN]>) {
        *self.key_cache.lock().unwrap_or_else(|e| e.into_inner()) = Some(key.clone());
    }

    pub fn get_or_create_master_key(
        &self,
    ) -> Result<Zeroizing<[u8; MASTER_KEY_LEN]>, KeyringError> {
        if let Some(cached) = self.cached_master_key() {
            return Ok(cached);
        }
        if let Some(encoded) = self.backend.get_password(&self.service, &self.account)? {
            let key = decode_master_key(encoded.as_str())?;
            self.store_cached_master_key(&key);
            return Ok(key);
        }

        // Serialize check-then-act creation so concurrent callers never overwrite each other's key.
        let _guard = self.init_lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(cached) = self.cached_master_key() {
            return Ok(cached);
        }
        if let Some(encoded) = self.backend.get_password(&self.service, &self.account)? {
            let key = decode_master_key(encoded.as_str())?;
            self.store_cached_master_key(&key);
            return Ok(key);
        }

        let mut key = Zeroizing::new([0u8; MASTER_KEY_LEN]);
        getrandom::fill(&mut *key)
            .map_err(|_err| KeyringError::Crypto("không thể sinh khóa ngẫu nhiên CSPRNG".into()))?;
        let encoded = Zeroizing::new(B64.encode(*key));
        self.backend
            .set_password(&self.service, &self.account, &encoded)?;
        self.store_cached_master_key(&key);
        Ok(key)
    }

    pub fn delete_master_key(&self) -> Result<(), KeyringError> {
        let _guard = self.init_lock.lock().unwrap_or_else(|e| e.into_inner());
        *self.key_cache.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.backend.delete_password(&self.service, &self.account)
    }

    /// Derives a domain-separated 256-bit SQLCipher key from the OS Keyring master key via HKDF-SHA256.
    pub fn sqlcipher_key(&self) -> Result<SqlCipherKey, KeyringError> {
        let master = self.get_or_create_master_key()?;
        let derived = hkdf_sha256_derive_32(&[], &*master, SQLCIPHER_HKDF_INFO)?;
        Ok(SqlCipherKey::from_raw_key(&derived))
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

    #[test]
    fn hkdf_sha256_matches_rfc5869_test_case_1_and_3() {
        // RFC 5869 Appendix A.1 (first 32 bytes of 42-byte OKM).
        let ikm = [0x0bu8; 22];
        let salt = [
            0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c,
        ];
        let info = [0xf0, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9];
        let okm1 = hkdf_sha256_derive_32(&salt, &ikm, &info).unwrap();
        assert_eq!(
            crate::hex_lower(&*okm1),
            "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf"
        );

        // RFC 5869 Appendix A.3 (empty salt, empty info; first 32 bytes of 42-byte OKM).
        let okm3 = hkdf_sha256_derive_32(&[], &ikm, &[]).unwrap();
        assert_eq!(
            crate::hex_lower(&*okm3),
            "8da4e775a563c18f715f802a063c5a31b8a11f5c5ee1879ec3454e5f3c738d2d"
        );
    }

    #[test]
    fn sqlcipher_key_is_domain_separated_and_redacted() {
        let backend = Arc::new(InMemoryKeyringBackend::default());
        let fixed_master = [0x42u8; MASTER_KEY_LEN];
        backend
            .set_password(
                KEYRING_SERVICE,
                MASTER_KEY_ACCOUNT,
                &B64.encode(fixed_master),
            )
            .unwrap();
        let store = MasterKeyStore::with_backend(backend);

        let key_a = store.sqlcipher_key().unwrap();
        let key_b = store.sqlcipher_key().unwrap();
        assert_eq!(key_a.as_hex(), key_b.as_hex());
        assert_ne!(key_a.as_hex(), crate::hex_lower(&fixed_master));
        assert_eq!(format!("{key_a:?}"), "SqlCipherKey(\"[REDACTED]\")");
        assert!(SqlCipherKey::from_hex("not-hex").is_err());
        assert!(SqlCipherKey::from_hex("aa").is_err());
    }

    #[test]
    fn master_key_store_caches_key_and_invalidates_on_delete() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct CountingBackend {
            inner: InMemoryKeyringBackend,
            reads: AtomicUsize,
        }

        impl MasterKeyBackend for CountingBackend {
            fn get_password(
                &self,
                service: &str,
                account: &str,
            ) -> Result<Option<Zeroizing<String>>, KeyringError> {
                self.reads.fetch_add(1, Ordering::SeqCst);
                self.inner.get_password(service, account)
            }

            fn set_password(
                &self,
                service: &str,
                account: &str,
                secret: &str,
            ) -> Result<(), KeyringError> {
                self.inner.set_password(service, account, secret)
            }

            fn delete_password(&self, service: &str, account: &str) -> Result<(), KeyringError> {
                self.inner.delete_password(service, account)
            }
        }

        let backend = Arc::new(CountingBackend {
            inner: InMemoryKeyringBackend::default(),
            reads: AtomicUsize::new(0),
        });
        let store = MasterKeyStore::with_backend(Arc::clone(&backend) as Arc<dyn MasterKeyBackend>);

        let first = store.sqlcipher_key().unwrap();
        let reads_after_first = backend.reads.load(Ordering::SeqCst);
        let second = store.sqlcipher_key().unwrap();
        let third = store.sqlcipher_key().unwrap();
        assert_eq!(first.as_hex(), second.as_hex());
        assert_eq!(second.as_hex(), third.as_hex());
        assert_eq!(backend.reads.load(Ordering::SeqCst), reads_after_first);

        store.delete_master_key().unwrap();
        let after_delete = store.sqlcipher_key().unwrap();
        assert_ne!(first.as_hex(), after_delete.as_hex());
        assert!(backend.reads.load(Ordering::SeqCst) > reads_after_first);
    }
    #[test]
    fn keyring_worker_executes_operations_sequentially_in_fifo_order() {
        let log = Arc::new(Mutex::new(Vec::<String>::new()));
        let log_worker = Arc::clone(&log);
        let worker = start_keyring_worker(move |op| {
            let entry = match op {
                KeyringOp::Set { account, .. } => format!("set:{account}"),
                KeyringOp::Get { account, .. } => format!("get:{account}"),
                KeyringOp::Delete { account, .. } => format!("del:{account}"),
            };
            log_worker.lock().unwrap().push(entry);
            Ok(None)
        })
        .unwrap();

        request_keyring_with(
            &worker,
            KeyringOp::Set {
                service: "svc".into(),
                account: "a1".into(),
                secret: Zeroizing::new("s".into()),
            },
            std::time::Duration::from_secs(1),
        )
        .unwrap();
        request_keyring_with(
            &worker,
            KeyringOp::Get {
                service: "svc".into(),
                account: "a1".into(),
            },
            std::time::Duration::from_secs(1),
        )
        .unwrap();
        request_keyring_with(
            &worker,
            KeyringOp::Delete {
                service: "svc".into(),
                account: "a1".into(),
            },
            std::time::Duration::from_secs(1),
        )
        .unwrap();

        assert_eq!(*log.lock().unwrap(), vec!["set:a1", "get:a1", "del:a1"]);
    }

    #[test]
    fn keyring_worker_times_out_and_skips_cancelled_queued_jobs() {
        let executed = Arc::new(Mutex::new(Vec::<String>::new()));
        let executed_worker = Arc::clone(&executed);
        let worker = start_keyring_worker(move |op| {
            let label = match op {
                KeyringOp::Get { account, .. } => account,
                KeyringOp::Set { account, .. } => account,
                KeyringOp::Delete { account, .. } => account,
            };
            if label == "stall" {
                std::thread::sleep(std::time::Duration::from_millis(80));
            }
            executed_worker.lock().unwrap().push(label);
            Ok(None)
        })
        .unwrap();

        // First job stalls on the worker thread; second job is queued while first runs,
        // times out, and is marked cancelled before the worker dequeues it.
        let w1 = worker.clone();
        let h1 = std::thread::spawn(move || {
            request_keyring_with(
                &w1,
                KeyringOp::Get {
                    service: "svc".into(),
                    account: "stall".into(),
                },
                std::time::Duration::from_secs(1),
            )
        });
        std::thread::sleep(std::time::Duration::from_millis(15));
        let timed_out = request_keyring_with(
            &worker,
            KeyringOp::Get {
                service: "svc".into(),
                account: "cancelled_job".into(),
            },
            std::time::Duration::from_millis(10),
        );
        assert!(matches!(timed_out, Err(KeyringError::Unavailable(_))));
        h1.join().unwrap().unwrap();
        // Flush worker queue with a fast job to verify cancelled_job was skipped.
        request_keyring_with(
            &worker,
            KeyringOp::Get {
                service: "svc".into(),
                account: "after".into(),
            },
            std::time::Duration::from_secs(1),
        )
        .unwrap();
        assert_eq!(*executed.lock().unwrap(), vec!["stall", "after"]);
    }
}
