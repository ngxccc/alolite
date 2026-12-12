//! Windows AppUserModelID (AUMID) process binding and per-user HKCU registry bootstrap
//! for reliable Windows 10/11 toast notification delivery when closed to the system tray.

use std::path::Path;

pub const DEFAULT_WINDOWS_AUMID: &str = "io.github.ngxccc.alolite";
pub const DEFAULT_WINDOWS_DISPLAY_NAME: &str = "AloLite";

const MAX_AUMID_LEN: usize = 128;

pub fn validate_aumid(aumid: &str) -> Result<&str, &'static str> {
    let trimmed = aumid.trim();
    if trimmed.is_empty() {
        return Err("AUMID must not be empty");
    }
    if trimmed.chars().count() > MAX_AUMID_LEN {
        return Err("AUMID exceeds maximum length of 128 characters");
    }
    if trimmed.contains('\0') {
        return Err("AUMID must not contain NUL characters");
    }
    if trimmed.contains('\\') || trimmed.contains('/') {
        return Err("AUMID must not contain path separators");
    }
    Ok(trimmed)
}

pub fn aumid_registry_subkey(aumid: &str) -> Result<String, &'static str> {
    let valid = validate_aumid(aumid)?;
    Ok(format!(r"Software\Classes\AppUserModelId\{valid}"))
}

pub fn normalize_display_name(display_name: &str) -> &str {
    let trimmed = display_name.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        DEFAULT_WINDOWS_DISPLAY_NAME
    } else {
        trimmed
    }
}

pub fn format_icon_uri(icon_path: Option<&Path>) -> Option<String> {
    let path = icon_path?;
    let icon_uri = path.to_string_lossy();
    let trimmed = icon_uri.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        None
    } else {
        Some(trimmed.to_string())
    }
}

#[cfg(windows)]
mod win32 {
    use std::ffi::c_void;
    use std::path::Path;

    use alolite_common::logger;

    use super::{aumid_registry_subkey, format_icon_uri, normalize_display_name, validate_aumid};

    type Hkey = isize;

    const HKEY_CURRENT_USER: Hkey = (0x8000_0001_u32 as i32) as isize;
    const KEY_SET_VALUE: u32 = 0x0002;
    const REG_OPTION_NON_VOLATILE: u32 = 0;
    const REG_SZ: u32 = 1;
    const ERROR_SUCCESS: u32 = 0;
    const ERROR_INVALID_PARAMETER: u32 = 87;

    #[link(name = "shell32")]
    extern "system" {
        fn SetCurrentProcessExplicitAppUserModelID(app_id: *const u16) -> i32;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn RegCreateKeyExW(
            hkey: Hkey,
            sub_key: *const u16,
            reserved: u32,
            class: *mut u16,
            options: u32,
            sam_desired: u32,
            security_attributes: *const c_void,
            result: *mut Hkey,
            disposition: *mut u32,
        ) -> u32;

        fn RegSetValueExW(
            hkey: Hkey,
            value_name: *const u16,
            reserved: u32,
            value_type: u32,
            data: *const u8,
            data_len: u32,
        ) -> u32;

        fn RegCloseKey(hkey: Hkey) -> u32;
    }

    struct RegKeyGuard(Hkey);

    impl Drop for RegKeyGuard {
        fn drop(&mut self) {
            // SAFETY: `self.0` is an open registry handle returned by `RegCreateKeyExW`
            // and is closed once when this guard is dropped.
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }

    fn encode_wide_nul(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn set_reg_sz(hkey: Hkey, name: &str, value: &str) -> Result<(), u32> {
        let wide_name = encode_wide_nul(name);
        let wide_value = encode_wide_nul(value);
        let byte_len = wide_value
            .len()
            .checked_mul(std::mem::size_of::<u16>())
            .and_then(|n| u32::try_from(n).ok())
            .ok_or(ERROR_INVALID_PARAMETER)?;
        // SAFETY: `hkey` is an open registry key handle, `wide_name` and `wide_value` are valid
        // NUL-terminated UTF-16 buffers that remain alive for the duration of `RegSetValueExW`,
        // and `byte_len` matches the exact byte size of `wide_value`.
        let status = unsafe {
            RegSetValueExW(
                hkey,
                wide_name.as_ptr(),
                0,
                REG_SZ,
                wide_value.as_ptr().cast::<u8>(),
                byte_len,
            )
        };
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(status)
        }
    }

    pub fn bind_process_aumid(aumid: &str) {
        let valid = match validate_aumid(aumid) {
            Ok(v) => v,
            Err(reason) => {
                logger::log_tag(
                    "notifications",
                    logger::LogLevel::Warn,
                    &format!("invalid Windows AUMID for process binding: {reason}"),
                );
                return;
            }
        };
        let wide = encode_wide_nul(valid);
        // SAFETY: `wide` is a valid, NUL-terminated UTF-16 buffer that outlives the Win32 call.
        let hr = unsafe { SetCurrentProcessExplicitAppUserModelID(wide.as_ptr()) };
        if hr < 0 {
            logger::log_tag(
                "notifications",
                logger::LogLevel::Warn,
                &format!(
                    "SetCurrentProcessExplicitAppUserModelID failed (hr=0x{:08x})",
                    hr as u32
                ),
            );
        }
    }

    pub fn ensure_aumid_registry(aumid: &str, display_name: &str, icon_path: Option<&Path>) {
        let subkey = match aumid_registry_subkey(aumid) {
            Ok(key) => key,
            Err(reason) => {
                logger::log_tag(
                    "notifications",
                    logger::LogLevel::Warn,
                    &format!("invalid Windows AUMID for registry registration: {reason}"),
                );
                return;
            }
        };

        let wide_subkey = encode_wide_nul(&subkey);
        let mut raw_hkey: Hkey = 0;
        // SAFETY: `wide_subkey` is a valid NUL-terminated UTF-16 string and `raw_hkey` is a valid
        // writable out-pointer for the duration of `RegCreateKeyExW`.
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                wide_subkey.as_ptr(),
                0,
                std::ptr::null_mut(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                std::ptr::null(),
                &mut raw_hkey,
                std::ptr::null_mut(),
            )
        };
        if status != ERROR_SUCCESS {
            logger::log_tag(
                "notifications",
                logger::LogLevel::Warn,
                &format!("failed to create/open HKCU AUMID key (win32={status})"),
            );
            return;
        }
        let key_guard = RegKeyGuard(raw_hkey);

        let effective_name = normalize_display_name(display_name);
        if let Err(err) = set_reg_sz(key_guard.0, "DisplayName", effective_name) {
            logger::log_tag(
                "notifications",
                logger::LogLevel::Warn,
                &format!("failed to write HKCU AUMID DisplayName (win32={err})"),
            );
        }

        if let Some(icon_uri) = format_icon_uri(icon_path) {
            if let Err(err) = set_reg_sz(key_guard.0, "IconUri", &icon_uri) {
                logger::log_tag(
                    "notifications",
                    logger::LogLevel::Warn,
                    &format!("failed to write HKCU AUMID IconUri (win32={err})"),
                );
            }
        }
    }
}

#[cfg(windows)]
pub use win32::{bind_process_aumid, ensure_aumid_registry};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aumid_registry_subkey_formats_valid_identifier() {
        assert_eq!(
            aumid_registry_subkey("io.github.ngxccc.alolite"),
            Ok(r"Software\Classes\AppUserModelId\io.github.ngxccc.alolite".to_string())
        );
        assert_eq!(
            aumid_registry_subkey("  io.github.ngxccc.alolite  "),
            Ok(r"Software\Classes\AppUserModelId\io.github.ngxccc.alolite".to_string())
        );
    }

    #[test]
    fn validate_aumid_rejects_empty_nul_separators_and_overlong() {
        assert!(validate_aumid("").is_err());
        assert!(validate_aumid("   ").is_err());
        assert!(validate_aumid("a\0b").is_err());
        assert!(validate_aumid(r"a\b").is_err());
        assert!(validate_aumid("a/b").is_err());
        let overlong = "a".repeat(129);
        assert!(validate_aumid(&overlong).is_err());
        let max_len = "a".repeat(128);
        assert_eq!(validate_aumid(&max_len), Ok(max_len.as_str()));
    }

    #[test]
    fn normalize_display_name_trims_and_falls_back_on_empty_or_nul() {
        assert_eq!(normalize_display_name("AloLite"), "AloLite");
        assert_eq!(normalize_display_name("  AloLite Dev  "), "AloLite Dev");
        assert_eq!(normalize_display_name(""), DEFAULT_WINDOWS_DISPLAY_NAME);
        assert_eq!(normalize_display_name("   "), DEFAULT_WINDOWS_DISPLAY_NAME);
        assert_eq!(
            normalize_display_name("Alo\0Lite"),
            DEFAULT_WINDOWS_DISPLAY_NAME
        );
    }

    #[test]
    fn format_icon_uri_handles_valid_empty_whitespace_and_nul_paths() {
        assert_eq!(format_icon_uri(None), None);
        assert_eq!(format_icon_uri(Some(Path::new(""))), None);
        assert_eq!(format_icon_uri(Some(Path::new("   "))), None);
        assert_eq!(
            format_icon_uri(Some(Path::new("C:\\Users\\alice\\icon\0.png"))),
            None
        );
        assert_eq!(
            format_icon_uri(Some(Path::new(
                r"C:\Users\alice\alolite-notification-icon.png"
            ))),
            Some(r"C:\Users\alice\alolite-notification-icon.png".to_string())
        );
        assert_eq!(
            format_icon_uri(Some(Path::new("  /tmp/alolite-icon.png  "))),
            Some("/tmp/alolite-icon.png".to_string())
        );
    }

    #[test]
    fn default_constants_match_tauri_config_ssot() {
        let config: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json"))
            .expect("tauri.conf.json must be valid JSON");
        assert_eq!(
            config.get("identifier").and_then(serde_json::Value::as_str),
            Some(DEFAULT_WINDOWS_AUMID)
        );
        assert_eq!(
            config
                .get("productName")
                .and_then(serde_json::Value::as_str),
            Some(DEFAULT_WINDOWS_DISPLAY_NAME)
        );
    }
}
