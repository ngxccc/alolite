use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use zeroize::{Zeroize, ZeroizeOnDrop};

use super::base91;
use super::error::{ErrorCode, Result, TrustError};
use super::keys::{fill_random, PrivateKey, PublicKey, PUBLIC_KEY_LEN};
use super::wire::{LinkingData, LinkingQr};
use super::Platform;

type HmacSha256 = Hmac<Sha256>;

const LINKING_SECRET_LEN: usize = 32;
const QR_PREFIX: &str = "Z1@";
const ACCOUNT_SIGNATURE_TAG: &[u8] = b"A1";
const DEVICE_SIGNATURE_TAG: &[u8] = b"D2";
const SECRET_NAME: &str = "linking_secret_key";

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct IdentityKeyPair {
    public: [u8; PUBLIC_KEY_LEN],
    private: [u8; 32],
}

impl IdentityKeyPair {
    /// Serialized public key: type byte `0x05` followed by 32-byte X25519 key.
    pub fn public_key(&self) -> &[u8; PUBLIC_KEY_LEN] {
        &self.public
    }

    pub fn private_key(&self) -> &[u8; 32] {
        &self.private
    }

    pub fn from_raw(public: [u8; PUBLIC_KEY_LEN], private: [u8; 32]) -> Self {
        Self { public, private }
    }
}

impl std::fmt::Debug for IdentityKeyPair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IdentityKeyPair")
            .field("public", &self.public)
            .field("private", &"<redacted>")
            .finish()
    }
}

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct LinkingSecretKey([u8; LINKING_SECRET_LEN]);

impl LinkingSecretKey {
    pub fn as_bytes(&self) -> &[u8; LINKING_SECRET_LEN] {
        &self.0
    }

    pub fn from_bytes(raw: [u8; LINKING_SECRET_LEN]) -> Self {
        Self(raw)
    }

    pub fn key_size(&self) -> usize {
        LINKING_SECRET_LEN
    }
}

impl std::fmt::Debug for LinkingSecretKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LinkingSecretKey(<redacted>)")
    }
}

pub fn generate_identity_key_pair() -> Result<IdentityKeyPair> {
    let private = PrivateKey::generate()?;
    Ok(IdentityKeyPair {
        public: private.public_key().serialize(),
        private: private.to_bytes(),
    })
}

pub fn generate_linking_secret_key() -> Result<LinkingSecretKey> {
    let mut raw = [0u8; LINKING_SECRET_LEN];
    fill_random(&mut raw)?;
    Ok(LinkingSecretKey(raw))
}

fn check_secret(secret: &[u8]) -> Result<()> {
    if secret.len() == LINKING_SECRET_LEN {
        Ok(())
    } else {
        Err(TrustError::bad_secret_size(SECRET_NAME, secret.len()))
    }
}

/// Builds a `Z1@` basE91 linking QR payload (`linking_secret` on first link, or `relink_id` on relink).
/// Rejects `Platform::Mobile`. Check order: key, secret, platform.
pub fn generate_linking_qr(
    companion_ik: &[u8],
    linking_secret: Option<&[u8]>,
    token: &str,
    timestamp: u64,
    platform: Platform,
    relink_id: Option<&[u8]>,
) -> Result<String> {
    let companion = PublicKey::parse(companion_ik)?;
    if let Some(secret) = linking_secret {
        check_secret(secret)?;
    }
    let platform = platform.companion_wire()?;
    let companion = companion.serialize();
    let payload = LinkingQr {
        token,
        companion_ik: &companion,
        linking_secret,
        timestamp,
        platform,
        relink_id,
    }
    .encode();
    Ok(format!("{QR_PREFIX}{}", base91::encode(&payload)))
}

/// Derives `HMAC-SHA256(secret, LE64(ts) || companion_ik || primary_ik)` for relinking.
pub fn get_relink_id(
    primary_ik: &[u8],
    companion_ik: &[u8],
    linking_secret: &[u8],
    linking_timestamp: u64,
) -> Result<[u8; 32]> {
    let primary = PublicKey::parse(primary_ik)?;
    let companion = PublicKey::parse(companion_ik)?;
    check_secret(linking_secret)?;
    let mut mac = new_mac(linking_secret)?;
    mac.update(&linking_timestamp.to_le_bytes());
    mac.update(&companion.serialize());
    mac.update(&primary.serialize());
    Ok(mac.finalize().into_bytes().into())
}

fn new_mac(key: &[u8]) -> Result<HmacSha256> {
    #[allow(
        clippy::map_err_ignore,
        reason = "TrustError::bad_secret_size reports key length"
    )]
    HmacSha256::new_from_slice(key).map_err(|_| TrustError::bad_secret_size(SECRET_NAME, key.len()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompanionLinkingProof {
    pub link_id: u64,
    pub master_id: String,
    pub companion_id: u32,
    pub linking_timestamp: u64,
    pub primary_public_identity_key: Vec<u8>,
    pub linking_metadata: Vec<u8>,
    pub account_signature: Vec<u8>,
    pub device_signature: Vec<u8>,
}

/// Verifies the primary's linking reply (constant-time MAC over `linking_data || primary_ik`,
/// then primary account signature) and counter-signs canonical metadata.
pub fn create_companion_linking_proof(
    companion_ik: &[u8],
    companion_private_key: &[u8],
    linking_secret: &[u8],
    linking_data: &[u8],
    linking_hmac: &[u8],
    platform: Platform,
) -> Result<CompanionLinkingProof> {
    let companion_public = PublicKey::parse(companion_ik)?;
    let companion_private = PrivateKey::parse(companion_private_key)?;
    check_secret(linking_secret)?;
    let wire_platform = platform.companion_wire()?;

    #[allow(
        clippy::map_err_ignore,
        reason = "TrustError parity requires fixed data_encoding message"
    )]
    let data = LinkingData::decode(linking_data)
        .map_err(|_| TrustError::data_encoding("primary_linking_data"))?;
    let mut metadata = data
        .metadata
        .ok_or_else(|| TrustError::data_encoding("primary_linking_data.metadata"))?;

    let mut mac = new_mac(linking_secret)?;
    mac.update(linking_data);
    mac.update(&metadata.primary_ik_public);
    // `verify_slice` compares in constant time.
    #[allow(
        clippy::map_err_ignore,
        reason = "MAC mismatch maps to fixed TrustError::linking_mac"
    )]
    mac.verify_slice(linking_hmac)
        .map_err(|_| TrustError::linking_mac())?;

    // The reference reports a short primary key with a different message than
    // the other key parsers; keep it so error text stays comparable.
    let primary = PublicKey::parse(&metadata.primary_ik_public).map_err(|e| {
        if e.code() == ErrorCode::InvalidKeySize {
            TrustError::bad_secret_size("ed25519", metadata.primary_ik_public.len())
        } else {
            e
        }
    })?;
    let companion_serialized = companion_public.serialize();

    let mut account_message = ACCOUNT_SIGNATURE_TAG.to_vec();
    account_message.extend_from_slice(&metadata.encode(false));
    account_message.extend_from_slice(&companion_serialized);
    if !primary.verify(&account_message, &data.account_signature) {
        return Err(TrustError::account_signature());
    }

    metadata.platform = wire_platform;
    let canonical = metadata.encode(true);
    let mut device_message = DEVICE_SIGNATURE_TAG.to_vec();
    device_message.extend_from_slice(&canonical);
    device_message.extend_from_slice(&companion_serialized);
    device_message.extend_from_slice(&primary.serialize());
    let device_signature = companion_private.sign(&device_message)?;

    Ok(CompanionLinkingProof {
        link_id: metadata.link_id,
        master_id: metadata.master_id,
        companion_id: metadata.companion_id,
        linking_timestamp: data.linking_timestamp,
        primary_public_identity_key: primary.serialize().to_vec(),
        linking_metadata: canonical,
        account_signature: data.account_signature,
        device_signature: device_signature.to_vec(),
    })
}
