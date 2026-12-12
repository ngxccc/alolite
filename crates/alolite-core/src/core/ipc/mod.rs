mod bootstrap;
mod commands;
mod error;
mod events;

#[cfg(test)]
mod tests;

pub use alolite_common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};
pub use bootstrap::{
    detect_inline_video_support, embedded_app_logo_data_url, CoreBootstrapSnapshot, DevCryptoInfo,
    DevDiagnosticsSnapshot, ImportSummaryDto, PinnedPackMeta,
};
pub use commands::{BusinessCommand, CoreCommand};
pub(crate) use error::sanitize_user_error_message;
pub use error::CoreErrorDto;
pub use events::{BusinessEvent, CoreEventDto, UpdateDownloadPhase};
