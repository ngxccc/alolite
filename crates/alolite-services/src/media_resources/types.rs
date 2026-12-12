use sha2::{Digest, Sha256};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum MediaQuality {
    Thumbnail,
    Preview,
    Original,
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct MediaKey {
    pub account: String,
    pub thread: String,
    pub message: String,
    pub quality: MediaQuality,
}
impl MediaKey {
    pub fn cache_id(&self) -> String {
        let mut hash = Sha256::new();
        for value in [&self.account, &self.thread, &self.message] {
            hash.update((value.len() as u64).to_le_bytes());
            hash.update(value.as_bytes());
        }
        hash.update([match self.quality {
            MediaQuality::Thumbnail => 0,
            MediaQuality::Preview => 1,
            MediaQuality::Original => 2,
        }]);
        alolite_common::hex_lower(&hash.finalize())
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaError {
    Timeout,
    Offline,
    NotFound,
    Http(u16),
    TooLarge,
    Cancelled,
    Decoder,
    Io,
    AccountMismatch,
}
impl std::fmt::Display for MediaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for MediaError {}
impl From<std::io::Error> for MediaError {
    fn from(_: std::io::Error) -> Self {
        Self::Io
    }
}
