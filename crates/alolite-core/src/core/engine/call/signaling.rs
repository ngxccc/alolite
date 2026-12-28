use std::sync::Arc;

use anyhow::Result;

use super::{BoxFuture, CallManager};
use crate::core::events::CoreEvent;
use alolite_call_media::engine::MediaLoopCmd;
use alolite_common::clock::now_ms;
use alolite_common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};
use alolite_protocol::call::signaling::{
    build_signal_relay_and_p2p_fields, CallSignalCode, CallSignalWireData, ExtendData,
};
use alolite_protocol::call::{CallDirection, CallEffect, CallEndReason, CallEvent, CallState};
use alolite_protocol::messaging::{CallOutcome, ChatMessage, MessageKind};

fn format_call_duration(duration_secs: u64) -> String {
    let mins = duration_secs / 60;
    let secs = duration_secs % 60;
    format!("{mins:02}:{secs:02}")
}

fn resolve_call_outcome(
    reason: CallEndReason,
    is_outgoing: bool,
    was_connected: bool,
) -> CallOutcome {
    if was_connected {
        return CallOutcome::Completed;
    }
    match reason {
        CallEndReason::Cancelled => {
            if is_outgoing {
                CallOutcome::Cancelled
            } else {
                CallOutcome::Missed
            }
        }
        CallEndReason::Rejected | CallEndReason::Busy => CallOutcome::Rejected,
        CallEndReason::RingTimeout => CallOutcome::Missed,
        CallEndReason::Normal
        | CallEndReason::PeerEnded
        | CallEndReason::HandledElsewhere
        | CallEndReason::MediaTimeout
        | CallEndReason::NetworkError => {
            if is_outgoing {
                CallOutcome::Cancelled
            } else {
                CallOutcome::Missed
            }
        }
    }
}

struct CallHistoryRecord<'a> {
    call_id: u32,
    peer_id: &'a str,
    peer_name: Option<&'a str>,
    is_outgoing: bool,
    was_connected: bool,
    duration_secs: u64,
    reason: CallEndReason,
    ts_ms: i64,
}

fn build_call_history_message(record: CallHistoryRecord<'_>) -> ChatMessage {
    let CallHistoryRecord {
        call_id,
        peer_id,
        peer_name,
        is_outgoing,
        was_connected,
        duration_secs,
        reason,
        ts_ms,
    } = record;
    let outcome = resolve_call_outcome(reason, is_outgoing, was_connected);
    let call_duration_secs = (outcome == CallOutcome::Completed).then_some(duration_secs);
    let text = match outcome {
        CallOutcome::Completed => {
            format!("Cuộc gọi thoại ({})", format_call_duration(duration_secs))
        }
        CallOutcome::Missed => "Cuộc gọi nhỡ".to_string(),
        CallOutcome::Rejected => {
            if is_outgoing {
                "Cuộc gọi bị từ chối".to_string()
            } else {
                "Đã từ chối cuộc gọi".to_string()
            }
        }
        CallOutcome::Cancelled => "Đã hủy cuộc gọi".to_string(),
    };
    let sender = if is_outgoing {
        "Tôi".to_string()
    } else {
        peer_name
            .filter(|n| !n.is_empty())
            .unwrap_or(peer_id)
            .to_string()
    };
    let sender_id = if is_outgoing {
        Some("0".to_string())
    } else {
        Some(peer_id.to_string())
    };
    ChatMessage {
        kind: MessageKind::Call,
        id: format!("call_{call_id}"),
        sender,
        sender_id,
        text,
        time: alolite_common::clock::message_time(ts_ms),
        is_outgoing,
        ts: ts_ms,
        call_outcome: Some(outcome),
        call_duration_secs,
        ..Default::default()
    }
}

impl CallManager {
    pub async fn start_call(
        self: &Arc<Self>,
        peer_id: String,
        peer_name: Option<String>,
        peer_avatar: Option<String>,
    ) -> Result<()> {
        self.start_call_with_type(peer_id, peer_name, peer_avatar, false)
            .await
    }

    pub async fn start_video_call(
        self: &Arc<Self>,
        peer_id: String,
        peer_name: Option<String>,
        peer_avatar: Option<String>,
    ) -> Result<()> {
        self.start_call_with_type(peer_id, peer_name, peer_avatar, true)
            .await
    }

    async fn start_call_with_type(
        self: &Arc<Self>,
        peer_id: String,
        peer_name: Option<String>,
        peer_avatar: Option<String>,
        is_video: bool,
    ) -> Result<()> {
        self.ensure_voice_call_supported()?;
        {
            let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if g.session.state() != CallState::Idle {
                return Err(TypedCoreError::with_reason(
                    CoreErrorCode::CallAlreadyActive,
                    CoreErrorReason::CallAlreadyActive,
                    "another call is already active",
                )
                .into());
            }
        }

        let call_type = u8::from(is_video);
        let resp = match self
            .signaling
            .request_call_with_type(&peer_id, call_type)
            .await
        {
            Ok(r) => r,
            Err(err) => {
                alolite_common::logger::log_error(
                    "call::signal",
                    &format!("start_call failed: {err}"),
                );
                return Err(err);
            }
        };
        let call_id = match resp.call_id_u32() {
            Some(id) => id,
            None => {
                alolite_common::logger::log_error(
                    "call::signal",
                    &format!(
                        "start_call response missing numeric callId (cmd={:?})",
                        resp.cmd
                    ),
                );
                return Err(TypedCoreError::with_reason(
                    CoreErrorCode::Protocol,
                    CoreErrorReason::CallServerMissingId,
                    "missing callId from server",
                )
                .into());
            }
        };
        let sess_id = resp
            .sess_id_str()
            .unwrap_or_else(|| format!("sess-{call_id}"));
        let srtp_mode = resp.parsed_extend_data().srtp_mode;
        let relays = resp.relay_servers();
        let p2p_cands = resp.p2p_candidates();
        let srtp_key = resp.srtp_key_material();
        let local_media_uid = resp.from_media_uid_u32();
        let peer_media_uid = resp.to_media_uid_u32();
        alolite_common::logger::call_debug(&format!(
            "[DEBUG-call] 11300_ok call_id={call_id} sess_len={} relays={} p2p={} has_srtp={} has_raw_rtp_ip={} has_from_uid={} has_to_uid={}",
            sess_id.len(),
            relays.len(),
            p2p_cands.len(),
            srtp_key.is_some(),
            resp.rtp_ip.is_some(),
            local_media_uid.is_some(),
            peer_media_uid.is_some(),
        ));

        let effects = {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let effects = g.session.apply(CallEvent::StartOutgoing {
                call_id,
                sess_id,
                peer_id,
                srtp_mode,
            })?;
            g.session.set_video(is_video);
            if is_video {
                g.session.set_camera_enabled(true);
            }
            g.peer_camera_enabled = false;
            g.peer_name = peer_name;
            g.peer_avatar = peer_avatar;
            g.local_media_uid = local_media_uid;
            g.peer_media_uid = peer_media_uid;
            g.relay_servers = relays;
            g.selected_relay = None;
            g.public_p2p_addr = None;
            g.p2p_candidates = p2p_cands;
            g.srtp_key = srtp_key;
            g.started_at_ms = None;
            effects
        };

        self.execute_call_effects(effects).await;
        Ok(())
    }

    pub async fn answer_call(self: &Arc<Self>, accept: bool) -> Result<()> {
        if accept {
            self.ensure_voice_call_supported()?;
        }
        let effects = {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let Some(cid) = g.session.call_id() else {
                return Err(TypedCoreError::with_reason(
                    CoreErrorCode::InvalidInput,
                    CoreErrorReason::NoIncomingCallRinging,
                    "no incoming call is currently ringing",
                )
                .into());
            };
            let ev = if accept {
                CallEvent::AcceptIncoming { call_id: cid }
            } else {
                CallEvent::RejectIncoming { call_id: cid }
            };
            g.session.apply(ev)?
        };
        self.execute_call_effects(effects).await;
        Ok(())
    }

    pub async fn end_call(self: &Arc<Self>) -> Result<()> {
        let effects = {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            g.session.apply(CallEvent::LocalEnd)?
        };
        if effects.is_empty() {
            return Ok(());
        }
        self.execute_call_effects(effects).await;
        Ok(())
    }

    pub async fn set_muted(self: &Arc<Self>, muted: bool) -> Result<()> {
        let effects = {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            g.session.apply(CallEvent::SetMuted { muted })?
        };
        if effects.is_empty() {
            return Ok(());
        }
        self.execute_call_effects(effects).await;
        Ok(())
    }

    pub async fn set_held(self: &Arc<Self>, held: bool) -> Result<()> {
        let effects = {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            g.session.apply(CallEvent::SetHeld { held })?
        };
        if effects.is_empty() {
            return Ok(());
        }
        self.execute_call_effects(effects).await;
        Ok(())
    }

    pub async fn set_camera_enabled(self: &Arc<Self>, enabled: bool) -> Result<()> {
        let effects = {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            g.session.apply(CallEvent::SetCameraEnabled { enabled })?
        };
        if effects.is_empty() {
            return Ok(());
        }
        self.execute_call_effects(effects).await;
        Ok(())
    }

    pub async fn set_screen_share_enabled(self: &Arc<Self>, enabled: bool) -> Result<()> {
        let effects = {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            g.session
                .apply(CallEvent::SetScreenShareEnabled { enabled })?
        };
        if effects.is_empty() {
            return Ok(());
        }
        self.execute_call_effects(effects).await;
        Ok(())
    }

    pub async fn handle_signal_with_peer(
        self: &Arc<Self>,
        signal: CallSignalWireData,
        resolved_peer: Option<(Option<String>, Option<String>)>,
    ) {
        let Some(code) = signal.signal_code() else {
            return;
        };
        let Some(call_id) = signal.call_id_u32() else {
            return;
        };

        if self.sink.is_headless() {
            if code == CallSignalCode::RequestCall {
                alolite_common::logger::log_error(
                    "call::headless",
                    &format!("ignored incoming 401 invite call_id={call_id}"),
                );
            }
            return;
        }

        let effects = match code {
            CallSignalCode::RequestCall => {
                let is_video = signal.is_video_call();
                let peer_id = signal
                    .caller_id_str()
                    .or_else(|| signal.callee_id_str())
                    .unwrap_or_default();
                if peer_id.is_empty() {
                    return;
                }
                let sess_id = signal
                    .sess_id_str()
                    .unwrap_or_else(|| format!("sess-{call_id}"));
                let srtp_mode = signal.parsed_extend_data().srtp_mode;
                let relays = signal.relay_servers();
                let p2p_cands = signal.p2p_candidates();
                let srtp_key = signal.srtp_key_material();
                let local_media_uid = signal.to_media_uid_u32();
                let peer_media_uid = signal.from_media_uid_u32();
                let (resolved_name, resolved_avatar) = resolved_peer
                    .unwrap_or_else(|| (signal.peer_display_name(), signal.peer_avatar_url()));

                let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if g.is_ended_call(call_id) {
                    alolite_common::logger::call_debug(&format!(
                        "[DEBUG-call] ignored late 401 for ended call_id={call_id}"
                    ));
                    return;
                }
                let was_idle = g.session.state() == CallState::Idle;
                let res = g.session.apply(CallEvent::IncomingInvite {
                    call_id,
                    sess_id,
                    peer_id,
                    srtp_mode,
                });
                match res {
                    Ok(effs) => {
                        if was_idle && g.session.state() == CallState::IncomingRinging {
                            g.session.set_video(is_video);
                            g.peer_camera_enabled = false;
                            g.peer_name = resolved_name;
                            g.peer_avatar = resolved_avatar;
                            g.local_media_uid = local_media_uid;
                            g.peer_media_uid = peer_media_uid;
                            g.relay_servers = relays;
                            g.selected_relay = None;
                            g.public_p2p_addr = None;
                            g.p2p_candidates = p2p_cands;
                            g.srtp_key = srtp_key;
                            g.started_at_ms = None;
                        }
                        effs
                    }
                    Err(_) => return,
                }
            }
            CallSignalCode::RingRing => {
                let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                g.session
                    .apply(CallEvent::PeerRingRing { call_id })
                    .unwrap_or_default()
            }
            CallSignalCode::Answer => {
                let accepted = signal.status_i64().unwrap_or(0) == 0;
                let relays = signal.relay_servers();
                let p2p_cands = signal.p2p_candidates();
                let srtp_key = signal.srtp_key_material();
                let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if accepted {
                    if !relays.is_empty() {
                        g.relay_servers = relays;
                    }
                    if !p2p_cands.is_empty() {
                        g.p2p_candidates = p2p_cands;
                    }
                    if srtp_key.is_some() {
                        g.srtp_key = srtp_key;
                    }
                }
                if !accepted || g.session.state() == CallState::IncomingRinging {
                    g.remember_ended_call(call_id);
                }
                g.session
                    .apply(CallEvent::PeerAnswered { call_id, accepted })
                    .unwrap_or_default()
            }
            CallSignalCode::Cancel => {
                let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                g.remember_ended_call(call_id);
                g.session
                    .apply(CallEvent::PeerCancelled { call_id })
                    .unwrap_or_default()
            }
            CallSignalCode::EndCall => {
                let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                g.remember_ended_call(call_id);
                g.session
                    .apply(CallEvent::PeerEnded { call_id })
                    .unwrap_or_default()
            }
            CallSignalCode::HoldReq | CallSignalCode::UnholdReq => {
                let ack = {
                    let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    if g.session.call_id() == Some(call_id) {
                        Some((
                            g.session.peer_id().unwrap_or_default().to_string(),
                            g.session.sess_id().unwrap_or_default().to_string(),
                        ))
                    } else {
                        None
                    }
                };
                if let Some((peer_id, sess_id)) = ack {
                    let signaling = Arc::clone(&self.signaling);
                    let hold = code == CallSignalCode::HoldReq;
                    tokio::spawn(async move {
                        if let Err(e) = signaling.ack_hold(hold, &peer_id, call_id, &sess_id).await
                        {
                            alolite_common::logger::log_error(
                                "call::signal",
                                &format!("hold/unhold ack failed: {e}"),
                            );
                        }
                    });
                }
                return;
            }
            CallSignalCode::Conf => {
                let peer_muted_upd = signal.peer_muted_update();
                let peer_cam_upd = signal.peer_camera_update();
                if peer_muted_upd.is_some() || peer_cam_upd.is_some() {
                    let changed = {
                        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                        if g.session.call_id() == Some(call_id) {
                            let mut any = false;
                            if let Some(peer_muted) = peer_muted_upd {
                                if g.peer_muted != peer_muted {
                                    g.peer_muted = peer_muted;
                                    any = true;
                                }
                            }
                            if let Some(peer_cam) = peer_cam_upd {
                                if g.peer_camera_enabled != peer_cam {
                                    g.peer_camera_enabled = peer_cam;
                                    any = true;
                                }
                            }
                            any
                        } else {
                            false
                        }
                    };
                    if changed {
                        self.emit_snapshot(None);
                    }
                }
                return;
            }
            _ => return,
        };

        if !effects.is_empty() {
            self.execute_call_effects(effects).await;
        }
    }

    pub(super) fn execute_call_effects(
        self: &Arc<Self>,
        effects: Vec<CallEffect>,
    ) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            alolite_common::logger::call_debug(&format!(
                "[DEBUG-call] execute_effects count={} effects={effects:?}",
                effects.len()
            ));
            let mut needs_teardown_complete = false;
            let mut finished_reason: Option<CallEndReason> = None;

            for eff in effects {
                match eff {
                    CallEffect::StateChanged(new_state) => {
                        match new_state {
                            CallState::OutgoingRinging | CallState::IncomingRinging => {
                                self.arm_ring_timer();
                            }
                            CallState::Connecting => {
                                self.cancel_ring_timer();
                            }
                            CallState::Active => {
                                self.cancel_ring_timer();
                                let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                                if g.started_at_ms.is_none() {
                                    g.started_at_ms = Some(now_ms() as i64);
                                }
                            }
                            CallState::Ending | CallState::Idle => {
                                self.cancel_ring_timer();
                            }
                        }
                        self.emit_snapshot(finished_reason);
                    }
                    CallEffect::SendSignal(sig) => {
                        self.dispatch_outbound_signal(sig).await;
                    }
                    CallEffect::RejectBusy {
                        call_id,
                        sess_id,
                        peer_id,
                    } => {
                        let signaling = Arc::clone(&self.signaling);
                        tokio::spawn(async move {
                            if let Err(err) =
                                signaling.reject_busy(&peer_id, call_id, &sess_id).await
                            {
                                alolite_common::logger::log_error(
                                    "call::signal",
                                    &format!(
                                        "busy reject answer_call failed (call_id={call_id}): {err}"
                                    ),
                                );
                            }
                        });
                    }
                    CallEffect::StartZrtpAndMedia => {
                        self.stop_mic_test_async().await;
                        self.start_media_loop().await;
                    }
                    CallEffect::StopZrtpAndMedia { send_end_call_pkt } => {
                        self.stop_media_loop(send_end_call_pkt).await;
                        needs_teardown_complete = true;
                    }
                    CallEffect::MuteChanged(muted) => {
                        let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(ref handle) = g.media_handle {
                            handle.send_cmd(MediaLoopCmd::SetMuted(muted));
                        }
                        drop(g);
                        self.emit_snapshot(None);
                    }
                    CallEffect::HoldChanged(held) => {
                        let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(ref handle) = g.media_handle {
                            handle.send_cmd(MediaLoopCmd::SetHeld(held));
                        }
                        drop(g);
                        self.emit_snapshot(None);
                    }
                    CallEffect::CameraChanged(enabled) => {
                        let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(ref handle) = g.media_handle {
                            handle.send_cmd(MediaLoopCmd::SetCameraEnabled(enabled));
                        }
                        drop(g);
                        self.emit_snapshot(None);
                    }
                    CallEffect::ScreenShareChanged(enabled) => {
                        let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(ref handle) = g.media_handle {
                            handle.send_cmd(MediaLoopCmd::SetScreenShareEnabled(enabled));
                        }
                        drop(g);
                        self.emit_snapshot(None);
                    }
                    CallEffect::CallFinished { reason, .. } => {
                        finished_reason = Some(reason);
                    }
                }
            }

            if needs_teardown_complete {
                let (
                    call_id,
                    sess_id,
                    peer_id,
                    peer_name,
                    is_outgoing,
                    was_connected,
                    duration_secs,
                    teardown_effects,
                ) = {
                    let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    let cid = g.session.call_id().unwrap_or(0);
                    let sid = g.session.sess_id().unwrap_or_default().to_string();
                    let pid = g.session.peer_id().unwrap_or_default().to_string();
                    let pname = g.peer_name.clone();
                    let outgoing = g.session.direction() == Some(CallDirection::Outgoing);
                    let connected = g.started_at_ms.is_some();
                    let dur = g
                        .started_at_ms
                        .map(|st| (((now_ms() as i64) - st).max(0) / 1000) as u64)
                        .unwrap_or(0);
                    let effs = g
                        .session
                        .apply(CallEvent::TeardownComplete)
                        .unwrap_or_default();
                    g.remember_ended_call(cid);
                    g.peer_muted = false;
                    g.peer_camera_enabled = false;
                    g.peer_name = None;
                    g.peer_avatar = None;
                    g.local_media_uid = None;
                    g.peer_media_uid = None;
                    g.relay_servers.clear();
                    g.selected_relay = None;
                    g.public_p2p_addr = None;
                    g.p2p_candidates.clear();
                    g.srtp_key = None;
                    g.started_at_ms = None;
                    (cid, sid, pid, pname, outgoing, connected, dur, effs)
                };

                let mut end_reason_for_idle = None;
                for eff in teardown_effects {
                    match eff {
                        CallEffect::SendSignal(CallSignalCode::LogEndCall) => {
                            if call_id != 0 && !peer_id.is_empty() {
                                if let Err(err) = self
                                    .signaling
                                    .log_end_call(&peer_id, call_id, &sess_id, duration_secs)
                                    .await
                                {
                                    alolite_common::logger::log_error(
                                        "call::signal",
                                        &format!("log_end_call failed (call_id={call_id}): {err}"),
                                    );
                                }
                            }
                        }
                        CallEffect::CallFinished { reason, .. } => {
                            end_reason_for_idle = Some(reason);
                        }
                        CallEffect::StateChanged(CallState::Idle) => {
                            if call_id != 0
                                && !peer_id.is_empty()
                                && end_reason_for_idle != Some(CallEndReason::HandledElsewhere)
                            {
                                let reason = end_reason_for_idle.unwrap_or(CallEndReason::Normal);
                                let msg = build_call_history_message(CallHistoryRecord {
                                    call_id,
                                    peer_id: &peer_id,
                                    peer_name: peer_name.as_deref(),
                                    is_outgoing,
                                    was_connected,
                                    duration_secs,
                                    reason,
                                    ts_ms: now_ms() as i64,
                                });
                                if let Some(ref store) = self.store {
                                    store.persist_call_history(&peer_id, &msg).await;
                                }
                                self.sink.emit(CoreEvent::CallHistoryRecorded {
                                    thread_id: peer_id.clone(),
                                    msg,
                                });
                            }
                            self.emit_snapshot(end_reason_for_idle);
                        }
                        _ => {}
                    }
                }
            }
        })
    }

    async fn dispatch_outbound_signal(self: &Arc<Self>, sig: CallSignalCode) {
        let (call_id, sess_id, peer_id, is_muted, is_camera_enabled, is_ending, ext) = {
            let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let (server_addr, extra_info) =
                if matches!(sig, CallSignalCode::Request | CallSignalCode::Answer) {
                    build_signal_relay_and_p2p_fields(
                        g.selected_relay.as_ref(),
                        &g.relay_servers,
                        g.public_p2p_addr.as_deref(),
                    )
                } else {
                    (None, None)
                };
            (
                g.session.call_id().unwrap_or(0),
                g.session.sess_id().unwrap_or_default().to_string(),
                g.session.peer_id().unwrap_or_default().to_string(),
                g.session.is_muted(),
                g.session.is_camera_enabled() || g.session.is_screen_sharing(),
                g.session.state() == CallState::Ending,
                ExtendData {
                    server_addr,
                    extra_info,
                    ..ExtendData::default()
                }
                .with_video(g.session.is_video()),
            )
        };
        if call_id == 0 || peer_id.is_empty() {
            return;
        }
        if sig == CallSignalCode::Request && is_ending {
            return;
        }
        alolite_common::logger::call_debug(&format!(
            "[DEBUG-call] send_signal sig={sig:?} call_id={call_id} has_server_addr={} has_extra_info={} has_audio_codec={}",
            ext.server_addr.is_some(),
            ext.extra_info.is_some(),
            ext.audio_codec.is_some()
        ));

        let res = self
            .signaling
            .send_signal(
                sig,
                &peer_id,
                call_id,
                &sess_id,
                is_muted,
                is_camera_enabled,
                is_ending,
                ext,
            )
            .await;

        alolite_common::logger::call_debug(&format!(
            "[DEBUG-call] send_signal_done sig={sig:?} ok={}",
            res.is_ok()
        ));
        if let Err(e) = res {
            alolite_common::logger::call_debug(&format!(
                "[DEBUG-call] send_signal_err sig={sig:?} err={e}"
            ));
            alolite_common::logger::log_error(
                "call::signal",
                &format!("signal {sig:?} failed: {e}"),
            );
            if sig == CallSignalCode::Request {
                let (state_before, effects) = {
                    let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    let state_before = g.session.state();
                    // Only tear down an outgoing ringing call when 11301 Request fails;
                    // for incoming calls, log the error loudly without killing the ringing modal.
                    let effects = if matches!(state_before, CallState::OutgoingRinging) {
                        g.session.apply(CallEvent::RingTimeout).unwrap_or_default()
                    } else {
                        Vec::new()
                    };
                    (state_before, effects)
                };
                if !effects.is_empty() {
                    self.cancel_ring_timer();
                    self.execute_call_effects(effects).await;
                } else {
                    alolite_common::logger::log_error(
                        "call::signal",
                        &format!(
                            "11301 Request failed while in state {state_before:?}; keeping session alive: {e}"
                        ),
                    );
                }
            }
        }
    }

    fn arm_ring_timer(self: &Arc<Self>) {
        self.cancel_ring_timer();
        let mgr = Arc::clone(self);
        let timeout = self.ring_timeout;
        let handle = tokio::spawn(async move {
            tokio::time::sleep(timeout).await;
            let effects = {
                let mut g = mgr.state.lock().unwrap_or_else(|e| e.into_inner());
                g.ring_timer_task = None;
                g.session.apply(CallEvent::RingTimeout).unwrap_or_default()
            };
            if !effects.is_empty() {
                mgr.execute_call_effects(effects).await;
            }
        });
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        g.ring_timer_task = Some(handle);
    }

    fn cancel_ring_timer(&self) {
        let handle = {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            g.ring_timer_task.take()
        };
        if let Some(h) = handle {
            h.abort();
        }
    }
}
