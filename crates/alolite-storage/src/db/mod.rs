mod fs_private;
mod migration;
mod open;

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]
mod tests;

pub use fs_private::PrivateTempDir;
pub(crate) use fs_private::PrivateTempFile;
pub use migration::collect_history_db_paths;
pub(crate) use open::{is_in_memory_path, open_readonly_snapshot, with_immediate_tx_on_conn};
