use std::sync::Arc;

use super::super::lifecycle::AtomicFlagGuard;
use super::{fetch_avatar_data_url, CoreEngine};
use crate::core::events::{CoreEvent, CoreImageData};
use alolite_protocol::auth::{login, qr};
use alolite_protocol::messaging::polling::PollState;

impl CoreEngine {
    async fn finalize_authenticated_login(
        self: &Arc<Self>,
        info_ctx: &'static str,
        profile_ctx: &'static str,
        device_ctx: &'static str,
        session_ctx: &'static str,
        fallback_avatar_url: Option<&str>,
    ) -> bool {
        let (_probe, entry_guard) = self.capture_auth_rpc_probe();
        if !self.fetch_and_apply_login_info_unlocked(info_ctx).await {
            self.emit_login_failed_if_pending(
                &entry_guard,
                "Đăng nhập thất bại: Không lấy được thông tin phiên từ máy chủ Zalo.",
            );
            return false;
        }
        let Some(s_clone) = self
            .sync_profile_me_unlocked(profile_ctx, fallback_avatar_url)
            .await
        else {
            self.emit_login_failed_if_pending(
                &entry_guard,
                "Đăng nhập thất bại: Không nhận được khóa phiên từ máy chủ Zalo.",
            );
            return false;
        };
        self.persist_device_identity_snapshot(s_clone.clone(), device_ctx)
            .await;
        let _ = self
            .persist_session_snapshot(s_clone.clone(), session_ctx, true)
            .await;
        self.finish_authenticated_bootstrap(s_clone).await;
        true
    }

    pub async fn request_qr(self: &Arc<Self>) {
        self.abort_qr_task().await;
        let engine = Arc::clone(self);
        let handle = tokio::spawn(async move {
            engine.set_session_verified(false);
            {
                let mut s = engine.lock_session();
                // A valid session must survive a QR refresh; only clear leftover credentials
                // when there is nothing to preserve.
                if !s.has_live_credentials() || s.is_expired_marked() {
                    s.logout();
                }
            }
            {
                let mut ps = engine.poll_state.lock().await;
                *ps = PollState::default();
            }
            engine.fetch_and_apply_server_info_unlocked().await;
            engine.emit(CoreEvent::StatusUpdate("Đang xin mã QR mới…".into()));

            const MAX_QR_REJECT_RELOADS: u32 = 5;
            let mut reject_reloads = 0u32;

            loop {
                let (s_snap, qr_guard) = engine.capture_auth_rpc_probe();
                match qr::request_qr(&s_snap, "vi").await {
                    Ok(mut q) => {
                        let q_for_decode = q.clone();
                        let engine_for_qr = Arc::clone(&engine);
                        let emitted = tokio::task::spawn_blocking(move || {
                            let Ok((w, h, pixels)) = q_for_decode.rgba() else {
                                return false;
                            };
                            engine_for_qr.emit(CoreEvent::QrReady {
                                qr_login: q_for_decode,
                                qr_image: CoreImageData {
                                    width: w,
                                    height: h,
                                    rgba: pixels,
                                },
                            });
                            true
                        })
                        .await
                        .unwrap_or(false);
                        if !emitted {
                            engine.emit(CoreEvent::LoginFailed(
                                "Máy chủ Zalo không trả về dữ liệu mã QR".into(),
                            ));
                            break;
                        }

                        let scan_res = qr::wait_for_scan_with(&s_snap, &mut q, |next_q| {
                            let q_next = next_q.clone();
                            let engine_next = Arc::clone(&engine);
                            tokio::task::spawn_blocking(move || {
                                if let Ok((w, h, pixels)) = q_next.rgba() {
                                    engine_next.emit(CoreEvent::QrReady {
                                        qr_login: q_next,
                                        qr_image: CoreImageData {
                                            width: w,
                                            height: h,
                                            rgba: pixels,
                                        },
                                    });
                                }
                            });
                        })
                        .await;
                        let Ok(scanned) = scan_res else {
                            if let Err(e) = scan_res {
                                engine.emit(CoreEvent::QrExpired {
                                    message: format!("Mã QR đã hết hạn ({e})"),
                                    reason: crate::core::events::AuthFailureReason::Expired,
                                });
                            }
                            break;
                        };
                        let scanned_avatar_url = scanned.avatar.clone();
                        let scanned_avatar_display = match scanned_avatar_url.as_deref() {
                            Some(u) => fetch_avatar_data_url(&s_snap, u)
                                .await
                                .or_else(|| Some(u.to_string())),
                            None => None,
                        };
                        engine.emit(CoreEvent::QrScanned {
                            name: scanned.display_name,
                            avatar: scanned_avatar_display,
                        });

                        match qr::confirm(&s_snap, &q).await {
                            Ok(confirmed) => {
                                let Some(confirmed_snap) = ({
                                    let mut s = engine.lock_session();
                                    if !qr_guard.matches(&engine, &s) {
                                        None
                                    } else {
                                        confirmed.apply_to_session(&mut s, &q);
                                        Some(s.clone())
                                    }
                                }) else {
                                    break;
                                };
                                let _ = engine
                                    .persist_session_snapshot(
                                        confirmed_snap,
                                        "save confirmed session",
                                        true,
                                    )
                                    .await;

                                let _ = engine
                                    .finalize_authenticated_login(
                                        "fetch login info after QR",
                                        "sync profile after QR",
                                        "save device identity after QR",
                                        "save session after QR sync",
                                        scanned_avatar_url.as_deref(),
                                    )
                                    .await;
                                break;
                            }
                            Err(e) => {
                                if engine.handle_qr_confirm_error(
                                    e,
                                    &mut reject_reloads,
                                    MAX_QR_REJECT_RELOADS,
                                ) {
                                    continue;
                                }
                                break;
                            }
                        }
                    }
                    Err(e) => {
                        engine.emit(CoreEvent::LoginFailed(e.to_string()));
                        break;
                    }
                }
            }
        });
        let mut guard = self.current_qr_task.lock().await;
        *guard = Some(handle);
    }

    fn handle_qr_confirm_error(
        &self,
        e: anyhow::Error,
        reject_reloads: &mut u32,
        max_reject_reloads: u32,
    ) -> bool {
        if let Some(qr::QrConfirmError::Rejected(msg)) = e.downcast_ref::<qr::QrConfirmError>() {
            if *reject_reloads < max_reject_reloads {
                *reject_reloads += 1;
                self.emit(CoreEvent::StatusUpdate(
                    "Bạn đã từ chối đăng nhập — đang tạo mã QR mới…".into(),
                ));
                return true;
            }
            self.emit(CoreEvent::QrExpired {
                message: if msg.is_empty() {
                    "Bạn đã từ chối đăng nhập".into()
                } else {
                    msg.clone()
                },
                reason: crate::core::events::AuthFailureReason::Rejected,
            });
        } else {
            let raw = e.to_string();
            let reason = match crate::core::events::AuthFailureReason::classify(&raw) {
                crate::core::events::AuthFailureReason::Unknown => {
                    crate::core::events::AuthFailureReason::Expired
                }
                classified => classified,
            };
            self.emit(CoreEvent::QrExpired {
                message: format!("Xác nhận trên điện thoại thất bại: {e}"),
                reason,
            });
        }
        false
    }

    pub async fn login_password(
        self: &Arc<Self>,
        phone: String,
        pass: String,
        captcha_token: Option<String>,
        captcha_answer: Option<String>,
    ) {
        // Two overlapping logins invalidate each other server-side: the last token wins while
        // the first one keeps any state it already applied. Serialise them.
        let Some(_login_guard) = AtomicFlagGuard::try_acquire(&self.login_in_flight) else {
            alolite_common::logger::log_error(
                "core::login_password",
                "bỏ qua yêu cầu đăng nhập trùng khi lần trước chưa xong",
            );
            return;
        };
        self.login_password_inner(phone, pass, captcha_token, captcha_answer)
            .await;
    }

    async fn login_password_inner(
        self: &Arc<Self>,
        phone: String,
        pass: String,
        captcha_token: Option<String>,
        captcha_answer: Option<String>,
    ) {
        self.emit(CoreEvent::StatusUpdate("Đang xác thực tài khoản…".into()));
        let (s_probe, guard) = self.capture_auth_rpc_probe();
        match login::login_by_password_rpc(
            &s_probe,
            &phone,
            &pass,
            "VN",
            captcha_token.as_deref(),
            captcha_answer.as_deref(),
        )
        .await
        {
            Ok(login::LoginPasswordRpcOutcome::Success { config, .. }) => {
                if !self.apply_login_password_guarded(&guard, config.as_deref()) {
                    return;
                }
                let _ = self
                    .finalize_authenticated_login(
                        "fetch login info after password",
                        "sync profile after password",
                        "save device identity after password",
                        "save session after password",
                        None,
                    )
                    .await;
            }
            Ok(login::LoginPasswordRpcOutcome::CaptchaRequired(challenge)) => {
                self.emit(CoreEvent::CaptchaRequired(challenge));
            }
            Err(e) => {
                self.emit(CoreEvent::LoginFailed(e.to_string()));
            }
        }
    }

    pub async fn refresh_captcha(self: &Arc<Self>) {
        let s = self.session_snapshot();
        match login::get_login_captcha(&s).await {
            Ok(challenge) => {
                self.emit(CoreEvent::CaptchaRequired(challenge));
            }
            Err(e) => {
                self.emit(CoreEvent::LoginFailed(format!("Lỗi làm mới captcha: {e}")));
            }
        }
    }
}
