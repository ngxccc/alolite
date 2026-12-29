use std::path::PathBuf;
use std::sync::Arc;

use super::CoreEngine;
use crate::core::ipc::{CoreCommand, CoreErrorDto};
use alolite_storage::MessageStore;

impl CoreEngine {
    async fn require_authenticated(&self) -> Result<(), CoreErrorDto> {
        let has_creds = self.lock_session().has_live_credentials();
        if has_creds {
            Ok(())
        } else {
            Err(CoreErrorDto::not_logged_in())
        }
    }

    fn ensure_call_idle(&self) -> Result<(), CoreErrorDto> {
        if self.call_snapshot().phase != crate::core::events::CallPhase::Idle {
            return Err(CoreErrorDto::from_anyhow(
                alolite_common::error::TypedCoreError::with_reason(
                    alolite_common::error::CoreErrorCode::CallAlreadyActive,
                    alolite_common::error::CoreErrorReason::CallAlreadyActive,
                    "another call is already active",
                )
                .into(),
            ));
        }
        Ok(())
    }

    pub async fn dispatch_command(self: &Arc<Self>, cmd: CoreCommand) -> Result<(), CoreErrorDto> {
        let Some(cmd) = self.try_dispatch_auth_and_sync(cmd).await? else {
            return Ok(());
        };
        let Some(cmd) = self.try_dispatch_messaging(cmd).await? else {
            return Ok(());
        };
        let Some(cmd) = self.try_dispatch_stickers_and_media(cmd).await? else {
            return Ok(());
        };
        let Some(cmd) = self.try_dispatch_threads(cmd).await? else {
            return Ok(());
        };
        let Some(cmd) = self.try_dispatch_groups(cmd).await? else {
            return Ok(());
        };
        let Some(cmd) = self.try_dispatch_social(cmd).await? else {
            return Ok(());
        };
        let Some(cmd) = self.try_dispatch_automation(cmd).await? else {
            return Ok(());
        };
        let Some(cmd) = self.try_dispatch_calls(cmd).await? else {
            return Ok(());
        };
        let Some(cmd) = self.try_dispatch_polls_and_board(cmd).await? else {
            return Ok(());
        };
        self.dispatch_reminders_todos_and_profile(cmd).await
    }

    async fn try_dispatch_auth_and_sync(
        self: &Arc<Self>,
        cmd: CoreCommand,
    ) -> Result<Option<CoreCommand>, CoreErrorDto> {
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
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::WipeLocalData => self.wipe_local_data().await,
            CoreCommand::ResetAppData => self.reset_app_data().await,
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
            other => return Ok(Some(other)),
        }
        Ok(None)
    }

    async fn try_dispatch_messaging(
        self: &Arc<Self>,
        cmd: CoreCommand,
    ) -> Result<Option<CoreCommand>, CoreErrorDto> {
        match cmd {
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
                self.forward_message(target_id, target_is_group, msg)
                    .await?;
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
                self.delete_for_me(to_id, is_group, msg).await?;
            }
            CoreCommand::RecallMessage {
                to_id,
                is_group,
                msg,
            } => {
                self.require_authenticated().await?;
                self.recall_message(to_id, is_group, msg).await;
            }
            CoreCommand::DeleteMessage {
                to_id,
                is_group,
                msg,
                target,
            } => {
                self.require_authenticated().await?;
                self.delete_message(to_id, is_group, msg, target).await?;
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
            CoreCommand::SendBankCard {
                thread_id,
                is_group,
                bank_card,
            } => {
                self.require_authenticated().await?;
                self.send_bank_card(thread_id, is_group, bank_card).await;
            }
            CoreCommand::SendContactCard {
                thread_id,
                is_group,
                contact_card,
            } => {
                self.require_authenticated().await?;
                self.send_contact_card(thread_id, is_group, contact_card)
                    .await;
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
            other => return Ok(Some(other)),
        }
        Ok(None)
    }

    async fn try_dispatch_stickers_and_media(
        self: &Arc<Self>,
        cmd: CoreCommand,
    ) -> Result<Option<CoreCommand>, CoreErrorDto> {
        match cmd {
            CoreCommand::FetchStickerStore => self.fetch_sticker_store().await,
            CoreCommand::FetchOwnedStickerPacks => self.fetch_owned_sticker_packs().await,
            CoreCommand::FetchStickerPack { cate_id, name } => {
                self.fetch_sticker_pack(cate_id, name).await;
            }
            CoreCommand::FetchStickerDetail { sticker_id } => {
                self.fetch_sticker_detail(sticker_id).await;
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
            CoreCommand::FetchGifCategories => self.fetch_gif_categories().await,
            CoreCommand::FetchGifsByCategory {
                cate_id,
                offset,
                limit,
            } => {
                self.fetch_gifs_by_category(cate_id, offset, limit).await;
            }
            CoreCommand::ParseLinkPreview { url } => self.parse_link_preview(&url).await,
            other => return Ok(Some(other)),
        }
        Ok(None)
    }

    async fn try_dispatch_threads(
        self: &Arc<Self>,
        cmd: CoreCommand,
    ) -> Result<Option<CoreCommand>, CoreErrorDto> {
        match cmd {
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
            CoreCommand::SendReactSeen {
                thread_id,
                is_group,
                reaction_ids,
            } => {
                self.require_authenticated().await?;
                self.send_react_seen(&thread_id, is_group, reaction_ids)
                    .await;
            }
            CoreCommand::PinThread {
                thread_id,
                is_group,
                pin,
            } => {
                self.require_authenticated().await?;
                self.pin_thread(&thread_id, is_group, pin)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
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
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::HideThread {
                thread_id,
                is_group,
                hide,
            } => {
                self.require_authenticated().await?;
                self.hide_thread(&thread_id, is_group, hide)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::ArchiveThread {
                thread_id,
                is_group,
                archived,
            } => {
                self.require_authenticated().await?;
                self.archive_thread(&thread_id, is_group, archived)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::SetHiddenChatPin { pin } => {
                self.require_authenticated().await?;
                self.set_hidden_chat_pin(&pin).await?;
            }
            CoreCommand::ResetHiddenChatPin => {
                self.require_authenticated().await?;
                self.reset_hidden_chat_pin().await?;
            }
            CoreCommand::VerifyHiddenChatPin { pin } => {
                self.require_authenticated().await?;
                self.verify_hidden_chat_pin(&pin).await?;
            }
            CoreCommand::DeleteThread {
                thread_id,
                is_group,
                last_cli_msg_id,
            } => {
                self.require_authenticated().await?;
                self.delete_thread(&thread_id, is_group, &last_cli_msg_id)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            other => return Ok(Some(other)),
        }
        Ok(None)
    }

    async fn try_dispatch_groups(
        self: &Arc<Self>,
        cmd: CoreCommand,
    ) -> Result<Option<CoreCommand>, CoreErrorDto> {
        match cmd {
            CoreCommand::CreateGroup { name, member_ids } => {
                self.require_authenticated().await?;
                self.create_group(name, member_ids)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::InviteGroupMembers {
                group_id,
                member_ids,
            } => {
                self.require_authenticated().await?;
                self.invite_group_members(group_id, member_ids)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::RemoveGroupMember {
                group_id,
                member_id,
            } => {
                self.require_authenticated().await?;
                self.remove_group_member(group_id, member_id)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::UpdateGroupName { group_id, name } => {
                self.require_authenticated().await?;
                self.update_group_name(group_id, name)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::UpdateGroupSettings { group_id, settings } => {
                self.require_authenticated().await?;
                self.update_group_settings(group_id, settings)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::AddGroupAdmin {
                group_id,
                member_id,
            } => {
                self.require_authenticated().await?;
                self.add_group_admin(group_id, member_id)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::RemoveGroupAdmin {
                group_id,
                member_id,
            } => {
                self.require_authenticated().await?;
                self.remove_group_admin(group_id, member_id)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::ChangeGroupOwner {
                group_id,
                new_owner_id,
            } => {
                self.require_authenticated().await?;
                self.change_group_owner(group_id, new_owner_id)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::LeaveGroup { group_id, silent } => {
                self.require_authenticated().await?;
                self.leave_group(group_id, silent)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::DisperseGroup { group_id } => {
                self.require_authenticated().await?;
                self.disperse_group(group_id)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            other => return Ok(Some(other)),
        }
        Ok(None)
    }

    async fn try_dispatch_social(
        self: &Arc<Self>,
        cmd: CoreCommand,
    ) -> Result<Option<CoreCommand>, CoreErrorDto> {
        match cmd {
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
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::SyncConversationLabels => {
                self.require_authenticated().await?;
                self.sync_conversation_labels()
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::SetThreadLabel {
                thread_id,
                is_group,
                label_id,
            } => {
                self.require_authenticated().await?;
                self.set_thread_label(thread_id, is_group, label_id)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::SaveLabelDefinition {
                id,
                text,
                emoji,
                color,
            } => {
                self.require_authenticated().await?;
                self.save_label_definition(id, text, emoji, color)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::DeleteLabelDefinition { id } => {
                self.require_authenticated().await?;
                self.delete_label_definition(id)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::DismissRecommendation { user_id } => {
                self.require_authenticated().await?;
                self.dismiss_recommendation(user_id).await;
            }
            other => return Ok(Some(other)),
        }
        Ok(None)
    }

    async fn try_dispatch_automation(
        self: &Arc<Self>,
        cmd: CoreCommand,
    ) -> Result<Option<CoreCommand>, CoreErrorDto> {
        match cmd {
            CoreCommand::DownloadFile {
                url,
                file_name,
                download_dir,
            } => {
                self.download_file(url, file_name, download_dir).await?;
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
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::SyncServerAutoReplyRules => {
                self.require_authenticated().await?;
                self.sync_server_auto_reply_rules()
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::CreateServerAutoReplyRule { draft } => {
                self.require_authenticated().await?;
                self.create_server_auto_reply_rule(draft)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::UpdateServerAutoReplyRule { id, draft } => {
                self.require_authenticated().await?;
                self.update_server_auto_reply_rule(id, draft)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::DeleteServerAutoReplyRule { id } => {
                self.require_authenticated().await?;
                self.delete_server_auto_reply_rule(id)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::Business(biz_cmd) => {
                self.require_authenticated().await?;
                self.dispatch_business_command(biz_cmd)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::SyncQuickMessages { force_full } => {
                self.require_authenticated().await?;
                self.sync_quick_messages(force_full)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::CreateQuickMessage { draft } => {
                self.require_authenticated().await?;
                self.create_quick_message_item(draft)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::UpdateQuickMessage { item_id, draft } => {
                self.require_authenticated().await?;
                self.update_quick_message_item(item_id, draft)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::DeleteQuickMessages { item_ids } => {
                self.require_authenticated().await?;
                self.delete_quick_message_items(item_ids)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            other => return Ok(Some(other)),
        }
        Ok(None)
    }

    async fn try_dispatch_calls(
        self: &Arc<Self>,
        cmd: CoreCommand,
    ) -> Result<Option<CoreCommand>, CoreErrorDto> {
        match cmd {
            CoreCommand::StartCall {
                peer_id,
                peer_name,
                peer_avatar,
            } => {
                self.require_authenticated().await?;
                self.ensure_call_idle()?;
                self.start_call(peer_id, peer_name, peer_avatar)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::StartVideoCall {
                peer_id,
                peer_name,
                peer_avatar,
            } => {
                self.require_authenticated().await?;
                self.ensure_call_idle()?;
                self.start_video_call(peer_id, peer_name, peer_avatar)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::AnswerCall { accept } => {
                self.answer_call(accept)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::EndCall => {
                self.end_call().await.map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::SetCallMuted { muted } => {
                self.set_call_muted(muted)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::SetCallHeld { held } => {
                self.set_call_held(held)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::SetCallCameraEnabled { enabled } => {
                self.set_call_camera_enabled(enabled)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::SetCallScreenShareEnabled { enabled } => {
                self.set_call_screen_share_enabled(enabled)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::SetCallVideoPassthrough { enabled } => {
                self.set_call_video_passthrough(enabled);
            }
            CoreCommand::SetCallCameraDevice { camera_id } => {
                self.set_call_camera_device(camera_id);
            }
            CoreCommand::SetCallDevices { mic_id, speaker_id } => {
                self.set_call_devices(mic_id, speaker_id)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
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
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::StopCallMicTest => self.stop_call_mic_test(),
            CoreCommand::StartGroupCall {
                group_id,
                call_id,
                member_ids,
                is_video,
            } => {
                self.require_authenticated().await?;
                self.start_group_call(group_id, call_id, member_ids, is_video)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            CoreCommand::LeaveGroupCall { group_id, call_id } => {
                self.leave_group_call(&group_id, call_id)
                    .await
                    .map_err(CoreErrorDto::from_anyhow)?;
            }
            other => return Ok(Some(other)),
        }
        Ok(None)
    }

    async fn try_dispatch_polls_and_board(
        self: &Arc<Self>,
        cmd: CoreCommand,
    ) -> Result<Option<CoreCommand>, CoreErrorDto> {
        match cmd {
            CoreCommand::CreatePoll { request } => {
                self.require_authenticated().await?;
                let _ = self.create_poll(request).await?;
            }
            CoreCommand::GetPollDetail { poll_id } => {
                self.require_authenticated().await?;
                let _ = self.get_poll_detail(poll_id).await?;
            }
            CoreCommand::VotePoll {
                poll_id,
                option_ids,
            } => {
                self.require_authenticated().await?;
                self.vote_poll(poll_id, option_ids).await?;
            }
            CoreCommand::AddPollOption {
                poll_id,
                new_options,
                voted_option_ids,
            } => {
                self.require_authenticated().await?;
                self.add_poll_option(poll_id, new_options, voted_option_ids)
                    .await?;
            }
            CoreCommand::SharePoll { poll_id } => {
                self.require_authenticated().await?;
                self.share_poll(poll_id).await?;
            }
            CoreCommand::LockPoll { poll_id } => {
                self.require_authenticated().await?;
                self.lock_poll(poll_id).await?;
            }
            CoreCommand::ListGroupBoard { request } => {
                self.require_authenticated().await?;
                let _ = self.list_group_board(request).await?;
            }
            CoreCommand::ListGroupReminders { request } => {
                self.require_authenticated().await?;
                let _ = self.list_group_reminders(request).await?;
            }
            CoreCommand::SaveGroupTopic { request } => {
                self.require_authenticated().await?;
                let _ = self.save_group_topic(request).await?;
            }
            CoreCommand::RemoveGroupTopic { group_id, topic_id } => {
                self.require_authenticated().await?;
                self.remove_group_topic(group_id, topic_id).await?;
            }
            CoreCommand::UpdateGroupPins { request } => {
                self.require_authenticated().await?;
                self.update_group_pins(request).await?;
            }
            CoreCommand::ListReminderResponses { event_id } => {
                self.require_authenticated().await?;
                let _ = self.list_reminder_responses(event_id).await?;
            }
            CoreCommand::RespondToReminder {
                group_id,
                event_id,
                response_type,
            } => {
                self.require_authenticated().await?;
                self.respond_to_reminder(group_id, event_id, response_type)
                    .await?;
            }
            CoreCommand::PinMessage {
                thread_id,
                is_group,
                msg,
            } => {
                self.require_authenticated().await?;
                self.pin_message(thread_id, is_group, msg).await?;
            }
            CoreCommand::UnpinMessage {
                thread_id,
                is_group,
                msg,
            } => {
                self.require_authenticated().await?;
                self.unpin_message(thread_id, is_group, msg).await?;
            }
            other => return Ok(Some(other)),
        }
        Ok(None)
    }

    async fn dispatch_reminders_todos_and_profile(
        self: &Arc<Self>,
        cmd: CoreCommand,
    ) -> Result<(), CoreErrorDto> {
        match cmd {
            CoreCommand::ListOneOnOneReminders { thread_id } => {
                self.require_authenticated().await?;
                let _ = self.list_oneone_reminders(thread_id).await?;
            }
            CoreCommand::SaveOneOnOneReminder { request } => {
                self.require_authenticated().await?;
                let _ = self.save_oneone_reminder(request).await?;
            }
            CoreCommand::RemoveOneOnOneReminder {
                thread_id,
                reminder_id,
            } => {
                self.require_authenticated().await?;
                self.remove_oneone_reminder(thread_id, reminder_id).await?;
            }
            CoreCommand::ListPersonalTodos => {
                self.require_authenticated().await?;
                let _ = self.list_personal_todos().await?;
            }
            CoreCommand::SavePersonalTodo { request } => {
                self.require_authenticated().await?;
                let _ = self.save_personal_todo(request).await?;
            }
            CoreCommand::UpdatePersonalTodoStatus { task_id, status } => {
                self.require_authenticated().await?;
                self.update_personal_todo_status(task_id, status).await?;
            }
            CoreCommand::DeletePersonalTodo { task_id } => {
                self.require_authenticated().await?;
                self.delete_personal_todo(task_id).await?;
            }
            CoreCommand::OpenDiagnosticsDir => {
                self.open_diagnostics_dir().await?;
            }
            CoreCommand::OpenLogsDir => {
                self.open_logs_dir().await?;
            }
            CoreCommand::OpenPathInOs { path } => {
                self.open_path_in_os(PathBuf::from(path)).await?;
            }
            CoreCommand::UpdateMyProfile {
                name,
                gender,
                dob,
                status,
            } => {
                self.update_my_profile(name, gender, dob, status).await?;
            }
            CoreCommand::BlockUser { user_id } => {
                self.block_user(user_id).await?;
            }
            CoreCommand::UnblockUser { user_id } => {
                self.unblock_user(user_id).await?;
            }
            CoreCommand::RemoveFriend { user_id } => {
                self.remove_friend(user_id).await?;
            }
            CoreCommand::ReportUser {
                user_id,
                reason,
                content,
            } => {
                self.report_user(user_id, reason, content).await?;
            }
            _ => unreachable!("all CoreCommand variants handled by sub-dispatchers"),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::events::NoopEventSink;
    use crate::core::ipc::CoreErrorCode;
    use alolite_protocol::session::Session;

    #[tokio::test]
    async fn dispatch_command_rejects_unauthenticated_send_message() {
        let session = Session::new(
            alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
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
        use alolite_protocol::call::CallSignalWireData;
        use alolite_protocol::session::LoginInfo;

        struct DesktopTestSink;
        impl crate::core::events::CoreEventSink for DesktopTestSink {
            fn emit(&self, _event: crate::core::events::CoreEvent) {}
            fn is_headless(&self) -> bool {
                false
            }
        }

        let mut session = Session::new(
            alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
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
        use alolite_protocol::session::LoginInfo;

        let mut session = Session::new(
            alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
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

    struct RecordingSink(std::sync::Mutex<Vec<crate::core::events::CoreEvent>>);
    impl crate::core::events::CoreEventSink for RecordingSink {
        fn emit(&self, event: crate::core::events::CoreEvent) {
            self.0.lock().unwrap().push(event);
        }
        fn is_headless(&self) -> bool {
            true
        }
    }

    fn authenticated_test_engine() -> (Arc<CoreEngine>, Arc<RecordingSink>) {
        use crate::core::events::CoreEventSink;
        use alolite_protocol::session::LoginInfo;

        let mut session = Session::new(
            alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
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
        let sink = Arc::new(RecordingSink(std::sync::Mutex::new(Vec::new())));
        let engine = CoreEngine::builder(session)
            .db_path(":memory:")
            .sink(Arc::clone(&sink) as Arc<dyn CoreEventSink>)
            .call_audio_mode(crate::core::CallAudioMode::Null)
            .persist_settings(false)
            .build();
        (engine, sink)
    }

    #[tokio::test]
    async fn dispatch_command_rejects_unauthenticated_and_invalid_poll_requests() {
        use crate::core::events::CoreEvent;
        use alolite_protocol::messaging::CreatePollRequest;

        let unauth_session = Session::new(
            alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        let unauth_engine = CoreEngine::builder(unauth_session)
            .db_path(":memory:")
            .sink(Arc::new(NoopEventSink))
            .call_audio_mode(crate::core::CallAudioMode::Null)
            .persist_settings(false)
            .build();
        let unauth_err = unauth_engine
            .dispatch_command(CoreCommand::GetPollDetail { poll_id: 100 })
            .await
            .unwrap_err();
        assert_eq!(unauth_err.code, CoreErrorCode::NotLoggedIn);

        let (engine, sink) = authenticated_test_engine();

        let err_create = engine
            .dispatch_command(CoreCommand::CreatePoll {
                request: CreatePollRequest {
                    group_id: "123".into(),
                    question: "Only one option?".into(),
                    options: vec!["One".into()],
                    ..Default::default()
                },
            })
            .await
            .unwrap_err();
        assert_eq!(err_create.code, CoreErrorCode::InvalidInput);

        let err_detail = engine
            .dispatch_command(CoreCommand::GetPollDetail { poll_id: 0 })
            .await
            .unwrap_err();
        assert_eq!(err_detail.code, CoreErrorCode::InvalidInput);

        let err_vote = engine
            .dispatch_command(CoreCommand::VotePoll {
                poll_id: -1,
                option_ids: vec![1],
            })
            .await
            .unwrap_err();
        assert_eq!(err_vote.code, CoreErrorCode::InvalidInput);

        let err_add = engine
            .dispatch_command(CoreCommand::AddPollOption {
                poll_id: 10,
                new_options: vec!["   ".into()],
                voted_option_ids: vec![],
            })
            .await
            .unwrap_err();
        assert_eq!(err_add.code, CoreErrorCode::InvalidInput);

        let err_share = engine
            .dispatch_command(CoreCommand::SharePoll { poll_id: 0 })
            .await
            .unwrap_err();
        assert_eq!(err_share.code, CoreErrorCode::InvalidInput);

        let err_lock = engine
            .dispatch_command(CoreCommand::LockPoll { poll_id: 0 })
            .await
            .unwrap_err();
        assert_eq!(err_lock.code, CoreErrorCode::InvalidInput);

        let failed_events = sink
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|ev| matches!(ev, CoreEvent::PollActionFailed { .. }))
            .count();
        assert_eq!(failed_events, 6);
    }

    #[tokio::test]
    async fn handle_ws_event_emits_realtime_poll_updates() {
        use crate::core::events::CoreEvent;
        use alolite_protocol::messaging::PollUpdateAction;
        use alolite_protocol::socket::WsEvent;

        let (engine, sink) = authenticated_test_engine();
        let s_snap = engine.session_snapshot();

        let ev = WsEvent {
            cmd: alolite_protocol::registry::ws::CTRL_PUSH_CTRL,
            sub_cmd: 0,
            version: 1,
            payload: serde_json::json!({
                "data": {
                    "controls": [
                        {
                            "content": {
                                "act": "poll_vote",
                                "data": r#"{"poll_id": 9901, "group_id": "555", "question": "Coffee?", "options": [{"option_id": 1, "content": "Latte", "votes": 2, "voted": true}]}"#
                            }
                        }
                    ]
                }
            }),
            ws_cursor_snapshot: None,
        };
        engine.handle_ws_event(&s_snap, ev).await;

        let events = sink.0.lock().unwrap();
        assert!(events.iter().any(|e| matches!(
            e,
            CoreEvent::PollRealtimeUpdated { update }
                if update.poll_id == 9901 && update.action == PollUpdateAction::Voted
        )));
        assert!(events.iter().any(|e| matches!(
            e,
            CoreEvent::PollUpdated { poll }
                if poll.poll_id == 9901 && poll.total_votes == 2
        )));
    }
}
