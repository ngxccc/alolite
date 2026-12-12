use anyhow::Result;

use super::builder::request_qr;
use super::login;
use super::polling::{confirm, wait_for_scan};
use super::render::{render_terminal, save_png};
use crate::session::Session;

#[allow(clippy::print_stdout, reason = "interactive terminal QR art output")]
fn print_terminal_qr(art: &str) {
    println!("{art}");
}

pub async fn login_via_qr(s: &mut Session, language: &str) -> Result<crate::wire::ActionAck> {
    let mut q = request_qr(s, language).await?;

    match render_terminal(&q) {
        Ok(art) => print_terminal_qr(&art),
        Err(e) => {
            alolite_common::logger::log_tag(
                "auth",
                alolite_common::logger::LogLevel::Warn,
                &format!("không vẽ được QR trong terminal: {e}"),
            );
            let path = s.paths.qr_image_file();
            save_png(&q, &path)?;
            alolite_common::logger::log_tag(
                "auth",
                alolite_common::logger::LogLevel::Info,
                &format!("ảnh QR đã lưu: {}", path.display()),
            );
        }
    }
    if q.companion_state.is_some() {
        alolite_common::logger::log_tag(
            "auth",
            alolite_common::logger::LogLevel::Info,
            "Quét mã QR bằng Zalo trên điện thoại (Yêu cầu xác thực sinh trắc học FaceID/Vân tay)…",
        );
    } else {
        alolite_common::logger::log_tag(
            "auth",
            alolite_common::logger::LogLevel::Info,
            "Quét mã bằng Zalo trên điện thoại…",
        );
    }

    let scanned = wait_for_scan(s, &mut q).await?;
    if !scanned.display_name.is_empty() {
        alolite_common::logger::log_tag(
            "auth",
            alolite_common::logger::LogLevel::Info,
            &format!("Đã quét: {}", scanned.display_name),
        );
    }

    let confirmed = confirm(s, &q).await?;
    confirmed.apply_to_session(s, &q);
    if let Some(cs) = &q.companion_state {
        if let Some(proof) = &cs.proof {
            alolite_common::logger::log_tag(
                "auth",
                alolite_common::logger::LogLevel::Info,
                &format!(
                    "Đã xác thực sinh trắc học & hoàn tất liên kết thiết bị tin cậy! (Master UID: {}, Link ID: {})",
                    proof.master_id, proof.link_id
                ),
            );
        }
    }
    alolite_common::logger::log_tag(
        "auth",
        alolite_common::logger::LogLevel::Info,
        "Đăng nhập thành công trên điện thoại! Đang đồng bộ khoá phiên…",
    );
    login::fetch_and_apply_login_info(s).await?;
    alolite_common::logger::log_tag(
        "auth",
        alolite_common::logger::LogLevel::Info,
        "Đã nạp khoá phiên zpw_enk và cập nhật endpoints!",
    );
    let snap = s.clone();
    let session_path = s.paths.session_file();
    let save_res = tokio::task::spawn_blocking(move || snap.save_to_file(session_path)).await;
    if let Err(e) = save_res.unwrap_or_else(|e| Err(anyhow::anyhow!(e))) {
        alolite_common::logger::log_tag(
            "auth",
            alolite_common::logger::LogLevel::Warn,
            &format!("Lỗi lưu session.json: {e}"),
        );
    } else {
        alolite_common::logger::log_tag(
            "auth",
            alolite_common::logger::LogLevel::Info,
            &format!(
                "Đã lưu phiên vào {} (tự động khôi phục cho các lần chạy sau)",
                s.paths.session_file().display()
            ),
        );
    }

    Ok(crate::wire::ActionAck::ok())
}
