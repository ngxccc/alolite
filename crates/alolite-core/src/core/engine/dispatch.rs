use std::path::PathBuf;
use std::sync::Arc;

use super::CoreEngine;
use crate::core::ipc::{CoreCommand, CoreErrorDto};
use crate::storage::MessageStore;

fn hash_hidden_pin(pin: &str) -> String {
    use md5::{Digest, Md5};
    let mut hasher = Md5::new();
    hasher.update(pin.as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl CoreEngine {
    async fn require_authenticated(&self) -> Result<(), CoreErrorDto> {
        let has_creds = self.lock_session().has_live_credentials();
        if has_creds {
            Ok(())
        } else {
            Err(CoreErrorDto::not_logged_in())
        }
    }

    pub async fn dispatch_command(self: &Arc<Self>, cmd: CoreCommand) -> Result<(), CoreErrorDto> {
        match cmd {
            CoreCommand::RequestQr => self.request_qr().await,
            CoreCommand::LoginPassword {
                phone,
                pass,
                captcha_token,
                captcha_answer,
            } => {
                self.login_password(phone, pass, captcha_token, captcha_answer)
                    .await;
            }
            CoreCommand::RefreshCaptcha => self.refresh_captcha().await,
            CoreCommand::Logout => self.logout().await,
            CoreCommand::SwitchAccount { target_uin } => self.switch_account(&target_uin).await,
            CoreCommand::AddNewAccount => self.add_new_account().await,
            CoreCommand::DeleteSavedAccount { uin } => {
                self.delete_saved_account(&uin)
                    .await
                    .map_err(CoreErrorDto::from_error)?;
            }
            CoreCommand::WipeLocalData => self.wipe_local_data().await,
            CoreCommand::RefreshThreads { manual } => {
                self.require_authenticated().await?;
                self.refresh_threads(manual).await;
            }
            CoreCommand::LoadGroupHistory {
                group_id,
                is_group,
                have,
                fetch_older_cloud,
                before_ts,
                before_msg_id,
                limit,
            } => {
                self.require_authenticated().await?;
                self.load_group_history(
                    group_id,
                    is_group,
                    have,
                    fetch_older_cloud,
                    before_ts,
                    before_msg_id,
                    limit,
                )
                .await;
            }
            CoreCommand::SyncHistory { threads } => {
                self.require_authenticated().await?;
                self.sync_history(threads).await;
            }
            CoreCommand::CancelCloudSync => self.cancel_cloud_sync(),
            CoreCommand::SyncPhoneMessages { send_phone_prompt } => {
                self.require_authenticated().await?;
                let threads = self.list_threads(MessageStore::PRELOAD_MSGS).await;
                self.sync_phone_messages(threads, send_phone_prompt).await;
            }
            CoreCommand::CancelPhoneSync => self.cancel_phone_sync(),
            CoreCommand::SendMessage {
                to_id,
                text,
                is_group,
                mentions,
            } => {
                self.require_authenticated().await?;
                self.send_message_or_link(to_id, text, is_group, mentions)
                    .await;
            }
            CoreCommand::SendQuote {
                to_id,
                text,
                quoted,
                is_group,
                mentions,
            } => {
                self.require_authenticated().await?;
                self.send_quote(to_id, text, quoted, is_group, mentions)
                    .await;
            }
            CoreCommand::ForwardMessage {
                target_id,
                target_is_group,
                msg,
            } => {
                self.require_authenticated().await?;
                self.forward_message(target_id, target_is_group, msg).await;
            }
            CoreCommand::ReactMessage {
                to_id,
                is_group,
                msg,
                reaction,
            } => {
                self.require_authenticated().await?;
                self.react(to_id, is_group, msg, reaction).await;
            }
            CoreCommand::DeleteForMe {
                to_id,
                is_group,
                msg,
            } => {
                self.require_authenticated().await?;
                self.delete_for_me(to_id, is_group, msg).await;
            }
            CoreCommand::RecallMessage {
                to_id,
                is_group,
                msg,
            } => {
                self.require_authenticated().await?;
                self.recall_message(to_id, is_group, msg).await;
            }
            CoreCommand::SendSticker {
                to_id,
                sticker_id,
                cate_id,
                sticker_type,
                is_group,
            } => {
                self.require_authenticated().await?;
                self.send_sticker(to_id, sticker_id, cate_id, sticker_type, is_group)
                    .await;
            }
            CoreCommand::SendGif {
                to_id,
                gif,
                is_group,
            } => {
                self.require_authenticated().await?;
                self.send_gif(to_id, gif, is_group).await;
            }
            CoreCommand::SendAttachmentFile {
                to_id,
                is_group,
                path,
                caption,
            } => {
                self.require_authenticated().await?;
                self.send_attachment_file(to_id, is_group, PathBuf::from(path), caption)
                    .await;
            }
            CoreCommand::SendAttachmentBytes {
                to_id,
                is_group,
                file_name,
                bytes,
                caption,
            } => {
                self.require_authenticated().await?;
                self.send_attachment_bytes(to_id, is_group, file_name, bytes, caption)
                    .await;
            }
            CoreCommand::FetchStickerStore => self.fetch_sticker_store().await,
            CoreCommand::FetchOwnedStickerPacks => self.fetch_owned_sticker_packs().await,
            CoreCommand::FetchStickerPack { cate_id, name } => {
                self.fetch_sticker_pack(cate_id, name).await;
            }
            CoreCommand::SearchStickers { keyword } => self.search_stickers(keyword).await,
            CoreCommand::SuggestComposerStickers { keyword } => {
                self.suggest_composer_stickers(keyword).await;
            }
            CoreCommand::FetchTrendingGifs { offset, limit } => {
                self.fetch_trending_gifs(offset, limit).await;
            }
            CoreCommand::SearchGifs {
                keyword,
                offset,
                limit,
            } => {
                self.search_gifs(keyword, offset, limit).await;
            }
            CoreCommand::FetchGifCategories => {
                self.fetch_gif_categories().await;
            }
            CoreCommand::FetchGifsByCategory {
                cate_id,
                offset,
                limit,
            } => {
                self.fetch_gifs_by_category(cate_id, offset, limit).await;
            }
            CoreCommand::ParseLinkPreview { url } => self.parse_link_preview(&url).await,
            CoreCommand::SendTyping {
                thread_id,
                is_group,
            } => {
                self.require_authenticated().await?;
                self.send_typing(&thread_id, is_group).await;
            }
            CoreCommand::SendSeen {
                thread_id,
                is_group,
                last_msg_id,
            } => {
                self.require_authenticated().await?;
                self.send_seen(&thread_id, is_group, &last_msg_id).await;
            }
            CoreCommand::PinThread {
                thread_id,
                is_group,
                pin,
            } => {
                self.require_authenticated().await?;
                self.pin_thread(&thread_id, is_group, pin)
                    .await
                    .map_err(CoreErrorDto::from_error)?;
            }
            CoreCommand::MarkThreadUnread {
                thread_id,
                is_group,
                unread,
            } => {
                self.require_authenticated().await?;
                self.mark_thread_unread(&thread_id, is_group, unread).await;
            }
            CoreCommand::MuteThread {
                thread_id,
                is_group,
                duration_sec,
                mute,
            } => {
                self.require_authenticated().await?;
                self.mute_thread(&thread_id, is_group, duration_sec, mute)
                    .await
                    .map_err(CoreErrorDto::from_error)?;
            }
            CoreCommand::HideThread {
                thread_id,
                is_group,
                hide,
            } => {
                self.require_authenticated().await?;
                self.hide_thread(&thread_id, is_group, hide)
                    .await
                    .map_err(CoreErrorDto::from_error)?;
            }
            CoreCommand::SetHiddenChatPin { pin } => {
                self.require_authenticated().await?;
                let trimmed = pin.trim();
                if trimmed.len() != 4 || !trimmed.chars().all(|c| c.is_ascii_digit()) {
                    return Err(CoreErrorDto::invalid_input("Mã PIN phải gồm đúng 4 chữ số"));
                }
                let hash = hash_hidden_pin(trimmed);
                let s = self.session_snapshot();
                let ack = crate::messaging::threads::mutations::update_hidden_pin(&s, &hash)
                    .await
                    .map_err(|e| {
                        CoreErrorDto::from_error(format!("Không thể cập nhật mã PIN: {e}"))
                    })?;
                if !ack.is_ok() {
                    let code = ack.err_code().unwrap_or(-1);
                    let msg = ack
                        .error_message
                        .unwrap_or_else(|| format!("Cập nhật mã PIN thất bại (mã {code})"));
                    return Err(CoreErrorDto::from_error(msg));
                }
                self.write_hidden_pin_file(hash)
                    .await
                    .map_err(|e| CoreErrorDto::from_error(format!("Không thể lưu mã PIN: {e}")))?;
                let updated = self.update_settings_with(|settings| {
                    settings.hidden_chat_pin_configured = true;
                    settings.hidden_chat_pin_enabled = true;
                });
                self.emit(crate::core::events::CoreEvent::SettingsUpdated(updated));
            }
            CoreCommand::ResetHiddenChatPin => {
                self.require_authenticated().await?;
                let s = self.session_snapshot();
                let ack = crate::messaging::threads::mutations::reset_hidden_pin(&s)
                    .await
                    .map_err(|e| {
                        CoreErrorDto::from_error(format!("Không thể đặt lại mã PIN: {e}"))
                    })?;
                if !ack.is_ok() {
                    let code = ack.err_code().unwrap_or(-1);
                    let msg = ack
                        .error_message
                        .unwrap_or_else(|| format!("Đặt lại mã PIN thất bại (mã {code})"));
                    return Err(CoreErrorDto::from_error(msg));
                }
                self.remove_hidden_pin_file().await;
                let prev_hidden = self.settings().hidden_threads;
                for prev_id in &prev_hidden {
                    let is_group = prev_id.starts_with('g') || prev_id.starts_with("group_");
                    self.store.set_thread_hidden(prev_id, is_group, false).await;
                }
                let updated = self.update_settings_with(|settings| {
                    settings.hidden_chat_pin_configured = false;
                    settings.hidden_threads.clear();
                });
                self.emit(crate::core::events::CoreEvent::SettingsUpdated(updated));
            }
            CoreCommand::VerifyHiddenChatPin { pin } => {
                let stored = self.read_hidden_pin_file().await;
                if stored.is_empty() || stored.trim() != hash_hidden_pin(pin.trim()) {
                    return Err(CoreErrorDto::invalid_input("Mã PIN không đúng"));
                }
            }
            CoreCommand::DeleteThread {
                thread_id,
                is_group,
                last_cli_msg_id,
            } => {
                self.require_authenticated().await?;
                self.delete_thread(&thread_id, is_group, &last_cli_msg_id)
                    .await
                    .map_err(CoreErrorDto::from_error)?;
            }
            CoreCommand::LookupPhone { phone } => {
                self.require_authenticated().await?;
                self.lookup_phone(phone).await;
            }
            CoreCommand::AddFriend { user_id, user_name } => {
                self.require_authenticated().await?;
                self.add_friend(user_id, user_name).await;
            }
            CoreCommand::CheckFriendStatus { user_id } => {
                self.require_authenticated().await?;
                self.check_friend_status(user_id).await;
            }
            CoreCommand::AcceptFriend { user_id, user_name } => {
                self.require_authenticated().await?;
                self.accept_friend(user_id, user_name).await;
            }
            CoreCommand::RejectFriend { user_id, user_name } => {
                self.require_authenticated().await?;
                self.reject_friend(user_id, user_name).await;
            }
            CoreCommand::UndoFriend { user_id, user_name } => {
                self.require_authenticated().await?;
                self.undo_friend(user_id, user_name).await;
            }
            CoreCommand::GetFriendRequests => {
                self.require_authenticated().await?;
                self.get_friend_requests().await;
            }
            CoreCommand::SetContactAlias { friend_id, alias } => {
                self.require_authenticated().await?;
                self.set_contact_alias(friend_id, alias)
                    .await
                    .map_err(CoreErrorDto::from_error)?;
            }
            CoreCommand::DismissRecommendation { user_id } => {
                self.require_authenticated().await?;
                self.dismiss_recommendation(user_id).await;
            }
            CoreCommand::DownloadFile {
                url,
                file_name,
                download_dir,
            } => {
                self.download_file(url, file_name, download_dir).await;
            }
            CoreCommand::CheckForUpdates { silent } => self.check_for_updates(silent).await,
            CoreCommand::DownloadAndApplyUpdate {
                download_url,
                asset_name,
                target_version,
                expected_sha256,
            } => {
                self.download_and_apply_update(
                    download_url,
                    asset_name,
                    target_version,
                    expected_sha256,
                )
                .await;
            }
            CoreCommand::SaveAutoreplyRules { rules } => {
                self.save_autoreply_rules(rules)
                    .await
                    .map_err(CoreErrorDto::from_error)?;
            }
            CoreCommand::StartCall {
                peer_id,
                peer_name,
                peer_avatar,
            } => {
                self.require_authenticated().await?;
                if self.call_snapshot().phase != crate::core::events::CallPhase::Idle {
                    return Err(CoreErrorDto::call_already_active("Đang có cuộc gọi khác"));
                }
                self.start_call(peer_id, peer_name, peer_avatar)
                    .await
                    .map_err(CoreErrorDto::from_error)?;
            }
            CoreCommand::AnswerCall { accept } => {
                self.answer_call(accept)
                    .await
                    .map_err(CoreErrorDto::from_error)?;
            }
            CoreCommand::EndCall => {
                self.end_call().await.map_err(CoreErrorDto::from_error)?;
            }
            CoreCommand::SetCallMuted { muted } => {
                self.set_call_muted(muted)
                    .await
                    .map_err(CoreErrorDto::from_error)?;
            }
            CoreCommand::SetCallHeld { held } => {
                self.set_call_held(held)
                    .await
                    .map_err(CoreErrorDto::from_error)?;
            }
            CoreCommand::SetCallDevices { mic_id, speaker_id } => {
                self.set_call_devices(mic_id, speaker_id)
                    .await
                    .map_err(CoreErrorDto::from_error)?;
            }
            CoreCommand::SetCallVolume {
                mic_pct,
                speaker_pct,
            } => self.set_call_volume(mic_pct, speaker_pct),
            CoreCommand::SetCallAudioConfig {
                auto_mic,
                auto_speaker,
                mic_pct,
                speaker_pct,
            } => self.set_call_audio_config(auto_mic, auto_speaker, mic_pct, speaker_pct),
            CoreCommand::StartCallMicTest {
                mic_id,
                auto_mic,
                mic_pct,
            } => {
                self.start_call_mic_test(mic_id, auto_mic, mic_pct)
                    .map_err(CoreErrorDto::from_error)?;
            }
            CoreCommand::StopCallMicTest => self.stop_call_mic_test(),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::events::NoopEventSink;
    use crate::core::ipc::CoreErrorCode;
    use crate::protocol::session::Session;

    #[tokio::test]
    async fn dispatch_command_rejects_unauthenticated_send_message() {
        let session = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        let engine = CoreEngine::builder(session)
            .db_path(":memory:")
            .sink(Arc::new(NoopEventSink))
            .call_audio_mode(crate::core::CallAudioMode::Null)
            .persist_settings(false)
            .build();

        let err = engine
            .dispatch_command(CoreCommand::SendMessage {
                to_id: "peer_1".into(),
                text: "hello".into(),
                is_group: false,
                mentions: Vec::new(),
            })
            .await
            .unwrap_err();

        assert_eq!(err.code, CoreErrorCode::NotLoggedIn);
    }

    #[tokio::test]
    async fn dispatch_command_routes_call_volume_and_rejects_duplicate_call_inv7() {
        use crate::protocol::call::CallSignalWireData;
        use crate::protocol::session::LoginInfo;

        struct DesktopTestSink;
        impl crate::core::events::CoreEventSink for DesktopTestSink {
            fn emit(&self, _event: crate::core::events::CoreEvent) {}
            fn is_headless(&self) -> bool {
                false
            }
        }

        let mut session = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        session.login = Some(LoginInfo {
            uin: "100".into(),
            display_name: "Tester".into(),
            avatar: String::new(),
            send2me_id: String::new(),
            zpw_enk: String::new(),
            zpw_sek: String::new(),
        });
        session.zpw_sek = Some("sek_test".into());
        session.secret_key = Some(vec![0u8; 32]);
        let engine = CoreEngine::builder(session)
            .db_path(":memory:")
            .sink(Arc::new(DesktopTestSink))
            .call_audio_mode(crate::core::CallAudioMode::Null)
            .persist_settings(false)
            .build();
        let s_snap = engine.session_snapshot();

        engine
            .dispatch_command(CoreCommand::SetCallVolume {
                mic_pct: 80,
                speaker_pct: 90,
            })
            .await
            .unwrap();

        let sig = CallSignalWireData::from_value(&serde_json::json!({
            "cmd": 401,
            "callId": 2001,
            "callerId": "peer_a",
            "sessId": "sess_a"
        }));
        engine.handle_voip_signal(&s_snap, sig).await;

        let err = engine
            .dispatch_command(CoreCommand::StartCall {
                peer_id: "peer_b".into(),
                peer_name: None,
                peer_avatar: None,
            })
            .await
            .unwrap_err();

        assert_eq!(err.code, CoreErrorCode::CallAlreadyActive); // (INV-7)
    }

    #[tokio::test]
    async fn dispatch_command_rejects_invalid_and_wrong_hidden_pin_with_invalid_input() {
        use crate::protocol::session::LoginInfo;

        let mut session = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        session.login = Some(LoginInfo {
            uin: "100".into(),
            display_name: "Tester".into(),
            avatar: String::new(),
            send2me_id: String::new(),
            zpw_enk: String::new(),
            zpw_sek: String::new(),
        });
        session.zpw_sek = Some("sek_test".into());
        session.secret_key = Some(vec![0u8; 32]);
        let engine = CoreEngine::builder(session)
            .db_path(":memory:")
            .sink(Arc::new(NoopEventSink))
            .call_audio_mode(crate::core::CallAudioMode::Null)
            .persist_settings(false)
            .build();

        let err_short = engine
            .dispatch_command(CoreCommand::SetHiddenChatPin { pin: "123".into() })
            .await
            .unwrap_err();
        assert_eq!(err_short.code, CoreErrorCode::InvalidInput);

        let err_alpha = engine
            .dispatch_command(CoreCommand::SetHiddenChatPin { pin: "12ab".into() })
            .await
            .unwrap_err();
        assert_eq!(err_alpha.code, CoreErrorCode::InvalidInput);

        let err_verify = engine
            .dispatch_command(CoreCommand::VerifyHiddenChatPin { pin: "9999".into() })
            .await
            .unwrap_err();
        assert_eq!(err_verify.code, CoreErrorCode::InvalidInput);
    }
}
