pub mod clock;
pub mod data_dir;
pub mod keyring_store;
pub mod logger;

pub fn hex_lower(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        #[allow(
            clippy::let_underscore_must_use,
            reason = "fmt::Write for String is infallible"
        )]
        let _ = write!(out, "{b:02x}");
    }
    out
}
