//! Mobile backup and Sync v2 control event handling.

use std::sync::Arc;

use anyhow::Result;

use super::super::lifecycle::wait_cancelled;
use super::super::store_handle::StoreHandle;
use super::super::CoreEngine;
use crate::core::events::CoreEvent;
use alolite_protocol::session::Session;
use alolite_protocol::social::groups::resolve_thread_names;
use alolite_protocol::sync::{
    clean_sync, fetch_mobile_backup_container, fetch_sync_v2_messages, fetch_sync_v2_meta,
    resolve_znoise_ids, MobileSyncControlEvent, SyncState,
};
use alolite_storage::{extract_conv_archives_from_entries, MessageStore};

fn format_sync_container_error_vi(err: &anyhow::Error) -> String {
    match err
        .downcast_ref::<alolite_common::error::TypedCoreError>()
        .and_then(|t| t.reason)
    {
        Some(alolite_common::error::CoreErrorReason::SyncKeysMissing) => {
            "Không tìm thấy khóa RSA cho phiên đồng bộ hiện tại".to_string()
        }
        Some(alolite_common::error::CoreErrorReason::SyncContainerDecompressFailed) => {
            "Không thể giải nén gói dữ liệu đồng bộ".to_string()
        }
        Some(alolite_common::error::CoreErrorReason::SyncChunkDecodeFailed) => {
            "Không thể giải mã cấu trúc dữ liệu đồng bộ".to_string()
        }
        _ => err.to_string(),
    }
}

async fn compose_import_mobile_backup(
    s: &Session,
    sync_state: &SyncState,
    store: &StoreHandle,
    epoch: u64,
    url: &str,
    encrypted_key: &str,
    raw_uid: Option<i64>,
) -> Result<usize> {
    let downloaded = fetch_mobile_backup_container(s, sync_state, url, encrypted_key).await?;
    let (conv_archives, all_fids, all_gids) = tokio::task::spawn_blocking(move || {
        extract_conv_archives_from_entries(downloaded.entries, raw_uid)
    })
    .await??;
    let (fid_map, gid_map) = resolve_znoise_ids(s, &all_fids, &all_gids)
        .await
        .unwrap_or_default();
    let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
    let my_name = s
        .login
        .as_ref()
        .map(|l| l.display_name.clone())
        .unwrap_or_else(|| "Tôi".into());
    let (total_imported, mut hydrated_threads) = store
        .commit_mobile_backup_for(
            &uin,
            epoch,
            my_name,
            conv_archives,
            fid_map,
            gid_map,
            raw_uid,
        )
        .await?;
    resolve_thread_names(s, &mut hydrated_threads).await;
    store
        .persist_resolved_names_for(&uin, epoch, hydrated_threads)
        .await?;
    if let Err(err) = clean_sync(s, &downloaded.pub_key_b64).await {
        alolite_common::logger::log_error("sync", &format!("clean_sync mobile backup: {err}"));
    }
    if store.matches_account_epoch(&uin, epoch) {
        sync_state.set_latest_mobile_temp_key("");
        sync_state.clear_sync_keys();
    }
    Ok(total_imported)
}

async fn compose_import_sync_v2_messages(
    s: &Session,
    sync_state: &SyncState,
    store: &StoreHandle,
    epoch: u64,
    url: &str,
) -> Result<usize> {
    let partitions = fetch_sync_v2_messages(s, url).await?;
    let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
    let my_name = s
        .login
        .as_ref()
        .map(|l| l.display_name.clone())
        .unwrap_or_else(|| "Tôi".into());
    let count = store
        .commit_sync_v2_messages_for(&uin, epoch, my_name, partitions)
        .await?;
    if store.matches_account_epoch(&uin, epoch) {
        if let Some(pub_k) = sync_state.get_sync_public_key() {
            if let Err(err) = clean_sync(s, &pub_k).await {
                alolite_common::logger::log_error("sync", &format!("clean_sync v2: {err}"));
            }
        }
    }
    Ok(count)
}

impl CoreEngine {
    pub(in crate::core::engine) async fn handle_sync_control_event(
        self: &Arc<Self>,
        s_snap: &Session,
        sync_ev: MobileSyncControlEvent,
    ) {
        match sync_ev {
            MobileSyncControlEvent::TransferAfterLogin { temp_key, imei } => {
                let imei_matches = imei.as_deref().is_none_or(|v| v == s_snap.imei);
                if imei_matches {
                    self.sync_state.set_latest_mobile_temp_key(&temp_key);
                    if !temp_key.is_empty() && self.sync_state.take_pending_auto_phone_sync() {
                        let engine = Arc::clone(self);
                        let mut account_rx = self.lifecycle.account_rx();
                        self.lifecycle.spawn_account(async move {
                            tokio::select! {
                                _ = wait_cancelled(&mut account_rx) => {}
                                _ = async move {
                                    let threads = engine.list_threads(MessageStore::PRELOAD_MSGS).await;
                                    engine.sync_phone_messages(threads, true).await;
                                } => {}
                            }
                        });
                    }
                } else {
                    alolite_common::logger::log_tag(
                        "sync",
                        alolite_common::logger::LogLevel::Debug,
                        "ignored transfer_after_login for different device imei",
                    );
                }
            }
            MobileSyncControlEvent::TransferError {
                error_code,
                error_msg,
                ..
            } => {
                self.sync_state.set_latest_mobile_temp_key("");
                let note = if error_msg.is_empty() {
                    format!("Đồng bộ thất bại trên điện thoại (mã {error_code})")
                } else {
                    format!("Đồng bộ thất bại trên điện thoại ({error_code}): {error_msg}")
                };
                self.sync_state
                    .set_last_mobile_sync_status(Some(note.clone()));
                self.sync_state.set_last_mobile_sync_stage(Some(
                    alolite_protocol::sync::PhoneSyncStage::Failed,
                ));
                self.emit(CoreEvent::StatusUpdate(note));
            }
            MobileSyncControlEvent::WaitingConfirmOnPhone { .. } => {
                let note = "Đang chờ bạn bấm 'Đồng bộ' trên màn hình Zalo điện thoại…".to_string();
                self.sync_state
                    .set_last_mobile_sync_status(Some(note.clone()));
                self.sync_state.set_last_mobile_sync_stage(Some(
                    alolite_protocol::sync::PhoneSyncStage::WaitingConfirmation,
                ));
                self.emit(CoreEvent::StatusUpdate(note));
            }
            MobileSyncControlEvent::MobileBusyRestoring => {
                let note = "Điện thoại đang bận sao lưu/khôi phục phiên trước — hãy mở Zalo trên điện thoại xác nhận hoặc thử lại sau ít phút".to_string();
                self.sync_state
                    .set_last_mobile_sync_status(Some(note.clone()));
                self.sync_state.set_last_mobile_sync_stage(Some(
                    alolite_protocol::sync::PhoneSyncStage::WaitingConfirmation,
                ));
                self.emit(CoreEvent::StatusUpdate(note));
            }
            MobileSyncControlEvent::UserConfirmed => {
                let note =
                    "Điện thoại đã xác nhận đồng bộ — đang nén và đóng gói tin nhắn…".to_string();
                self.sync_state
                    .set_last_mobile_sync_status(Some(note.clone()));
                self.sync_state.set_last_mobile_sync_stage(Some(
                    alolite_protocol::sync::PhoneSyncStage::Confirmed,
                ));
                self.emit(CoreEvent::StatusUpdate(note));
            }
            MobileSyncControlEvent::UserRejected => {
                let note = "Bạn đã từ chối yêu cầu đồng bộ tin nhắn trên điện thoại".to_string();
                self.sync_state
                    .set_last_mobile_sync_status(Some(note.clone()));
                self.sync_state.set_last_mobile_sync_stage(Some(
                    alolite_protocol::sync::PhoneSyncStage::Rejected,
                ));
                self.emit(CoreEvent::StatusUpdate(note));
            }
            MobileSyncControlEvent::BackupReady {
                url,
                file_name,
                encrypted_key,
                raw_uid,
                ..
            } => {
                let s_sync = s_snap.clone();
                let uin = s_sync
                    .login
                    .as_ref()
                    .map(|l| l.uin.clone())
                    .unwrap_or_default();
                let epoch = self.store.current_epoch();
                let engine = Arc::clone(self);
                let mut account_rx = self.lifecycle.account_rx();
                self.lifecycle.spawn_account(async move {
                    tokio::select! {
                        _ = wait_cancelled(&mut account_rx) => {}
                        _ = async move {
                    if !engine.store.matches_account_epoch(&uin, epoch) {
                        return;
                    }
                    let status_dl =
                        format!("Đang tải và giải mã gói đồng bộ tin nhắn ({file_name})…");
                    engine
                        .sync_state
                        .set_last_mobile_sync_status(Some(status_dl.clone()));
                    engine
                        .sync_state
                        .set_last_mobile_sync_stage(Some(alolite_protocol::sync::PhoneSyncStage::Downloading));
                    engine.emit(CoreEvent::StatusUpdate(status_dl));

                    match compose_import_mobile_backup(
                        &s_sync,
                        &engine.sync_state,
                        &engine.store,
                        epoch,
                        &url,
                        &encrypted_key,
                        raw_uid,
                    )
                    .await
                    {
                        Ok(count) => {
                            if !engine.store.matches_account_epoch(&uin, epoch) {
                                return;
                            }
                            engine.sync_state.add_mobile_imported_count(count);
                            let note =
                                format!("Đã đồng bộ thành công {count} tin nhắn từ điện thoại");
                            engine
                                .sync_state
                                .set_last_mobile_sync_status(Some(note.clone()));
                            engine
                                .sync_state
                                .set_last_mobile_sync_stage(Some(alolite_protocol::sync::PhoneSyncStage::Completed));
                            engine.emit(CoreEvent::StatusUpdate(note));
                            let threads = engine.store.load_cached_threads_for(&uin).await;
                            if engine.store.matches_account_epoch(&uin, epoch) {
                                engine.emit(CoreEvent::ThreadsUpdated(threads));
                            }
                        }
                        Err(e) => {
                            if !engine.store.matches_account_epoch(&uin, epoch) {
                                return;
                            }
                            let detail = format_sync_container_error_vi(&e);
                            let err_note =
                                format!("Không thể giải mã gói đồng bộ ({file_name}): {detail}");
                            engine
                                .sync_state
                                .set_last_mobile_sync_status(Some(err_note.clone()));
                            engine
                                .sync_state
                                .set_last_mobile_sync_stage(Some(alolite_protocol::sync::PhoneSyncStage::Failed));
                            engine.emit(CoreEvent::StatusUpdate(err_note));
                        }
                    }
                        } => {}
                    }
                });
            }
            MobileSyncControlEvent::SyncV2Batch {
                url,
                sync_id,
                batch_type,
                ..
            } => {
                let s_sync = s_snap.clone();
                let uin = s_sync
                    .login
                    .as_ref()
                    .map(|l| l.uin.clone())
                    .unwrap_or_default();
                let epoch = self.store.current_epoch();
                let engine = Arc::clone(self);
                let mut account_rx = self.lifecycle.account_rx();
                self.lifecycle.spawn_account(async move {
                    tokio::select! {
                        _ = wait_cancelled(&mut account_rx) => {}
                        _ = async move {
                    if !engine.store.matches_account_epoch(&uin, epoch) {
                        return;
                    }
                    if batch_type == 2 {
                        let note =
                            "Đang giải mã thông tin phiên đồng bộ từ điện thoại…".to_string();
                        engine
                            .sync_state
                            .set_last_mobile_sync_status(Some(note.clone()));
                        engine.sync_state.set_last_mobile_sync_stage(Some(
                            alolite_protocol::sync::PhoneSyncStage::Decrypting,
                        ));
                        engine.emit(CoreEvent::StatusUpdate(note));
                        if let Err(err) = fetch_sync_v2_meta(&s_sync, &url).await {
                            alolite_common::logger::log_error("sync", &format!("fetch_sync_v2_meta: {err}"));
                        }
                    } else if batch_type == 1 {
                        let note = "Đang tải và giải mã gói tin nhắn từ điện thoại…".to_string();
                        engine
                            .sync_state
                            .set_last_mobile_sync_status(Some(note.clone()));
                        engine.sync_state.set_last_mobile_sync_stage(Some(
                            alolite_protocol::sync::PhoneSyncStage::Downloading,
                        ));
                        engine.emit(CoreEvent::StatusUpdate(note));

                        match compose_import_sync_v2_messages(
                            &s_sync,
                            &engine.sync_state,
                            &engine.store,
                            epoch,
                            &url,
                        )
                        .await
                        {
                            Ok(count) => {
                                if !engine.store.matches_account_epoch(&uin, epoch) {
                                    return;
                                }
                                engine.sync_state.add_mobile_imported_count(count);
                                let fin =
                                    format!("Đã đồng bộ thành công {count} tin nhắn từ điện thoại");
                                engine
                                    .sync_state
                                    .set_last_mobile_sync_status(Some(fin.clone()));
                                engine.sync_state.set_last_mobile_sync_stage(Some(
                                    alolite_protocol::sync::PhoneSyncStage::Completed,
                                ));
                                engine.emit(CoreEvent::StatusUpdate(fin));
                                let threads = engine.store.load_cached_threads_for(&uin).await;
                                if engine.store.matches_account_epoch(&uin, epoch) {
                                    engine.emit(CoreEvent::ThreadsUpdated(threads));
                                }
                            }
                            Err(e) => {
                                if !engine.store.matches_account_epoch(&uin, epoch) {
                                    return;
                                }
                                let detail = format_sync_container_error_vi(&e);
                                let err = format!("Lỗi giải mã tin nhắn Sync v2 ({sync_id}): {detail}");
                                engine
                                    .sync_state
                                    .set_last_mobile_sync_status(Some(err.clone()));
                                engine.sync_state.set_last_mobile_sync_stage(Some(
                                    alolite_protocol::sync::PhoneSyncStage::Failed,
                                ));
                                engine.emit(CoreEvent::StatusUpdate(err));
                            }
                        }
                    }
                        } => {}
                    }
                });
            }
        }
    }
}
