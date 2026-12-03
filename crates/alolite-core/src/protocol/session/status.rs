/// `error_code` values Zalo answers when the stored credentials are no longer usable.
pub const AUTH_ERROR_CODES: &[i64] = &[600, -102];

#[derive(Debug)]
pub struct SessionError {
    pub code: i64,
    pub message: String,
    pub url: String,
}

impl SessionError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            url: String::new(),
        }
    }

    pub fn at(mut self, url: impl Into<String>) -> Self {
        self.url = url.into();
        self
    }

    pub fn is_auth(&self) -> bool {
        AUTH_ERROR_CODES.contains(&self.code)
    }
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.url.is_empty() {
            write!(f, "server error {}: {}", self.code, self.message)
        } else {
            write!(
                f,
                "server error {}: {} (from {})",
                self.code, self.message, self.url
            )
        }
    }
}

impl std::error::Error for SessionError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionStatus {
    Valid,
    Expired,
    /// Transport, HTTP, unreadable body, or unrelated `error_code`; never destroy `session.json` for this.
    Unreachable,
}

impl SessionStatus {
    pub fn from_error_code(code: i64) -> Self {
        if code == 0 {
            Self::Valid
        } else if AUTH_ERROR_CODES.contains(&code) {
            Self::Expired
        } else {
            Self::Unreachable
        }
    }

    /// Only a [`SessionError`] with [`AUTH_ERROR_CODES`] yields `Expired`; all other errors yield `Unreachable`.
    pub fn from_error(err: &anyhow::Error) -> Self {
        match err.downcast_ref::<SessionError>() {
            Some(e) => Self::from_error_code(e.code),
            None => Self::Unreachable,
        }
    }

    pub fn is_valid(self) -> bool {
        matches!(self, Self::Valid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_maps_error_codes_and_only_auth_codes_expire() {
        assert_eq!(SessionStatus::from_error_code(0), SessionStatus::Valid);
        assert_eq!(SessionStatus::from_error_code(600), SessionStatus::Expired);
        assert_eq!(SessionStatus::from_error_code(-102), SessionStatus::Expired);
        for code in [111, 114, 18022, -1, 500, 401] {
            assert_eq!(
                SessionStatus::from_error_code(code),
                SessionStatus::Unreachable,
                "error_code {code} must not be treated as an expired session"
            );
        }
    }

    #[test]
    fn status_classifies_typed_server_errors_and_bare_failures() {
        let auth: anyhow::Error = SessionError::new(600, "zpw_sek bị thiếu hoặc không đúng").into();
        assert_eq!(SessionStatus::from_error(&auth), SessionStatus::Expired);

        let unrelated: anyhow::Error = SessionError::new(111, "invalid param").into();
        assert_eq!(
            SessionStatus::from_error(&unrelated),
            SessionStatus::Unreachable
        );

        for msg in [
            "HTTP 404 Not Found from https://tt-friend-wpa.chat.zalo.me/api/x",
            "error sending request for url (https://wpa.chat.zalo.me/...): connection refused",
            "error decoding response body",
        ] {
            let e = anyhow::anyhow!("{msg}");
            assert_eq!(
                SessionStatus::from_error(&e),
                SessionStatus::Unreachable,
                "{msg} must not expire the session"
            );
        }
    }
}
