use super::super::Platform;
use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceStatus {
    /// Trusted only until its own `expiration`.
    Stale = 0,
    /// Trusted until the list's 21-day TTL expires.
    Active = 1,
    /// Explicitly revoked; never appears on the wire.
    Deactivated = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceListError {
    InvalidDeviceListSignature = 1,
    DeviceListHasExpired = 2,
    WrongPrimaryIdentityKey = 3,
    InvalidCompanionDeviceSignature = 4,
    StaleCompanionDeviceHasExpired = 5,
    CompanionDeviceDoesNotExist = 6,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentityError {
    CompanionDeviceDoesNotExist = 1,
    StaleDeviceHasExpired = 2,
    InvalidDeviceSignature = 3,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompanionDeviceInfo {
    pub companion_id: u32,
    pub link_id: u64,
    pub public_identity_key: Vec<u8>,
    pub platform: Platform,
    pub status: DeviceStatus,
    pub expiration: u64,
    pub account_signature: Vec<u8>,
    pub device_signature: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustedDeviceList {
    pub master_id: String,
    pub primary_public_identity_key: Vec<u8>,
    pub data: Vec<CompanionDeviceInfo>,
    pub timestamp: u64,
    pub signature: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceListVerification {
    /// Decoded list, returned even when verification fails.
    pub device_list: TrustedDeviceList,
    pub is_trusted: bool,
    pub error: Option<DeviceListError>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceStructVerification {
    pub device_list_bytes: Vec<u8>,
    pub is_trusted: bool,
    pub error: Option<DeviceListError>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentityVerification {
    pub companion_identity_key: Vec<u8>,
    pub is_trusted: bool,
    pub error: Option<IdentityError>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedExpiration {
    pub is_expired: bool,
    /// Milliseconds remaining; `0` when unknown or outside `i64` range.
    pub remaining_time: i64,
    pub companion_device_status: Option<DeviceStatus>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JsCompanionDevice {
    pub companion_id: u32,
    /// Decimal `u64` string because JSON numbers lose precision.
    pub link_id: String,
    /// `1` = web, `2` = desktop (mapped to `0`/`1` on wire).
    pub platform: i32,
    /// `0` = stale, `1` = active.
    pub status: i32,
    pub expiration: u64,
    pub public_identity_key: String,
    pub account_signature: String,
    pub device_signature: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JsDeviceList {
    pub master_id: String,
    pub primary_public_identity_key: String,
    pub timestamp: u64,
    pub signature: String,
    pub data: Vec<JsCompanionDevice>,
}
