use std::sync::atomic::Ordering;
use std::time::Duration;

use anyhow::Result;

use super::controls::{cancel_phone_sync, request_phone_sync_with_temp_key};
use super::history::PAGE;
use super::{next_cursor, PhoneSyncStage, SyncState};
use crate::messaging::polling::{
    get_chat_from_polling, get_cloud_messages, get_last_msgs, PollState,
};
use crate::messaging::threads::{deduplicate_threads, Thread};
use crate::session::Session;
use crate::social::groups::resolve_thread_names;
use crate::wire::{require_login, ActionAck};
use alolite_common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};

pub(crate) fn validate_phone_sync_ack(ack: &ActionAck) -> Result<()> {
    if let Some(code) = ack.error_code {
        let msg = ack
            .error_message
            .as_deref()
            .unwrap_or("unknown server error");
        let user_hint = match code {
            600 | -102 => {
                format!("Phiên đăng nhập đã hết hạn (mã {code}), vui lòng đăng nhập lại. ({msg})")
            }
            429 => "Thao tác quá nhanh (mã 429), vui lòng thử lại sau.".to_string(),
            _ => format!("Máy chủ từ chối yêu cầu đồng bộ (mã {code}: {msg})."),
        };
        return Err(anyhow::anyhow!("{user_hint}"));
    }
    Ok(())
}

pub(crate) fn should_retry_with_empty_temp_key(
    status: &str,
    sent_temp_key: &str,
    already_retried: bool,
) -> bool {
    !already_retried
        && !sent_temp_key.is_empty()
        && status.to_ascii_lowercase().contains("temp key is wrong")
}

#[derive(Debug, Clone)]
pub struct PhoneFetchOutcome {
    pub before_total: usize,
    pub cancelled: bool,
}

pub async fn fetch_phone_messages<F>(
    s: &Session,
    sync_state: &SyncState,
    poll_state: &tokio::sync::Mutex<PollState>,
    threads: &mut Vec<Thread>,
    send_phone_prompt: bool,
    mut on_progress: F,
) -> Result<PhoneFetchOutcome>
where
    F: FnMut(f32, PhoneSyncStage, String),
{
    require_login(s)?;
    let pub_key = sync_state.generate_sync_public_key();
    let before_total: usize = threads.iter().map(|t| t.messages.len()).sum();

    if send_phone_prompt {
        let mut temp_key = sync_state.latest_mobile_temp_key();
        let mut retried_empty_temp_key = false;
        let mut confirmed = false;

        'prompt_attempt: loop {
            sync_state.set_last_mobile_sync_status(None);
            sync_state.set_last_mobile_sync_stage(None);
            if retried_empty_temp_key {
                on_progress(
                    0.08,
                    PhoneSyncStage::WaitingConfirmation,
                    "Đang gửi lại yêu cầu xác nhận…".to_string(),
                );
            } else {
                on_progress(
                    0.05,
                    PhoneSyncStage::WaitingConfirmation,
                    "Đang gửi yêu cầu tới Zalo điện thoại…".to_string(),
                );
            }
            match request_phone_sync_with_temp_key(s, &pub_key, &temp_key).await {
                Ok(ack) => {
                    alolite_common::logger::log_tag(
                        "sync",
                        alolite_common::logger::LogLevel::Debug,
                        &format!(
                            "pull_mobile_msg response: temp_key_present={}, error_code={:?}",
                            !temp_key.is_empty(),
                            ack.error_code
                        ),
                    );
                    if let Err(e) = validate_phone_sync_ack(&ack) {
                        alolite_common::logger::log_tag(
                            "sync",
                            alolite_common::logger::LogLevel::Warn,
                            &format!("pull_mobile_msg failed: {e}"),
                        );
                        on_progress(
                            1.0,
                            PhoneSyncStage::Failed,
                            "Không thể gửi yêu cầu đồng bộ tới điện thoại. Vui lòng thử lại hoặc kiểm tra phiên đăng nhập.".to_string(),
                        );
                        return Err(e);
                    }
                }
                Err(e) => {
                    alolite_common::logger::log_tag(
                        "sync",
                        alolite_common::logger::LogLevel::Warn,
                        &format!("pull_mobile_msg failed: {e}"),
                    );
                    on_progress(
                        1.0,
                        PhoneSyncStage::Failed,
                        "Không thể gửi yêu cầu đồng bộ tới điện thoại. Vui lòng thử lại hoặc kiểm tra phiên đăng nhập.".to_string(),
                    );
                    return Err(e);
                }
            }
            let deadline = std::time::Instant::now() + Duration::from_secs(90);
            while std::time::Instant::now() < deadline {
                if sync_state.phone_cancel.load(Ordering::Relaxed) {
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "best-effort phone sync cancellation signal"
                    )]
                    let _ = cancel_phone_sync(s, &pub_key).await;
                    return Ok(PhoneFetchOutcome {
                        before_total,
                        cancelled: true,
                    });
                }
                if let Some(st) = sync_state.last_mobile_sync_status() {
                    let stage = sync_state
                        .last_mobile_sync_stage()
                        .unwrap_or(PhoneSyncStage::WaitingConfirmation);
                    if matches!(
                        stage,
                        PhoneSyncStage::Confirmed
                            | PhoneSyncStage::Compressing
                            | PhoneSyncStage::Uploading
                            | PhoneSyncStage::Downloading
                            | PhoneSyncStage::Decrypting
                            | PhoneSyncStage::Completed
                    ) {
                        confirmed = true;
                        on_progress(0.25, stage, st);
                        break 'prompt_attempt;
                    } else if stage == PhoneSyncStage::Rejected {
                        on_progress(1.0, PhoneSyncStage::Rejected, st);
                        return Ok(PhoneFetchOutcome {
                            before_total,
                            cancelled: true,
                        });
                    } else if should_retry_with_empty_temp_key(
                        &st,
                        &temp_key,
                        retried_empty_temp_key,
                    ) {
                        alolite_common::logger::log_tag(
                            "sync",
                            alolite_common::logger::LogLevel::Warn,
                            "stale temp_key rejected by phone, retrying pull_mobile_msg with empty temp_key",
                        );
                        retried_empty_temp_key = true;
                        temp_key.clear();
                        sync_state.set_latest_mobile_temp_key("");
                        sync_state.set_last_mobile_sync_status(None);
                        sync_state.set_last_mobile_sync_stage(None);
                        continue 'prompt_attempt;
                    } else if stage == PhoneSyncStage::Failed {
                        on_progress(1.0, PhoneSyncStage::Failed, st.clone());
                        return Err(anyhow::anyhow!("{st}"));
                    } else {
                        on_progress(0.12, stage, st);
                    }
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            break 'prompt_attempt;
        }

        if confirmed {
            let finish_deadline = std::time::Instant::now() + Duration::from_secs(180);
            while std::time::Instant::now() < finish_deadline {
                if sync_state.phone_cancel.load(Ordering::Relaxed) {
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "best-effort phone sync cancellation signal"
                    )]
                    let _ = cancel_phone_sync(s, &pub_key).await;
                    return Ok(PhoneFetchOutcome {
                        before_total,
                        cancelled: true,
                    });
                }
                if let Some(st) = sync_state.last_mobile_sync_status() {
                    let stage = sync_state
                        .last_mobile_sync_stage()
                        .unwrap_or(PhoneSyncStage::Downloading);
                    if matches!(stage, PhoneSyncStage::Completed | PhoneSyncStage::Failed) {
                        on_progress(0.45, stage, st);
                        break;
                    } else {
                        on_progress(0.35, stage, st);
                    }
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        } else {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort phone sync cancellation signal"
            )]
            let _ = cancel_phone_sync(s, &pub_key).await;
            return Err(TypedCoreError::with_reason(
                CoreErrorCode::Network,
                CoreErrorReason::PhoneSyncConfirmationTimeout,
                "timed out waiting for phone sync confirmation (90s)",
            )
            .into());
        }
    }

    let (queue_base, queue_span, threads_base, threads_span, cloud_base, cloud_span) =
        if send_phone_prompt {
            (0.48_f32, 0.10_f32, 0.60_f32, 0.15_f32, 0.75_f32, 0.20_f32)
        } else {
            (0.10_f32, 0.20_f32, 0.35_f32, 0.25_f32, 0.60_f32, 0.35_f32)
        };

    on_progress(
        queue_base,
        PhoneSyncStage::FetchingQueue,
        "Đang nhận tin nhắn hàng đợi…".to_string(),
    );
    for batch_idx in 0..5 {
        if sync_state.phone_cancel.load(Ordering::Relaxed) {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort phone sync cancellation signal"
            )]
            let _ = cancel_phone_sync(s, &pub_key).await;
            return Ok(PhoneFetchOutcome {
                before_total,
                cancelled: true,
            });
        }
        let lp_res = {
            let mut ps = poll_state.lock().await;
            get_chat_from_polling(s, &mut ps).await
        };
        let Ok(batch) = lp_res else {
            break;
        };
        batch.merge_into(threads);
        batch.merge_read_points_into(threads);
        on_progress(
            queue_base + ((batch_idx as f32 + 1.0) / 5.0) * queue_span,
            PhoneSyncStage::FetchingQueue,
            format!("Đang nhận lô hàng đợi #{}…", batch_idx + 1),
        );
        if !batch.more && !batch.has_reset {
            break;
        }
    }

    on_progress(
        threads_base,
        PhoneSyncStage::SyncingThreads,
        "Đang đồng bộ hội thoại…".to_string(),
    );
    if let Ok(preview_batch) = get_last_msgs(s, &[]).await {
        preview_batch.merge_into(threads);
    }
    let known_ids: Vec<String> = threads
        .iter()
        .filter(|t| !t.id.is_empty())
        .map(|t| {
            if t.is_group && !t.id.starts_with('g') && !t.id.starts_with("group_") {
                format!("g{}", t.id)
            } else {
                t.id.clone()
            }
        })
        .collect();
    let chunks: Vec<&[String]> = known_ids.chunks(25).collect();
    let total_chunks = chunks.len().max(1);
    for (idx, chunk) in chunks.into_iter().enumerate() {
        if sync_state.phone_cancel.load(Ordering::Relaxed) {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort phone sync cancellation signal"
            )]
            let _ = cancel_phone_sync(s, &pub_key).await;
            break;
        }
        if let Ok(preview_batch) = get_last_msgs(s, chunk).await {
            preview_batch.merge_into(threads);
        }
        let frac = threads_base + threads_span * ((idx + 1) as f32 / total_chunks as f32);
        on_progress(
            frac,
            PhoneSyncStage::SyncingThreads,
            format!("Đang đồng bộ hội thoại ({}/{total_chunks})…", idx + 1),
        );
        tokio::time::sleep(Duration::from_millis(120)).await;
    }

    let send2me_id = s
        .login
        .as_ref()
        .map(|l| l.send2me_id.clone())
        .unwrap_or_default();
    let cm_targets: Vec<usize> = threads
        .iter()
        .enumerate()
        .filter(|(_, t)| {
            !t.id.is_empty()
                && (t.is_group
                    || t.name.contains("Cloud của tôi")
                    || (!send2me_id.is_empty() && t.id == send2me_id))
        })
        .map(|(i, _)| i)
        .collect();
    let total_cm = cm_targets.len().max(1);
    for (pos, tidx) in cm_targets.into_iter().enumerate() {
        if sync_state.phone_cancel.load(Ordering::Relaxed) {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort phone sync cancellation signal"
            )]
            let _ = cancel_phone_sync(s, &pub_key).await;
            break;
        }
        let (tid, tname) = {
            let t = &threads[tidx];
            (t.id.clone(), t.name.clone())
        };
        let frac = cloud_base + cloud_span * ((pos + 1) as f32 / total_cm as f32);
        on_progress(
            frac,
            PhoneSyncStage::SyncingThreads,
            format!("Đang đồng bộ: {tname} ({}/{total_cm})…", pos + 1),
        );
        if let Ok(cm_page) = get_cloud_messages(s, &tid, "0", false, PAGE).await {
            cm_page.merge_into_thread(&mut threads[tidx]);
        }
        if let Some(oldest) = next_cursor(&threads[tidx], "") {
            if let Ok(old_page) = get_cloud_messages(s, &tid, &oldest, true, PAGE).await {
                old_page.merge_into_thread(&mut threads[tidx]);
            }
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }

    on_progress(
        0.96,
        PhoneSyncStage::SavingHistory,
        "Đang lưu lịch sử tin nhắn…".to_string(),
    );
    resolve_thread_names(s, threads).await;
    deduplicate_threads(threads, None);

    Ok(PhoneFetchOutcome {
        before_total,
        cancelled: false,
    })
}

pub fn format_phone_sync_final_message(
    sync_state: &SyncState,
    added: usize,
    active_threads: usize,
) -> String {
    if let Some(phone_note) = sync_state.last_mobile_sync_status() {
        if sync_state.last_mobile_sync_stage() == Some(PhoneSyncStage::Completed) {
            phone_note
        } else if added > 0 {
            format!(
                "{phone_note} · Đã nạp +{added} tin nhắn Cloud/Nhóm ({active_threads} hội thoại)"
            )
        } else {
            "Điện thoại chưa gửi tin nhắn 1-1. Bạn hãy mở Zalo trên điện thoại bấm 'Đồng bộ ngay', hoặc dùng tính năng 'Nhập file sao lưu' bên dưới.".to_string()
        }
    } else if added > 0 {
        format!("Đã nạp +{added} tin nhắn Cloud/Nhóm ({active_threads} hội thoại)")
    } else {
        "Chưa có tin nhắn mới nào từ điện thoại. Hãy mở Zalo trên điện thoại bấm 'Đồng bộ ngay' hoặc nhập từ file sao lưu (.db / .json).".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_phone_sync_ack_when_error_code_is_zero() {
        let ack = ActionAck::from_wire(&serde_json::json!({
            "error_code": 0,
            "error_message": "Successful."
        }));
        assert!(validate_phone_sync_ack(&ack).is_ok());
    }

    #[test]
    fn validate_phone_sync_ack_when_server_returns_error_code() {
        let ack = ActionAck::from_wire(&serde_json::json!({
            "error_code": 18022,
            "error_message": "Invalid Signature"
        }));
        let err = validate_phone_sync_ack(&ack).unwrap_err().to_string();
        assert!(err.contains("18022"), "unexpected error: {err}");

        let expired = ActionAck::from_wire(&serde_json::json!({ "error_code": -102 }));
        assert!(validate_phone_sync_ack(&expired)
            .unwrap_err()
            .to_string()
            .contains("-102"));

        let rate_limited = ActionAck::from_wire(&serde_json::json!({ "error_code": 429 }));
        assert!(validate_phone_sync_ack(&rate_limited)
            .unwrap_err()
            .to_string()
            .contains("429"));
    }

    #[test]
    fn should_retry_with_empty_temp_key_only_once_for_non_empty_stale_key() {
        assert!(should_retry_with_empty_temp_key(
            "Đồng bộ thất bại trên điện thoại (-1): Temp key is wrong!",
            "stale-tk",
            false
        ));
        assert!(!should_retry_with_empty_temp_key(
            "Đồng bộ thất bại trên điện thoại (-1): Temp key is wrong!",
            "stale-tk",
            true
        ));
        assert!(!should_retry_with_empty_temp_key(
            "Đồng bộ thất bại trên điện thoại (-1): Temp key is wrong!",
            "",
            false
        ));
        assert!(!should_retry_with_empty_temp_key(
            "Đồng bộ thất bại trên điện thoại (-2): Network error",
            "stale-tk",
            false
        ));
    }
}
