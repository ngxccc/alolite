use std::fmt;

#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorCode {
    ParseIntError = 7,
    TimeOverflow = 8,
    InternalError = 10,
    InvalidKeySize = 101,
    InvalidKeyType = 102,
    UnknownAlgorithm = 103,
    InvalidQrUtf8Token = 104,
    InvalidQrPrefix = 105,
    InvalidQrFormat = 106,
    UnsupportedQrVersion = 107,
    InvalidDataEncoding = 109,
    InvalidLinkingMac = 111,
    InvalidAccountSignature = 112,
    InvalidDeviceSignature = 113,
    InvalidDeviceStatus = 114,
    InvalidDeviceType = 116,
    InvalidInputDeviceListStruct = 117,
}

impl ErrorCode {
    pub fn as_u32(self) -> u32 {
        self as u32
    }
}

/// Trusted-device error; messages never contain key material, only lengths, type bytes, and field names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustError {
    code: ErrorCode,
    message: String,
}

impl TrustError {
    pub(super) fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn code(&self) -> ErrorCode {
        self.code
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub(super) fn no_key_type() -> Self {
        Self::new(ErrorCode::InvalidKeyType, "no key type identifier")
    }

    pub(super) fn bad_key_type(byte: u8) -> Self {
        Self::new(
            ErrorCode::InvalidKeyType,
            format!("bad key type <{byte:#04x}>"),
        )
    }

    pub(super) fn bad_key_length(len: usize) -> Self {
        Self::new(
            ErrorCode::InvalidKeySize,
            format!("bad key length <{len}> for key with type <Djb>"),
        )
    }

    pub(super) fn bad_secret_size(name: &str, len: usize) -> Self {
        Self::new(
            ErrorCode::InvalidKeySize,
            format!("invalid key size: {name} with size <{len}>"),
        )
    }

    pub(super) fn data_encoding(field: &str) -> Self {
        Self::new(
            ErrorCode::InvalidDataEncoding,
            format!("invalid <{field}> data encoding"),
        )
    }

    pub(super) fn base64(field: &str, err: &base64::DecodeError) -> Self {
        Self::new(
            ErrorCode::InvalidDataEncoding,
            format!("invalid base64 encoding for <{field}>, error: {err}"),
        )
    }

    pub(super) fn parse_int(field: &str, err: &std::num::ParseIntError) -> Self {
        Self::new(
            ErrorCode::ParseIntError,
            format!("cannot parse <{field}> into integer, error: {err}"),
        )
    }

    pub(super) fn time_overflow() -> Self {
        Self::new(
            ErrorCode::TimeOverflow,
            "failed to calculate time value due to numeric overflow",
        )
    }

    pub(super) fn device_type(value: i64) -> Self {
        Self::new(
            ErrorCode::InvalidDeviceType,
            format!("invalid device type <{value}>"),
        )
    }

    pub(super) fn device_status(value: i64) -> Self {
        Self::new(
            ErrorCode::InvalidDeviceStatus,
            format!("invalid device status <{value}>"),
        )
    }

    pub(super) fn linking_mac() -> Self {
        Self::new(ErrorCode::InvalidLinkingMac, "invalid linking MAC")
    }

    pub(super) fn account_signature() -> Self {
        Self::new(
            ErrorCode::InvalidAccountSignature,
            "invalid account signature",
        )
    }

    pub(super) fn device_list_struct() -> Self {
        Self::new(
            ErrorCode::InvalidInputDeviceListStruct,
            "invalid jsDeviceList struct",
        )
    }
}

impl fmt::Display for TrustError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for TrustError {}

pub type Result<T, E = TrustError> = std::result::Result<T, E>;
