//! Group-call runtime session lifecycle: HTTP/WS signaling + SFU UDP media +
//! participant state + `CoreEvent::GroupCallStateChanged` emission (Refs #366).

use std::net::SocketAddr;
use std::sync::Arc;

use alolite_protocol::call::group::{GroupCallEvent, GroupCallSession, GroupCallState};
use alolite_protocol::call::srtp::SrtpContext;
use anyhow::{bail, Result};
use tokio::net::UdpSocket;

use super::group_screen_share::GroupJoinSfuRequest;
use super::group_sfu::GroupSfuMediaRuntime;
use super::{CallManager, CoreEngine};
use crate::core::events::{CoreEvent, GroupCallParticipantDto};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct GroupCallStateSnapshot {
    pub phase: String,
    pub group_id: Option<String>,
    pub call_id: Option<u32>,
    pub is_video: bool,
    pub participants: Vec<GroupCallParticipantDto>,
}

#[derive(Default)]
pub(crate) struct GroupCallRuntimeState {
    pub(super) session: GroupCallSession,
    pub(super) participants: Vec<GroupCallParticipantDto>,
    pub(super) sfu_runtime: Option<Arc<GroupSfuMediaRuntime>>,
}

impl GroupCallRuntimeState {
    pub(super) fn snapshot(&self, active_sharer_id: Option<&str>) -> GroupCallStateSnapshot {
        let participants = self
            .participants
            .iter()
            .cloned()
            .map(|mut p| {
                p.is_sharing_screen = active_sharer_id.is_some_and(|sharer| sharer == p.id);
                p
            })
            .collect();
        GroupCallStateSnapshot {
            phase: self.session.state().as_str().to_owned(),
            group_id: self.session.group_id().map(ToOwned::to_owned),
            call_id: self.session.call_id(),
            is_video: self.session.is_video(),
            participants,
        }
    }

    fn upsert_participant(&mut self, participant: GroupCallParticipantDto) {
        if let Some(existing) = self
            .participants
            .iter_mut()
            .find(|p| p.id == participant.id)
        {
            if !participant.name.is_empty() && participant.name != participant.id {
                existing.name = participant.name;
            }
            if participant.avatar_url.is_some() {
                existing.avatar_url = participant.avatar_url;
            }
            existing.muted = participant.muted;
            existing.video_enabled = participant.video_enabled;
            existing.is_sharing_screen = participant.is_sharing_screen;
        } else {
            self.participants.push(participant);
        }
    }

    fn remove_participant(&mut self, user_id: &str) {
        self.participants.retain(|p| p.id != user_id);
    }

    fn matches_active_call(&self, group_id: &str, call_id: u32) -> bool {
        if self.session.state() == GroupCallState::Idle {
            return true;
        }
        let call_matches = self.session.call_id().is_none_or(|id| id == call_id);
        let group_matches = self.session.group_id().is_none_or(|gid| gid == group_id);
        call_matches && group_matches
    }

    fn stop_sfu_and_clear(&mut self) {
        if let Some(rt) = self.sfu_runtime.take() {
            rt.shutdown();
        }
        self.participants.clear();
    }
}

impl CallManager {
    pub fn group_call_snapshot(&self) -> GroupCallStateSnapshot {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let active_sharer = guard.group_screen_share.snapshot().active_sharer_id;
        guard.group_call.snapshot(active_sharer.as_deref())
    }

    fn emit_group_call_state(&self) {
        let snap = self.group_call_snapshot();
        self.sink.emit(CoreEvent::GroupCallStateChanged {
            phase: snap.phase,
            group_id: snap.group_id,
            call_id: snap.call_id,
            is_video: snap.is_video,
            participants: snap.participants,
        });
    }

    /// Initiates an outgoing group call via `12434` (`/api/voicecall/group/request`).
    pub async fn start_group_call(
        &self,
        group_id: String,
        call_id: u32,
        member_ids: Vec<String>,
        is_video: bool,
    ) -> Result<()> {
        self.signaling
            .group_request(&group_id, call_id, &member_ids, is_video)
            .await?;

        {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard
                .group_call
                .session
                .apply(GroupCallEvent::StartOutgoing {
                    group_id: group_id.clone(),
                    call_id,
                    is_video,
                });
            guard.group_screen_share.bind_call(&group_id, call_id);
            for uid in member_ids {
                guard
                    .group_call
                    .upsert_participant(GroupCallParticipantDto {
                        id: uid.clone(),
                        name: uid,
                        avatar_url: None,
                        muted: false,
                        video_enabled: is_video,
                        is_sharing_screen: false,
                    });
            }
        }
        self.emit_group_call_state();
        Ok(())
    }

    /// Sends `12043` (`/api/voicecall/group/join`), transitions the group session to
    /// [`GroupCallState::Joined`], and starts the live [`GroupSfuMediaRuntime`] with PCM16 decoding.
    pub async fn join_group_call_sfu(
        &self,
        req: GroupJoinSfuRequest,
        sfu_socket: UdpSocket,
        sfu_addr: SocketAddr,
        srtp: SrtpContext,
    ) -> Result<()> {
        self.join_group_call_with_runtime(
            req,
            sfu_socket,
            sfu_addr,
            srtp,
            GroupSfuMediaRuntime::start,
        )
        .await
    }

    /// Sends `12043` (`/api/voicecall/group/join`), transitions the group session to
    /// [`GroupCallState::Joined`], and starts the live [`GroupSfuMediaRuntime`] with per-SSRC Opus decoding.
    pub async fn join_group_call_sfu_opus(
        &self,
        req: GroupJoinSfuRequest,
        sfu_socket: UdpSocket,
        sfu_addr: SocketAddr,
        srtp: SrtpContext,
    ) -> Result<()> {
        self.join_group_call_with_runtime(
            req,
            sfu_socket,
            sfu_addr,
            srtp,
            GroupSfuMediaRuntime::start_with_opus,
        )
        .await
    }

    async fn join_group_call_with_runtime<F>(
        &self,
        req: GroupJoinSfuRequest,
        sfu_socket: UdpSocket,
        sfu_addr: SocketAddr,
        srtp: SrtpContext,
        start_runtime: F,
    ) -> Result<()>
    where
        F: FnOnce(UdpSocket, SocketAddr, SrtpContext) -> GroupSfuMediaRuntime,
    {
        let is_video = req.video_state != 0;
        let muted = req.audio_state == 0;
        let user_id = req.user_id.clone();
        let group_id = req.group_id.clone();
        let call_id = req.call_id;

        self.join_group_call(req).await?;

        let runtime = Arc::new(start_runtime(sfu_socket, sfu_addr, srtp));
        {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if guard.group_call.session.state() == GroupCallState::Idle {
                guard
                    .group_call
                    .session
                    .apply(GroupCallEvent::StartOutgoing {
                        group_id: group_id.clone(),
                        call_id,
                        is_video,
                    });
            }
            guard.group_call.session.apply(GroupCallEvent::AcceptJoin);
            guard
                .group_call
                .upsert_participant(GroupCallParticipantDto {
                    id: user_id.clone(),
                    name: user_id,
                    avatar_url: None,
                    muted,
                    video_enabled: is_video,
                    is_sharing_screen: false,
                });
            if let Some(prev) = guard.group_call.sfu_runtime.replace(runtime) {
                prev.shutdown();
            }
        }

        self.emit_group_call_state();
        Ok(())
    }

    /// Leaves an active group call, sends `12438` (`/api/voicecall/group/endcall`),
    /// stops the SFU media loop, and resets group participants + screen-share state.
    pub async fn leave_group_call(&self, group_id: &str, call_id: u32) -> Result<()> {
        self.signaling.group_end_call(group_id, call_id).await?;
        {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.group_call.session.apply(GroupCallEvent::Leave {
                call_id: Some(call_id),
            });
            guard.group_call.stop_sfu_and_clear();
            guard.group_screen_share = Default::default();
        }
        self.emit_group_call_state();
        self.emit_group_screen_share(None);
        Ok(())
    }

    fn upsert_participant_for_call(
        &self,
        group_id: &str,
        call_id: u32,
        participant: GroupCallParticipantDto,
        bind_if_idle: bool,
    ) -> bool {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !guard.group_call.matches_active_call(group_id, call_id) {
            return false;
        }
        if bind_if_idle && guard.group_call.session.state() == GroupCallState::Idle {
            guard
                .group_call
                .session
                .apply(GroupCallEvent::IncomingInvite {
                    group_id: group_id.to_owned(),
                    call_id,
                    is_video: participant.video_enabled,
                });
            guard.group_screen_share.bind_call(group_id, call_id);
        }
        guard.group_call.upsert_participant(participant);
        true
    }

    /// Parses and applies an incoming WS/poll group-call JSON payload into live
    /// `CallManager` state, emitting `CoreEvent::GroupCallStateChanged` and/or
    /// `CoreEvent::GroupScreenShareChanged`.
    pub fn handle_group_call_ws_value(&self, value: &serde_json::Value) -> Option<GroupCallEvent> {
        let event = GroupCallEvent::from_ws_value(value)?;
        match event.clone() {
            GroupCallEvent::IncomingInvite {
                group_id,
                call_id,
                is_video,
            } => {
                {
                    let mut guard = self
                        .state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    guard
                        .group_call
                        .session
                        .apply(GroupCallEvent::IncomingInvite {
                            group_id: group_id.clone(),
                            call_id,
                            is_video,
                        });
                    guard.group_screen_share.bind_call(&group_id, call_id);
                }
                self.emit_group_call_state();
            }
            GroupCallEvent::ParticipantJoined {
                group_id,
                call_id,
                user_id,
                display_name,
                muted,
                video_enabled,
            } => {
                if self.upsert_participant_for_call(
                    &group_id,
                    call_id,
                    GroupCallParticipantDto {
                        id: user_id.clone(),
                        name: display_name.unwrap_or(user_id),
                        avatar_url: None,
                        muted,
                        video_enabled,
                        is_sharing_screen: false,
                    },
                    true,
                ) {
                    self.emit_group_call_state();
                }
            }
            GroupCallEvent::ParticipantLeft {
                group_id,
                call_id,
                user_id,
            } => {
                let (updated, cleared_sharer) = {
                    let mut guard = self
                        .state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if !guard.group_call.matches_active_call(&group_id, call_id) {
                        (false, false)
                    } else {
                        guard.group_call.remove_participant(&user_id);
                        let cleared = guard.group_screen_share.stop_share(&user_id).is_ok();
                        (true, cleared)
                    }
                };
                if updated {
                    self.emit_group_call_state();
                }
                if cleared_sharer {
                    self.emit_group_screen_share(None);
                }
            }
            GroupCallEvent::ParticipantStateChanged {
                group_id,
                call_id,
                user_id,
                muted,
                video_enabled,
            } => {
                if self.upsert_participant_for_call(
                    &group_id,
                    call_id,
                    GroupCallParticipantDto {
                        id: user_id.clone(),
                        name: user_id,
                        avatar_url: None,
                        muted,
                        video_enabled,
                        is_sharing_screen: false,
                    },
                    false,
                ) {
                    self.emit_group_call_state();
                }
            }
            GroupCallEvent::ScreenShareChanged { .. } => {
                let _res = self.handle_group_screen_share_event(event.clone());
                self.emit_group_call_state();
            }
            GroupCallEvent::Leave { call_id } => {
                let transitioned_idle = {
                    let mut guard = self
                        .state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let effects = guard
                        .group_call
                        .session
                        .apply(GroupCallEvent::Leave { call_id });
                    let idle = effects.contains(
                        &alolite_protocol::call::group::GroupCallEffect::StateChanged(
                            GroupCallState::Idle,
                        ),
                    );
                    if idle {
                        guard.group_call.stop_sfu_and_clear();
                    }
                    idle
                };
                if transitioned_idle {
                    let _res =
                        self.handle_group_screen_share_event(GroupCallEvent::Leave { call_id });
                    self.emit_group_call_state();
                }
            }
            GroupCallEvent::StartOutgoing { .. } | GroupCallEvent::AcceptJoin => {}
        }
        Some(event)
    }

    /// Drains the next mixed multi-peer PCM frame from the active SFU runtime.
    pub fn drain_group_sfu_mixed_pcm(&self, out: &mut [i16]) -> bool {
        let rt = {
            let guard = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.group_call.sfu_runtime.clone()
        };
        if let Some(runtime) = rt {
            runtime.drain_mixed_pcm(out);
            true
        } else {
            false
        }
    }

    /// Sends an outbound `srtpNoSeq` RTP packet over the active group SFU socket.
    pub async fn send_group_sfu_rtp(&self, plain_rtp: &[u8]) -> Result<usize> {
        let rt = {
            let guard = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.group_call.sfu_runtime.clone()
        };
        let Some(runtime) = rt else {
            bail!("no active group SFU media runtime");
        };
        Ok(runtime.send_rtp_packet(plain_rtp).await?)
    }

    #[must_use]
    pub fn group_sfu_frames_received(&self) -> u64 {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard
            .group_call
            .sfu_runtime
            .as_ref()
            .map_or(0, |rt| rt.frames_received())
    }

    #[must_use]
    pub fn group_sfu_frames_mixed(&self) -> u64 {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard
            .group_call
            .sfu_runtime
            .as_ref()
            .map_or(0, |rt| rt.frames_mixed())
    }
}

impl CoreEngine {
    pub fn group_call_snapshot(&self) -> GroupCallStateSnapshot {
        self.call_manager.group_call_snapshot()
    }

    pub async fn start_group_call(
        &self,
        group_id: String,
        call_id: u32,
        member_ids: Vec<String>,
        is_video: bool,
    ) -> Result<()> {
        self.call_manager
            .start_group_call(group_id, call_id, member_ids, is_video)
            .await
    }

    pub async fn join_group_call_sfu(
        &self,
        req: GroupJoinSfuRequest,
        sfu_socket: UdpSocket,
        sfu_addr: SocketAddr,
        srtp: SrtpContext,
    ) -> Result<()> {
        self.call_manager
            .join_group_call_sfu(req, sfu_socket, sfu_addr, srtp)
            .await
    }

    pub async fn join_group_call_sfu_opus(
        &self,
        req: GroupJoinSfuRequest,
        sfu_socket: UdpSocket,
        sfu_addr: SocketAddr,
        srtp: SrtpContext,
    ) -> Result<()> {
        self.call_manager
            .join_group_call_sfu_opus(req, sfu_socket, sfu_addr, srtp)
            .await
    }

    pub async fn leave_group_call(&self, group_id: &str, call_id: u32) -> Result<()> {
        self.call_manager.leave_group_call(group_id, call_id).await
    }

    pub fn handle_group_call_ws_value(&self, value: &serde_json::Value) -> Option<GroupCallEvent> {
        self.call_manager.handle_group_call_ws_value(value)
    }

    pub fn drain_group_sfu_mixed_pcm(&self, out: &mut [i16]) -> bool {
        self.call_manager.drain_group_sfu_mixed_pcm(out)
    }

    pub async fn send_group_sfu_rtp(&self, plain_rtp: &[u8]) -> Result<usize> {
        self.call_manager.send_group_sfu_rtp(plain_rtp).await
    }

    #[must_use]
    pub fn group_sfu_frames_received(&self) -> u64 {
        self.call_manager.group_sfu_frames_received()
    }

    #[must_use]
    pub fn group_sfu_frames_mixed(&self) -> u64 {
        self.call_manager.group_sfu_frames_mixed()
    }
}
