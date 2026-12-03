use super::{login, trust};

pub mod builder;
pub mod flow;
pub mod polling;
pub mod render;
pub mod types;

#[cfg(test)]
mod tests;

pub use builder::{
    req_qr_params, req_qr_params_form, request_qr, request_qr_plain, request_qr_trusted,
};
pub use flow::login_via_qr;
pub use polling::{
    confirm, wait_for_scan, wait_for_scan_with, QrConfirmError, QR_CONFIRM_REJECTED_CODE,
};
pub use render::{render_terminal, save_png};
pub use types::{extract_zpw_sek, CompanionState, QrConfirmResult, QrLogin, QrScannedProfile};

#[cfg(test)]
pub(crate) use builder::reqqr_url;
#[cfg(test)]
pub(crate) use polling::process_companion_link_data;
