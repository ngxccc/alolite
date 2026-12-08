use serde::{Deserialize, Serialize};

use crate::common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};

impl CoreErrorCode {
    pub fn from_anyhow(err: &anyhow::Error) -> Self {
        if let Some(typed) = err.downcast_ref::<TypedCoreError>() {
            return typed.code;
        }
        if let Some(se) = err.downcast_ref::<crate::protocol::session::SessionError>() {
            if crate::protocol::session::AUTH_ERROR_CODES.contains(&se.code) {
                return Self::NotLoggedIn;
            }
            return match se.code {
                429 => Self::RateLimited,
                212 => Self::NotFound,
                114 | 161 => Self::InvalidInput,
                _ => Self::classify_optional(&se.message).unwrap_or(Self::Protocol),
            };
        }
        if err.downcast_ref::<reqwest::Error>().is_some() {
            return Self::Network;
        }
        if err.downcast_ref::<rusqlite::Error>().is_some() {
            return Self::Storage;
        }
        Self::classify(&err.to_string())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct CoreErrorDto {
    pub code: CoreErrorCode,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<CoreErrorReason>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<std::collections::BTreeMap<String, String>>,
}

impl std::fmt::Display for CoreErrorDto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl CoreErrorDto {
    pub fn new(code: CoreErrorCode, message: impl Into<String>) -> Self {
        let raw = message.into();
        Self {
            code,
            message: sanitize_user_error_message(&raw),
            reason: None,
            params: None,
        }
    }

    pub fn with_reason(
        code: CoreErrorCode,
        reason: CoreErrorReason,
        message: impl Into<String>,
    ) -> Self {
        let raw = message.into();
        Self {
            code,
            message: sanitize_user_error_message(&raw),
            reason: Some(reason),
            params: None,
        }
    }

    pub fn with_param(mut self, key: impl Into<String>, value: impl ToString) -> Self {
        self.params
            .get_or_insert_with(std::collections::BTreeMap::new)
            .insert(key.into(), value.to_string());
        self
    }

    pub fn not_logged_in() -> Self {
        Self {
            code: CoreErrorCode::NotLoggedIn,
            message: "not logged in".to_string(),
            reason: Some(CoreErrorReason::NotLoggedIn),
            params: None,
        }
    }

    /// `INV-7` single active call guard.
    pub fn call_already_active(message: impl Into<String>) -> Self {
        Self {
            code: CoreErrorCode::CallAlreadyActive,
            message: message.into(),
            reason: None,
            params: None,
        }
    }

    pub fn invalid_input(message: impl Into<String>) -> Self {
        Self {
            code: CoreErrorCode::InvalidInput,
            message: message.into(),
            reason: None,
            params: None,
        }
    }

    pub fn from_anyhow(err: anyhow::Error) -> Self {
        Self::from_anyhow_ref(&err)
    }

    pub fn from_anyhow_ref(err: &anyhow::Error) -> Self {
        if let Some(typed) = err.downcast_ref::<TypedCoreError>() {
            return Self {
                code: typed.code,
                message: sanitize_user_error_message(&typed.message),
                reason: typed.reason,
                params: typed.normalized_params(),
            };
        }
        let code = CoreErrorCode::from_anyhow(err);
        let message = sanitize_user_error_message(&err.to_string());
        Self {
            code,
            message,
            reason: None,
            params: None,
        }
    }

    pub fn from_error(err: impl std::fmt::Display) -> Self {
        let raw = err.to_string();
        let code = CoreErrorCode::classify(&raw);
        let message = sanitize_user_error_message(&raw);
        Self {
            code,
            message,
            reason: None,
            params: None,
        }
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(CoreErrorCode::Internal, message)
    }
}

pub(crate) fn sanitize_user_error_message(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    let is_raw_transport = lower.contains("error sending request")
        || lower.contains("dns error")
        || lower.contains("connection refused")
        || lower.contains("connection reset")
        || lower.contains("broken pipe")
        || lower.contains("timed out")
        || lower.contains("http://")
        || lower.contains("https://");
    if is_raw_transport {
        "Không có kết nối mạng. Vui lòng kiểm tra kết nối và thử lại.".to_string()
    } else {
        raw.to_string()
    }
}
