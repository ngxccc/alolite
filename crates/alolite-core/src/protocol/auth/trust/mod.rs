mod base91;
mod device_list;
mod error;
mod keys;
mod linking;
mod wire;

pub use device_list::{
    check_expiry_time, verify_device_list_from_bytes, verify_device_list_from_struct,
    verify_trusted_identity, CheckedExpiration, CompanionDeviceInfo, DeviceListError,
    DeviceListVerification, DeviceStatus, DeviceStructVerification, IdentityError,
    IdentityVerification, JsCompanionDevice, JsDeviceList, TrustedDeviceList, DEVICE_LIST_TTL_MS,
};
pub use error::{ErrorCode, Result, TrustError};
pub use linking::{
    create_companion_linking_proof, generate_identity_key_pair, generate_linking_qr,
    generate_linking_secret_key, get_relink_id, CompanionLinkingProof, IdentityKeyPair,
    LinkingSecretKey,
};

/// Only `Web` (wire `0`) and `Pc` (wire `1`) are valid companions; `Mobile` is primary-only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Mobile = 0,
    Web = 1,
    Pc = 2,
}

impl Platform {
    fn companion_wire(self) -> Result<i32> {
        match self {
            Platform::Mobile => Err(TrustError::device_type(0)),
            Platform::Web => Ok(0),
            Platform::Pc => Ok(1),
        }
    }

    fn from_companion_wire(wire: i32) -> Option<Self> {
        match wire {
            0 => Some(Platform::Web),
            1 => Some(Platform::Pc),
            _ => None,
        }
    }
}
