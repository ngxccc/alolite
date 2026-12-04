use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use tokio::sync::mpsc;

use super::store_handle::StoreHandle;
use super::CoreEngine;
use crate::clock::now_ms;
use crate::core::events::{CallPhase, CoreEvent, CoreEventSink, NoopEventSink};
use crate::protocol::call::signaling::{
    answer_call, build_signal_relay_and_p2p_fields, cancel_call, end_call as send_end_call_http,
    hold_request, hold_response, log_end_call, request_call, send_answer_ack, send_conf,
    send_request, send_ring_ring, unhold_request, unhold_response, CallSignalCode,
    CallSignalWireData, ExtendData, RelayServerAddr, SrtpKeyMaterial,
};
use crate::protocol::call::{
    CallDirection, CallEffect, CallEndReason, CallEvent, CallSession, CallState,
};
use crate::protocol::messaging::{CallOutcome, ChatMessage, MessageKind};
use crate::protocol::session::Session;
use crate::services::call_media::engine::{
    start_mic_test, CallAudioLevelState, CallAudioMode, CallMediaConfig, CallMediaEngine,
    CallMediaHandle, MediaLoopCmd, MediaLoopEvent, MicTestHandle,
};
use crate::services::call_media::normalize_device_id;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Outbound VoIP signaling port injected into [`CallManager`] (`INV-9`).
pub trait CallSignalingTransport: Send + Sync {
    fn local_uid_u32(&self) -> BoxFuture<'_, u32>;

    fn request_call<'a>(&'a self, peer_id: &'a str) -> BoxFuture<'a, Result<CallSignalWireData>>;

    fn request_call_with_type<'a>(
        &'a self,
        peer_id: &'a str,
        call_type: u8,
    ) -> BoxFuture<'a, Result<CallSignalWireData>> {
        let _ = call_type;
        self.request_call(peer_id)
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "mirrors Zalo 11300/12006 signaling wire frame fields"
    )]
    fn send_signal<'a>(
        &'a self,
        sig: CallSignalCode,
        peer_id: &'a str,
        call_id: u32,
        sess_id: &'a str,
        is_muted: bool,
        is_camera_enabled: bool,
        is_ending: bool,
        ext: ExtendData,
    ) -> BoxFuture<'a, Result<()>>;

    fn reject_busy<'a>(
        &'a self,
        peer_id: &'a str,
        call_id: u32,
        sess_id: &'a str,
    ) -> BoxFuture<'a, Result<()>>;

    fn log_end_call<'a>(
        &'a self,
        peer_id: &'a str,
        call_id: u32,
        sess_id: &'a str,
        duration_secs: u64,
    ) -> BoxFuture<'a, Result<()>>;

    fn ack_hold<'a>(
        &'a self,
        hold: bool,
        peer_id: &'a str,
        call_id: u32,
        sess_id: &'a str,
    ) -> BoxFuture<'a, Result<()>>;
}

pub struct SessionCallSignalingTransport {
    session: Arc<StdMutex<Session>>,
}

impl SessionCallSignalingTransport {
    pub fn new(session: Arc<StdMutex<Session>>) -> Self {
        Self { session }
    }

    fn snapshot(&self) -> Session {
        self.session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl CallSignalingTransport for SessionCallSignalingTransport {
    fn local_uid_u32(&self) -> BoxFuture<'_, u32> {
        Box::pin(async move {
            let s = self.snapshot();
            s.login
                .as_ref()
                .and_then(|l| l.uin.parse::<u64>().ok())
                .unwrap_or(0) as u32
        })
    }

    fn request_call<'a>(&'a self, peer_id: &'a str) -> BoxFuture<'a, Result<CallSignalWireData>> {
        self.request_call_with_type(peer_id, 0)
    }

    fn request_call_with_type<'a>(
        &'a self,
        peer_id: &'a str,
        call_type: u8,
    ) -> BoxFuture<'a, Result<CallSignalWireData>> {
        Box::pin(async move {
            let s = self.snapshot();
            request_call(&s, peer_id, call_type, &ExtendData::default()).await
        })
    }

    fn send_signal<'a>(
        &'a self,
        sig: CallSignalCode,
        peer_id: &'a str,
        call_id: u32,
        sess_id: &'a str,
        is_muted: bool,
        is_camera_enabled: bool,
        is_ending: bool,
        ext: ExtendData,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let s = self.snapshot();
            if !s.has_live_credentials() {
                return Ok(());
            }
            match sig {
                CallSignalCode::Request => {
                    send_request(&s, peer_id, call_id, sess_id, &ext).await?;
                }
                CallSignalCode::RingRing => {
                    send_ring_ring(&s, peer_id, call_id, sess_id, 0).await?;
                }
                CallSignalCode::Answer => {
                    let status = if is_ending { 1 } else { 0 };
                    answer_call(&s, peer_id, call_id, sess_id, status, &ext).await?;
                }
                CallSignalCode::AnswerAck => {
                    send_answer_ack(&s, peer_id, call_id, sess_id).await?;
                }
                CallSignalCode::Cancel => {
                    cancel_call(&s, peer_id, call_id, sess_id).await?;
                }
                CallSignalCode::EndCall => {
                    send_end_call_http(&s, peer_id, call_id, sess_id, 0).await?;
                }
                CallSignalCode::HoldReq => {
                    hold_request(&s, peer_id, call_id, sess_id).await?;
                }
                CallSignalCode::UnholdReq => {
                    unhold_request(&s, peer_id, call_id, sess_id).await?;
                }
                CallSignalCode::Conf => {
                    // In Zalo's 12006 `/api/voicecall/conf` contract, `isOnMic: 1` means mic is muted
                    // on the peer's UI and `0` clears the mute indicator.
                    send_conf(&s, peer_id, call_id, is_camera_enabled, is_muted, None).await?;
                }
                _ => {}
            }
            Ok(())
        })
    }

    fn reject_busy<'a>(
        &'a self,
        peer_id: &'a str,
        call_id: u32,
        sess_id: &'a str,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let s = self.snapshot();
            if !s.has_live_credentials() {
                return Ok(());
            }
            answer_call(&s, peer_id, call_id, sess_id, 1, &ExtendData::default()).await?;
            Ok(())
        })
    }

    fn log_end_call<'a>(
        &'a self,
        peer_id: &'a str,
        call_id: u32,
        sess_id: &'a str,
        duration_secs: u64,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let s = self.snapshot();
            if !s.has_live_credentials() {
                return Ok(());
            }
            log_end_call(&s, peer_id, call_id, sess_id, duration_secs, 0).await?;
            Ok(())
        })
    }

    fn ack_hold<'a>(
        &'a self,
        hold: bool,
        peer_id: &'a str,
        call_id: u32,
        sess_id: &'a str,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let s = self.snapshot();
            if !s.has_live_credentials() {
                return Ok(());
            }
            if hold {
                hold_response(&s, peer_id, call_id, sess_id, 0).await?;
            } else {
                unhold_response(&s, peer_id, call_id, sess_id, 0).await?;
            }
            Ok(())
        })
    }
}

struct NoopCallSignalingTransport;

impl CallSignalingTransport for NoopCallSignalingTransport {
    fn local_uid_u32(&self) -> BoxFuture<'_, u32> {
        Box::pin(async { 0 })
    }

    fn request_call<'a>(&'a self, _peer_id: &'a str) -> BoxFuture<'a, Result<CallSignalWireData>> {
        Box::pin(async { bail!("no signaling transport configured") })
    }

    fn send_signal<'a>(
        &'a self,
        _sig: CallSignalCode,
        _peer_id: &'a str,
        _call_id: u32,
        _sess_id: &'a str,
        _is_muted: bool,
        _is_camera_enabled: bool,
        _is_ending: bool,
        _ext: ExtendData,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn reject_busy<'a>(
        &'a self,
        _peer_id: &'a str,
        _call_id: u32,
        _sess_id: &'a str,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn log_end_call<'a>(
        &'a self,
        _peer_id: &'a str,
        _call_id: u32,
        _sess_id: &'a str,
        _duration_secs: u64,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn ack_hold<'a>(
        &'a self,
        _hold: bool,
        _peer_id: &'a str,
        _call_id: u32,
        _sess_id: &'a str,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}

pub const DEFAULT_RING_TIMEOUT: Duration = Duration::from_secs(60);

pub const DEFAULT_MEDIA_WATCHDOG_TIMEOUT: Duration = Duration::from_secs(15);

pub const DEFAULT_ECHO_PROBE_TIMEOUT: Duration = Duration::from_millis(2000);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallSnapshot {
    pub phase: CallPhase,
    pub call_id: Option<u32>,
    pub peer_id: Option<String>,
    pub peer_name: Option<String>,
    pub peer_avatar: Option<String>,
    pub is_incoming: bool,
    pub is_muted: bool,
    pub is_held: bool,
    pub is_video: bool,
    pub is_camera_enabled: bool,
    pub peer_muted: bool,
    pub started_at_ms: Option<i64>,
    pub end_reason: Option<String>,
}

const ENDED_CALL_TTL: Duration = Duration::from_secs(90);
const MAX_ENDED_CALLS: usize = 64;

#[derive(Default)]
struct CallManagerState {
    session: CallSession,
    peer_name: Option<String>,
    peer_avatar: Option<String>,
    local_media_uid: Option<u32>,
    peer_media_uid: Option<u32>,
    relay_servers: Vec<RelayServerAddr>,
    selected_relay: Option<RelayServerAddr>,
    public_p2p_addr: Option<String>,
    p2p_candidates: Vec<SocketAddr>,
    srtp_key: Option<SrtpKeyMaterial>,
    started_at_ms: Option<i64>,
    ring_timer_task: Option<tokio::task::JoinHandle<()>>,
    media_handle: Option<CallMediaHandle>,
    media_event_task: Option<tokio::task::JoinHandle<()>>,
    selected_mic_id: Option<String>,
    selected_speaker_id: Option<String>,
    peer_muted: bool,
    peer_camera_enabled: bool,
    mic_test_handle: Option<MicTestHandle>,
    audio_device_opened_count: usize,
    ended_call_ids: std::collections::VecDeque<(u32, Instant)>,
}

impl CallManagerState {
    fn prune_ended_calls(&mut self, now: Instant) {
        while let Some((_, ts)) = self.ended_call_ids.front() {
            if now.duration_since(*ts) > ENDED_CALL_TTL {
                self.ended_call_ids.pop_front();
            } else {
                break;
            }
        }
    }

    fn remember_ended_call(&mut self, call_id: u32) {
        if call_id == 0 {
            return;
        }
        let now = Instant::now();
        self.prune_ended_calls(now);
        self.ended_call_ids.retain(|(id, _)| *id != call_id);
        self.ended_call_ids.push_back((call_id, now));
        while self.ended_call_ids.len() > MAX_ENDED_CALLS {
            self.ended_call_ids.pop_front();
        }
    }

    fn is_ended_call(&mut self, call_id: u32) -> bool {
        if call_id == 0 {
            return false;
        }
        self.prune_ended_calls(Instant::now());
        self.ended_call_ids.iter().any(|(id, _)| *id == call_id)
    }
}

/// Coordinates the single active 1-1 ZRTC [`CallSession`] outside `CoreEngine::session` (`INV-9`).
pub struct CallManager {
    state: StdMutex<CallManagerState>,
    ring_timeout: Duration,
    media_watchdog_timeout: Duration,
    echo_probe_timeout: Duration,
    audio_mode: CallAudioMode,
    srtp_drop_count: Arc<AtomicU64>,
    levels: CallAudioLevelState,
    signaling: Arc<dyn CallSignalingTransport>,
    store: Option<StoreHandle>,
    sink: Arc<dyn CoreEventSink>,
    dump_dir: std::path::PathBuf,
}

pub type CallCoordinator = CallManager;

impl Default for CallManager {
    fn default() -> Self {
        Self::new()
    }
}

impl CallManager {
    pub fn new() -> Self {
        Self {
            state: StdMutex::new(CallManagerState::default()),
            ring_timeout: DEFAULT_RING_TIMEOUT,
            media_watchdog_timeout: DEFAULT_MEDIA_WATCHDOG_TIMEOUT,
            echo_probe_timeout: DEFAULT_ECHO_PROBE_TIMEOUT,
            audio_mode: CallAudioMode::System,
            srtp_drop_count: Arc::new(AtomicU64::new(0)),
            levels: CallAudioLevelState::default(),
            signaling: Arc::new(NoopCallSignalingTransport),
            store: None,
            sink: Arc::new(NoopEventSink),
            dump_dir: std::env::temp_dir(),
        }
    }

    pub fn with_timeouts(
        ring_timeout: Duration,
        media_watchdog_timeout: Duration,
        echo_probe_timeout: Duration,
    ) -> Self {
        Self {
            state: StdMutex::new(CallManagerState::default()),
            ring_timeout,
            media_watchdog_timeout,
            echo_probe_timeout,
            audio_mode: CallAudioMode::Null,
            srtp_drop_count: Arc::new(AtomicU64::new(0)),
            levels: CallAudioLevelState::default(),
            signaling: Arc::new(NoopCallSignalingTransport),
            store: None,
            sink: Arc::new(NoopEventSink),
            dump_dir: std::env::temp_dir(),
        }
    }

    pub fn with_wiring(
        ring_timeout: Duration,
        media_watchdog_timeout: Duration,
        echo_probe_timeout: Duration,
        audio_mode: CallAudioMode,
        signaling: Arc<dyn CallSignalingTransport>,
        store: Option<StoreHandle>,
        sink: Arc<dyn CoreEventSink>,
    ) -> Self {
        Self {
            state: StdMutex::new(CallManagerState::default()),
            ring_timeout,
            media_watchdog_timeout,
            echo_probe_timeout,
            audio_mode,
            srtp_drop_count: Arc::new(AtomicU64::new(0)),
            levels: CallAudioLevelState::default(),
            signaling,
            store,
            sink,
            dump_dir: std::env::temp_dir(),
        }
    }

    #[must_use]
    pub fn with_dump_dir(mut self, dump_dir: impl Into<std::path::PathBuf>) -> Self {
        self.dump_dir = dump_dir.into();
        self
    }

    #[must_use]
    pub fn audio_mode(&self) -> CallAudioMode {
        self.audio_mode
    }

    /// Count of SRTP packets dropped due to authentication failure (`ADV-3`).
    pub fn srtp_drop_count(&self) -> u64 {
        self.srtp_drop_count.load(Ordering::Relaxed)
    }

    pub fn snapshot(&self) -> CallSnapshot {
        let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        snapshot_from_state(&g, None)
    }

    /// Tracks opened audio devices to verify the `EDGE-5` headless guard.
    pub fn audio_device_opened_count(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .audio_device_opened_count
    }

    /// Returns `(mic_id, speaker_id)` where `None` means system default.
    pub fn selected_devices(&self) -> (Option<String>, Option<String>) {
        let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        (g.selected_mic_id.clone(), g.selected_speaker_id.clone())
    }
}

fn to_call_phase(state: CallState) -> CallPhase {
    match state {
        CallState::Idle => CallPhase::Idle,
        CallState::OutgoingRinging => CallPhase::OutgoingRinging,
        CallState::IncomingRinging => CallPhase::IncomingRinging,
        CallState::Connecting => CallPhase::Connecting,
        CallState::Active => CallPhase::Active,
        CallState::Ending => CallPhase::Ending,
    }
}

fn end_reason_label(reason: CallEndReason) -> String {
    match reason {
        CallEndReason::Normal => "normal",
        CallEndReason::Cancelled => "cancelled",
        CallEndReason::Rejected => "rejected",
        CallEndReason::Busy => "busy",
        CallEndReason::RingTimeout => "ring_timeout",
        CallEndReason::MediaTimeout => "media_timeout",
        CallEndReason::PeerEnded => "peer_ended",
        CallEndReason::HandledElsewhere => "handled_elsewhere",
        CallEndReason::NetworkError => "network_error",
    }
    .to_string()
}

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
        time: crate::clock::message_time(ts_ms),
        is_outgoing,
        ts: ts_ms,
        call_outcome: Some(outcome),
        call_duration_secs,
        ..Default::default()
    }
}

fn snapshot_from_state(g: &CallManagerState, end_reason: Option<CallEndReason>) -> CallSnapshot {
    CallSnapshot {
        phase: to_call_phase(g.session.state()),
        call_id: g.session.call_id(),
        peer_id: g.session.peer_id().map(str::to_string),
        peer_name: g.peer_name.clone(),
        peer_avatar: g.peer_avatar.clone(),
        is_incoming: g.session.direction() == Some(CallDirection::Incoming),
        is_muted: g.session.is_muted(),
        is_held: g.session.is_held(),
        is_video: g.session.is_video(),
        is_camera_enabled: g.session.is_camera_enabled(),
        peer_muted: g.peer_muted,
        started_at_ms: g.started_at_ms,
        end_reason: end_reason.map(end_reason_label),
    }
}

impl CallManager {
    fn ensure_voice_call_supported(&self) -> Result<()> {
        if self.audio_mode == CallAudioMode::System
            && !crate::services::call_media::is_voice_call_supported()
        {
            let (_, reason) = crate::services::call_media::voice_call_capability();
            anyhow::bail!(
                "{}",
                reason.unwrap_or_else(|| "Gọi thoại hiện chưa hỗ trợ trên nền tảng này.".into())
            );
        }
        Ok(())
    }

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
                bail!("Đang có cuộc gọi khác");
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
                crate::logger::log_error("call::signal", &format!("start_call failed: {err}"));
                return Err(err);
            }
        };
        let call_id = match resp.call_id_u32() {
            Some(id) => id,
            None => {
                crate::logger::log_error(
                    "call::signal",
                    &format!(
                        "start_call response missing numeric callId (cmd={:?})",
                        resp.cmd
                    ),
                );
                bail!("Thiếu callId từ máy chủ");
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
        crate::logger::call_debug(&format!(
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
                bail!("Không có cuộc gọi đến nào đang đổ chuông");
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

    pub fn set_devices(&self, mic_id: Option<String>, speaker_id: Option<String>) {
        let norm_mic = normalize_device_id(mic_id.as_deref()).map(ToString::to_string);
        let norm_spk = normalize_device_id(speaker_id.as_deref()).map(ToString::to_string);
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        g.selected_mic_id = norm_mic.clone();
        g.selected_speaker_id = norm_spk.clone();
        if let Some(ref handle) = g.media_handle {
            handle.send_cmd(MediaLoopCmd::SetDevices {
                mic_id: norm_mic,
                speaker_id: norm_spk,
            });
        }
    }

    pub fn set_volume(&self, mic_pct: u8, speaker_pct: u8) {
        self.levels
            .mic_volume_pct
            .store(mic_pct.min(150), Ordering::Relaxed);
        self.levels
            .speaker_volume_pct
            .store(speaker_pct.min(150), Ordering::Relaxed);
    }

    pub fn set_audio_config(
        &self,
        auto_mic: bool,
        auto_speaker: bool,
        mic_pct: u8,
        speaker_pct: u8,
    ) {
        self.levels.auto_mic_agc.store(auto_mic, Ordering::Relaxed);
        self.levels
            .auto_speaker_agc
            .store(auto_speaker, Ordering::Relaxed);
        self.set_volume(mic_pct, speaker_pct);
    }

    pub fn apply_audio_settings(&self, settings: &crate::core::settings::AppSettings) {
        let norm_mic = normalize_device_id(Some(settings.selected_mic_device.as_str()))
            .map(ToString::to_string);
        let norm_spk = normalize_device_id(Some(settings.selected_speaker_device.as_str()))
            .map(ToString::to_string);
        let mic_pct = u8::try_from(settings.mic_gain_percent.min(150)).unwrap_or(100);
        let spk_pct = u8::try_from(settings.speaker_gain_percent.min(150)).unwrap_or(100);

        self.levels
            .auto_mic_agc
            .store(settings.auto_mic_agc, Ordering::Relaxed);
        self.levels
            .auto_speaker_agc
            .store(settings.auto_speaker_agc, Ordering::Relaxed);
        self.set_volume(mic_pct, spk_pct);

        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let changed = g.selected_mic_id != norm_mic || g.selected_speaker_id != norm_spk;
        g.selected_mic_id = norm_mic.clone();
        g.selected_speaker_id = norm_spk.clone();
        if changed {
            if let Some(ref handle) = g.media_handle {
                handle.send_cmd(MediaLoopCmd::SetDevices {
                    mic_id: norm_mic,
                    speaker_id: norm_spk,
                });
            }
        }
    }

    pub fn start_mic_test(
        &self,
        mic_id: Option<String>,
        auto_mic: bool,
        mic_pct: u8,
    ) -> Result<()> {
        self.ensure_voice_call_supported()?;
        self.stop_mic_test();
        let norm_mic = normalize_device_id(mic_id.as_deref()).map(ToString::to_string);
        {
            let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if g.session.state() != CallState::Idle {
                anyhow::bail!("Không thể thử micro khi đang có cuộc gọi");
            }
        }
        self.levels.auto_mic_agc.store(auto_mic, Ordering::Relaxed);
        self.levels
            .mic_volume_pct
            .store(mic_pct.min(150), Ordering::Relaxed);

        if !self.sink.is_headless() {
            let sink = Arc::clone(&self.sink);
            let handle = start_mic_test(
                norm_mic,
                self.audio_mode,
                &self.levels,
                move |mic_level, speaker_level, mic_gain_pct, speaker_gain_pct| {
                    sink.emit(CoreEvent::CallAudioLevels {
                        mic_level,
                        speaker_level,
                        mic_gain_pct,
                        speaker_gain_pct,
                    });
                },
            );
            if let Some(h) = handle {
                let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                g.mic_test_handle = Some(h);
            }
        }
        Ok(())
    }

    pub fn stop_mic_test(&self) {
        let handle = {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            g.mic_test_handle.take()
        };
        if let Some(h) = handle {
            if let Ok(rt) = tokio::runtime::Handle::try_current() {
                rt.spawn_blocking(move || h.stop());
            } else {
                h.stop();
            }
        }
        self.emit_mic_test_reset();
    }

    async fn stop_mic_test_async(&self) {
        let handle = {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            g.mic_test_handle.take()
        };
        if let Some(h) = handle {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "mic test teardown ignores JoinError if task already stopped"
            )]
            let _ = tokio::task::spawn_blocking(move || h.stop()).await;
        }
        self.emit_mic_test_reset();
    }

    fn emit_mic_test_reset(&self) {
        self.sink.emit(CoreEvent::CallAudioLevels {
            mic_level: 0,
            speaker_level: 0,
            mic_gain_pct: self.levels.live_mic_gain_pct.load(Ordering::Relaxed),
            speaker_gain_pct: self.levels.live_spk_gain_pct.load(Ordering::Relaxed),
        });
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
                crate::logger::log_error(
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
                    crate::logger::call_debug(&format!(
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
                            crate::logger::log_error(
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

    fn emit_snapshot(&self, end_reason: Option<CallEndReason>) {
        let snap = {
            let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            snapshot_from_state(&g, end_reason)
        };
        self.sink.emit(CoreEvent::CallStateChanged {
            phase: snap.phase,
            call_id: snap.call_id,
            peer_id: snap.peer_id,
            peer_name: snap.peer_name,
            peer_avatar: snap.peer_avatar,
            is_incoming: snap.is_incoming,
            is_muted: snap.is_muted,
            is_held: snap.is_held,
            peer_muted: snap.peer_muted,
            started_at_ms: snap.started_at_ms,
            end_reason: snap.end_reason,
        });
    }

    fn execute_call_effects(self: &Arc<Self>, effects: Vec<CallEffect>) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            crate::logger::call_debug(&format!(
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
                                crate::logger::log_error(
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
                                    crate::logger::log_error(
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

    async fn dispatch_outbound_signal(&self, sig: CallSignalCode) {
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
                g.session.is_camera_enabled(),
                g.session.state() == CallState::Ending,
                ExtendData {
                    server_addr,
                    extra_info,
                    ..ExtendData::default()
                },
            )
        };
        if call_id == 0 || peer_id.is_empty() {
            return;
        }
        crate::logger::call_debug(&format!(
            "[DEBUG-call] send_signal sig={sig:?} call_id={call_id}"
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

        crate::logger::call_debug(&format!(
            "[DEBUG-call] send_signal_done sig={sig:?} ok={}",
            res.is_ok()
        ));
        if let Err(e) = res {
            crate::logger::call_debug(&format!("[DEBUG-call] send_signal_err sig={sig:?} err={e}"));
            crate::logger::log_error("call::signal", &format!("signal {sig:?} failed: {e}"));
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

    async fn start_media_loop(self: &Arc<Self>) {
        let (
            already_running,
            call_id,
            sess_id,
            peer_id,
            is_caller,
            local_media_uid,
            peer_media_uid,
            relays,
            p2p_cands,
            srtp_key,
            init_mic,
            init_spk,
        ) = {
            let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            (
                g.media_handle.is_some(),
                g.session.call_id().unwrap_or(0),
                g.session.sess_id().unwrap_or_default().to_string(),
                g.session.peer_id().unwrap_or_default().to_string(),
                g.session.direction() == Some(CallDirection::Outgoing),
                g.local_media_uid,
                g.peer_media_uid,
                g.relay_servers.clone(),
                g.p2p_candidates.clone(),
                g.srtp_key.clone(),
                g.selected_mic_id.clone(),
                g.selected_speaker_id.clone(),
            )
        };
        if already_running {
            return;
        }

        let uid: u32 = match local_media_uid {
            Some(u) => u,
            None => self.signaling.local_uid_u32().await,
        };
        let peer_uid: u32 =
            peer_media_uid.unwrap_or_else(|| peer_id.parse::<u64>().unwrap_or(0) as u32);
        let audio_mode = if self.sink.is_headless() {
            CallAudioMode::Null
        } else {
            self.audio_mode
        };

        crate::logger::call_debug(&format!(
            "[DEBUG-call] media_loop_start call_id={call_id} is_caller={is_caller} relays={} has_local_media_uid={} has_peer_media_uid={} has_srtp={} init_mic={:?} init_spk={:?}",
            relays.len(),
            local_media_uid.is_some(),
            peer_media_uid.is_some(),
            srtp_key.is_some(),
            init_mic,
            init_spk,
        ));

        let config = CallMediaConfig {
            call_id,
            sess_id,
            is_caller,
            uid,
            relays,
            p2p_cands,
            peer_uid,
            srtp_key,
            init_mic,
            init_spk,
            echo_timeout: self.echo_probe_timeout,
            watchdog_timeout: self.media_watchdog_timeout,
            audio_mode,
            levels: self.levels.clone(),
            srtp_drop_count: Arc::clone(&self.srtp_drop_count),
            dump_dir: self.dump_dir.clone(),
        };

        let (event_tx, mut event_rx) = mpsc::unbounded_channel::<MediaLoopEvent>();
        let handle = CallMediaEngine::start(config, event_tx);
        let mgr = Arc::clone(self);
        let event_task = tokio::spawn(async move {
            while let Some(ev) = event_rx.recv().await {
                match ev {
                    MediaLoopEvent::RelaySelected {
                        relay,
                        public_p2p_addr,
                    } => {
                        let mut g = mgr.state.lock().unwrap_or_else(|e| e.into_inner());
                        g.selected_relay = Some(relay);
                        g.public_p2p_addr = public_p2p_addr;
                    }
                    MediaLoopEvent::MediaReady { call_id } => {
                        let effs = {
                            let mut g = mgr.state.lock().unwrap_or_else(|e| e.into_inner());
                            g.session
                                .apply(CallEvent::MediaReady { call_id })
                                .unwrap_or_default()
                        };
                        if !effs.is_empty() {
                            Box::pin(mgr.execute_call_effects(effs)).await;
                        }
                    }
                    MediaLoopEvent::MediaWatchdogTimeout => {
                        let effs = {
                            let mut g = mgr.state.lock().unwrap_or_else(|e| e.into_inner());
                            g.session
                                .apply(CallEvent::MediaWatchdogTimeout)
                                .unwrap_or_default()
                        };
                        if !effs.is_empty() {
                            let m = Arc::clone(&mgr);
                            tokio::spawn(async move {
                                Box::pin(m.execute_call_effects(effs)).await;
                            });
                        }
                    }
                    MediaLoopEvent::AudioDeviceOpened => {
                        let mut g = mgr.state.lock().unwrap_or_else(|e| e.into_inner());
                        g.audio_device_opened_count += 1;
                    }
                    MediaLoopEvent::AudioLevels {
                        mic_level,
                        speaker_level,
                        mic_gain_pct,
                        speaker_gain_pct,
                    } => {
                        mgr.sink.emit(CoreEvent::CallAudioLevels {
                            mic_level,
                            speaker_level,
                            mic_gain_pct,
                            speaker_gain_pct,
                        });
                    }
                    MediaLoopEvent::VideoFrame {
                        width,
                        height,
                        i420,
                        is_keyframe,
                    } => {
                        let _ = (width, height, i420, is_keyframe);
                    }
                }
            }
        });

        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        g.media_handle = Some(handle);
        g.media_event_task = Some(event_task);
    }

    async fn stop_media_loop(&self, send_end_call_pkt: bool) {
        let (handle, event_task) = {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            (g.media_handle.take(), g.media_event_task.take())
        };
        if let Some(h) = handle {
            h.stop(send_end_call_pkt).await;
        }
        if let Some(t) = event_task {
            t.abort();
        }
    }
}

impl CoreEngine {
    /// `INV-9`: never acquires `CoreEngine::session`.
    pub fn call_snapshot(&self) -> CallSnapshot {
        self.call_manager.snapshot()
    }

    pub async fn start_call(
        self: &Arc<Self>,
        peer_id: String,
        peer_name: Option<String>,
        peer_avatar: Option<String>,
    ) -> Result<()> {
        let (resolved_name, resolved_avatar) =
            self.resolve_call_peer(&peer_id, peer_name, peer_avatar);
        self.call_manager
            .start_call(peer_id, resolved_name, resolved_avatar)
            .await
    }

    pub async fn answer_call(self: &Arc<Self>, accept: bool) -> Result<()> {
        self.call_manager.answer_call(accept).await
    }

    /// Idempotent (`ADV-4`).
    pub async fn end_call(self: &Arc<Self>) -> Result<()> {
        self.call_manager.end_call().await
    }

    pub async fn set_call_muted(self: &Arc<Self>, muted: bool) -> Result<()> {
        self.call_manager.set_muted(muted).await
    }

    pub async fn set_call_held(self: &Arc<Self>, held: bool) -> Result<()> {
        self.call_manager.set_held(held).await
    }

    pub async fn start_video_call(
        self: &Arc<Self>,
        peer_id: String,
        peer_name: Option<String>,
        peer_avatar: Option<String>,
    ) -> Result<()> {
        let (resolved_name, resolved_avatar) =
            self.resolve_call_peer(&peer_id, peer_name, peer_avatar);
        self.call_manager
            .start_video_call(peer_id, resolved_name, resolved_avatar)
            .await
    }

    pub async fn set_call_camera_enabled(self: &Arc<Self>, enabled: bool) -> Result<()> {
        self.call_manager.set_camera_enabled(enabled).await
    }

    /// `None` or `"default"` selects the system default device.
    pub async fn set_call_devices(
        self: &Arc<Self>,
        mic_id: Option<String>,
        speaker_id: Option<String>,
    ) -> Result<()> {
        self.call_manager.set_devices(mic_id, speaker_id);
        self.persist_call_audio_settings();
        Ok(())
    }

    /// Clamps volume percentages to `0..=150`.
    pub fn set_call_volume(&self, mic_pct: u8, speaker_pct: u8) {
        self.call_manager.set_volume(mic_pct, speaker_pct);
    }

    /// Clamps volume percentages to `0..=150`.
    pub fn set_call_audio_config(
        &self,
        auto_mic: bool,
        auto_speaker: bool,
        mic_pct: u8,
        speaker_pct: u8,
    ) {
        self.call_manager
            .set_audio_config(auto_mic, auto_speaker, mic_pct, speaker_pct);
        self.persist_call_audio_settings();
    }

    pub fn apply_call_audio_settings(&self, settings: &crate::core::settings::AppSettings) {
        self.call_manager.apply_audio_settings(settings);
    }

    fn persist_call_audio_settings(&self) {
        if self.sink.is_headless() || self.call_manager.audio_mode == CallAudioMode::Null {
            return;
        }
        let (mic_id, spk_id) = self.call_manager.selected_devices();
        let auto_mic = self
            .call_manager
            .levels
            .auto_mic_agc
            .load(Ordering::Relaxed);
        let auto_speaker = self
            .call_manager
            .levels
            .auto_speaker_agc
            .load(Ordering::Relaxed);
        let mic_gain_percent = u32::from(
            self.call_manager
                .levels
                .mic_volume_pct
                .load(Ordering::Relaxed),
        );
        let speaker_gain_percent = u32::from(
            self.call_manager
                .levels
                .speaker_volume_pct
                .load(Ordering::Relaxed),
        );
        self.update_settings_with(|settings| {
            settings.selected_mic_device = mic_id.unwrap_or_default();
            settings.selected_speaker_device = spk_id.unwrap_or_default();
            settings.auto_mic_agc = auto_mic;
            settings.auto_speaker_agc = auto_speaker;
            settings.mic_gain_percent = mic_gain_percent;
            settings.speaker_gain_percent = speaker_gain_percent;
        });
    }

    pub fn start_call_mic_test(
        self: &Arc<Self>,
        mic_id: Option<String>,
        auto_mic: bool,
        mic_pct: u8,
    ) -> Result<()> {
        self.call_manager.start_mic_test(mic_id, auto_mic, mic_pct)
    }

    pub fn stop_call_mic_test(&self) {
        self.call_manager.stop_mic_test();
    }

    pub async fn handle_voip_signal(
        self: &Arc<Self>,
        _s_snap: &Session,
        signal: CallSignalWireData,
    ) {
        let resolved_peer = if signal.signal_code() == Some(CallSignalCode::RequestCall) {
            let peer_id = signal
                .caller_id_str()
                .or_else(|| signal.callee_id_str())
                .unwrap_or_default();
            Some(self.resolve_call_peer(
                &peer_id,
                signal.peer_display_name(),
                signal.peer_avatar_url(),
            ))
        } else {
            None
        };
        self.call_manager
            .handle_signal_with_peer(signal, resolved_peer)
            .await;
    }

    fn resolve_call_peer(
        &self,
        peer_id: &str,
        explicit_name: Option<String>,
        explicit_avatar: Option<String>,
    ) -> (Option<String>, Option<String>) {
        if explicit_name.is_some() {
            return (explicit_name, explicit_avatar);
        }
        let threads = self.known_threads_snapshot();
        let found_name = threads
            .iter()
            .find(|(id, _, _)| id == peer_id)
            .map(|(_, name, _)| name.clone());
        (found_name, explicit_avatar)
    }
}

#[cfg(test)]
#[allow(
    clippy::let_underscore_must_use,
    reason = "Test cleanup and mock relay sockets"
)]
mod tests {
    use super::*;
    use crate::core::events::CoreEventSink;
    use crate::protocol::call::zrtp::{ControlBody, ZRTPPacket, ZrtpCmd};
    use crate::services::call_media::engine::build_minimal_rtp;
    use serde_json::json;
    use tokio::net::UdpSocket;

    struct CollectSink(Arc<StdMutex<Vec<CoreEvent>>>);

    impl CoreEventSink for CollectSink {
        fn emit(&self, ev: CoreEvent) {
            self.0.lock().unwrap().push(ev);
        }
    }

    fn test_signal(cmd: u16, call_id: u32, caller_id: &str) -> CallSignalWireData {
        CallSignalWireData::from_value(&json!({
            "cmd": cmd,
            "callId": call_id,
            "sessId": format!("sess-{call_id}"),
            "callerId": caller_id,
            "calleeId": "self-1",
            "isVideo": 0,
            "extendData": "{\"srtpMode\":1,\"maxFT\":60}"
        }))
    }

    #[tokio::test]
    async fn headless_engine_ignores_401_and_never_opens_audio_device() {
        let session = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        let engine = CoreEngine::builder(session)
            .db_path(":memory:")
            .call_audio_mode(CallAudioMode::Null)
            .persist_settings(false)
            .build();
        let s_snap = engine
            .session_arc()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();

        engine
            .handle_voip_signal(&s_snap, test_signal(401, 1001, "peer-1"))
            .await;

        assert_eq!(engine.call_snapshot().phase, CallPhase::Idle);
        assert_eq!(engine.call_manager.audio_device_opened_count(), 0);
    }

    #[tokio::test]
    async fn incoming_401_emits_call_state_changed_and_enforces_single_call_invariant() {
        let events = Arc::new(StdMutex::new(Vec::new()));
        let sink = Arc::new(CollectSink(Arc::clone(&events)));
        let session = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        let engine = CoreEngine::builder(session)
            .db_path(":memory:")
            .sink(sink)
            .call_audio_mode(CallAudioMode::Null)
            .persist_settings(false)
            .build();
        let s_snap = engine
            .session_arc()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();

        engine
            .handle_voip_signal(&s_snap, test_signal(401, 2001, "peer-1"))
            .await;
        assert_eq!(engine.call_snapshot().phase, CallPhase::IncomingRinging);
        assert_eq!(engine.call_snapshot().call_id, Some(2001));

        engine
            .handle_voip_signal(&s_snap, test_signal(401, 2001, "peer-1"))
            .await;
        assert_eq!(engine.call_snapshot().call_id, Some(2001));

        engine
            .handle_voip_signal(&s_snap, test_signal(401, 2002, "peer-2"))
            .await;
        assert_eq!(engine.call_snapshot().call_id, Some(2001));
        assert_eq!(engine.call_snapshot().phase, CallPhase::IncomingRinging);

        let captured = events.lock().unwrap();
        assert!(captured.iter().any(|ev| matches!(
            ev,
            CoreEvent::CallStateChanged {
                phase: CallPhase::IncomingRinging,
                call_id: Some(2001),
                is_incoming: true,
                ..
            }
        )));
    }

    #[tokio::test]
    async fn ring_timeout_transitions_to_idle_and_emits_call_state_changed() {
        let events = Arc::new(StdMutex::new(Vec::new()));
        let sink = Arc::new(CollectSink(Arc::clone(&events)));
        let session = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        let engine = CoreEngine::builder(session)
            .db_path(":memory:")
            .sink(sink)
            .call_audio_mode(CallAudioMode::Null)
            .ring_timeout(Duration::from_millis(30))
            .media_watchdog_timeout(Duration::from_secs(15))
            .echo_probe_timeout(Duration::from_millis(50))
            .persist_settings(false)
            .build();
        let s_snap = engine
            .session_arc()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();

        engine
            .handle_voip_signal(&s_snap, test_signal(401, 3001, "peer-1"))
            .await;
        assert_eq!(engine.call_snapshot().phase, CallPhase::IncomingRinging);

        tokio::time::sleep(Duration::from_millis(80)).await;
        assert_eq!(engine.call_snapshot().phase, CallPhase::Idle);

        let captured = events.lock().unwrap();
        assert!(captured.iter().any(|ev| matches!(
            ev,
            CoreEvent::CallStateChanged {
                phase: CallPhase::Idle,
                end_reason: Some(r),
                ..
            } if r == "ring_timeout"
        )));
    }

    #[tokio::test]
    async fn media_watchdog_timeout_tears_down_active_call_to_idle() {
        let events = Arc::new(StdMutex::new(Vec::new()));
        let sink = Arc::new(CollectSink(Arc::clone(&events)));
        let session = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        let engine = CoreEngine::builder(session)
            .db_path(":memory:")
            .sink(sink)
            .call_audio_mode(CallAudioMode::Null)
            .ring_timeout(Duration::from_secs(60))
            .media_watchdog_timeout(Duration::from_millis(60))
            .echo_probe_timeout(Duration::from_millis(20))
            .persist_settings(false)
            .build();
        let s_snap = engine
            .session_arc()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();

        engine
            .handle_voip_signal(&s_snap, test_signal(401, 4001, "peer-1"))
            .await;
        engine.answer_call(true).await.unwrap();

        tokio::time::sleep(Duration::from_millis(320)).await;
        assert_eq!(engine.call_snapshot().phase, CallPhase::Idle);

        let captured = events.lock().unwrap();
        assert!(captured.iter().any(|ev| matches!(
            ev,
            CoreEvent::CallStateChanged {
                phase: CallPhase::Idle,
                end_reason: Some(r),
                ..
            } if r == "media_timeout"
        )));
    }

    #[tokio::test]
    async fn call_manager_is_isolated_from_session_mutex_and_end_is_idempotent() {
        let events = Arc::new(StdMutex::new(Vec::new()));
        let sink = Arc::new(CollectSink(Arc::clone(&events)));
        let session = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        let engine = CoreEngine::builder(session)
            .db_path(":memory:")
            .sink(sink)
            .call_audio_mode(CallAudioMode::Null)
            .persist_settings(false)
            .build();
        let s_snap = engine
            .session_arc()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();

        engine
            .handle_voip_signal(&s_snap, test_signal(401, 5001, "peer-1"))
            .await;

        let _session_guard = engine
            .session_arc()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(engine.call_snapshot().phase, CallPhase::IncomingRinging);
        drop(_session_guard);

        engine.end_call().await.unwrap();
        engine.end_call().await.unwrap();
        engine
            .handle_voip_signal(&s_snap, test_signal(409, 5001, "peer-1"))
            .await;
        assert_eq!(engine.call_snapshot().phase, CallPhase::Idle);
    }

    #[tokio::test]
    async fn media_loop_responds_to_0x7f_p2p_bind_and_accepts_direct_audio() {
        let peer_sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let peer_addr = peer_sock.local_addr().unwrap();

        let events = Arc::new(StdMutex::new(Vec::new()));
        let sink = Arc::new(CollectSink(Arc::clone(&events)));
        let session = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        let engine = CoreEngine::builder(session)
            .db_path(":memory:")
            .sink(sink)
            .call_audio_mode(CallAudioMode::Null)
            .ring_timeout(Duration::from_secs(60))
            .media_watchdog_timeout(Duration::from_millis(500))
            .echo_probe_timeout(Duration::from_millis(20))
            .persist_settings(false)
            .build();
        let s_snap = engine
            .session_arc()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();

        let sig = CallSignalWireData::from_value(&json!({
            "cmd": 401,
            "callId": 6001,
            "sessId": "sess-6001",
            "callerId": "peer-1",
            "calleeId": "self-1",
            "isVideo": 0,
            "extendData": {
                "srtpMode": 1,
                "maxFT": 60,
                "extraInfo": { "p2pAddr": format!("{}|{}", peer_addr.ip(), peer_addr.port()) }
            }
        }));
        engine.handle_voip_signal(&s_snap, sig).await;
        engine.answer_call(true).await.unwrap();

        let mut buf = [0u8; 256];
        let (n, engine_addr) =
            tokio::time::timeout(Duration::from_secs(2), peer_sock.recv_from(&mut buf))
                .await
                .expect("timed out waiting for P2P.BIND")
                .unwrap();
        let pkt = ZRTPPacket::decode(&buf[..n]).unwrap();
        assert!(matches!(
            pkt,
            ZRTPPacket::P2p {
                call_id: 6001,
                kind: crate::protocol::call::P2pKind::Bind,
                ..
            }
        ));

        let bind_peer = ZRTPPacket::p2p_bind_peer(
            0,
            6001,
            1,
            0,
            format!("{}|{}", engine_addr.ip(), engine_addr.port()),
        );
        peer_sock
            .send_to(&bind_peer.encode(), engine_addr)
            .await
            .unwrap();

        let (n2, _) = tokio::time::timeout(Duration::from_secs(2), peer_sock.recv_from(&mut buf))
            .await
            .expect("timed out waiting for P2P.BIND_ANSWER")
            .unwrap();
        let ans = ZRTPPacket::decode(&buf[..n2]).unwrap();
        assert!(matches!(
            ans,
            ZRTPPacket::P2p {
                call_id: 6001,
                kind: crate::protocol::call::P2pKind::BindAnswer,
                ..
            }
        ));

        let rtp = build_minimal_rtp(1, 1, &[0xf8, 0xff, 0xfe]);
        let p2p_audio = ZRTPPacket::p2p_audio(0, 6001, rtp);
        peer_sock
            .send_to(&p2p_audio.encode(), engine_addr)
            .await
            .unwrap();

        engine.end_call().await.unwrap();
        assert_eq!(engine.call_snapshot().phase, CallPhase::Idle);
    }

    #[tokio::test]
    async fn call_teardown_persists_message_kind_call_and_emits_event() {
        use crate::protocol::messaging::{CallOutcome, MessageKind};
        use crate::storage::MessageStore;

        let dir = std::env::temp_dir().join(format!("alolite_call_hist_{}", now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("history.db");
        let db_str = db_path.to_str().unwrap().to_string();

        let events = Arc::new(StdMutex::new(Vec::new()));
        let sink = Arc::new(CollectSink(Arc::clone(&events)));
        let session = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        let engine = CoreEngine::builder(session)
            .db_path(&db_str)
            .sink(sink)
            .call_audio_mode(CallAudioMode::Null)
            .ring_timeout(Duration::from_millis(60))
            .media_watchdog_timeout(Duration::from_millis(60))
            .echo_probe_timeout(Duration::from_millis(20))
            .persist_settings(false)
            .build();
        let s_snap = engine
            .session_arc()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();

        engine
            .handle_voip_signal(&s_snap, test_signal(401, 6001, "peer-hist-1"))
            .await;
        engine.answer_call(false).await.unwrap();
        assert_eq!(engine.call_snapshot().phase, CallPhase::Idle);

        engine
            .handle_voip_signal(&s_snap, test_signal(401, 6002, "peer-hist-1"))
            .await;
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let recorded = events.lock().unwrap().iter().any(|ev| {
                    matches!(
                        ev,
                        CoreEvent::CallHistoryRecorded { thread_id, msg }
                            if thread_id == "peer-hist-1" && msg.id == "call_6002"
                    )
                });
                if engine.call_snapshot().phase == CallPhase::Idle && recorded {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("ring timeout should return to Idle and emit CallHistoryRecorded for call_6002");
        assert_eq!(engine.call_snapshot().phase, CallPhase::Idle);

        {
            let captured = events.lock().unwrap();
            assert!(captured.iter().any(|ev| matches!(
                ev,
                CoreEvent::CallHistoryRecorded { thread_id, msg }
                    if thread_id == "peer-hist-1"
                        && msg.id == "call_6001"
                        && msg.kind == MessageKind::Call
                        && msg.call_outcome == Some(CallOutcome::Rejected)
            )));
            assert!(captured.iter().any(|ev| matches!(
                ev,
                CoreEvent::CallHistoryRecorded { thread_id, msg }
                    if thread_id == "peer-hist-1"
                        && msg.id == "call_6002"
                        && msg.kind == MessageKind::Call
                        && msg.call_outcome == Some(CallOutcome::Missed)
            )));
        }

        let store = MessageStore::open(&db_str).unwrap();
        let saved = store.messages_for("peer-hist-1", 10).unwrap();
        assert_eq!(saved.len(), 2);
        assert!(saved
            .iter()
            .any(|m| m.msg_id == "call_6001" && m.msg_type == "chat.call"));
        assert!(saved
            .iter()
            .any(|m| m.msg_id == "call_6002" && m.msg_type == "chat.call"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn set_call_muted_and_held_update_snapshot_and_emit_events() {
        let events = Arc::new(StdMutex::new(Vec::new()));
        let sink = Arc::new(CollectSink(Arc::clone(&events)));
        let session = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        let engine = CoreEngine::builder(session)
            .db_path(":memory:")
            .sink(sink)
            .call_audio_mode(CallAudioMode::Null)
            .persist_settings(false)
            .build();

        {
            let mut g = engine.call_manager.state.lock().unwrap();
            let _ = g
                .session
                .apply(CallEvent::IncomingInvite {
                    call_id: 6001,
                    sess_id: "s-6001".to_string(),
                    peer_id: "peer-6".to_string(),
                    srtp_mode: 1,
                })
                .unwrap();
            let _ = g
                .session
                .apply(CallEvent::AcceptIncoming { call_id: 6001 })
                .unwrap();
            let _ = g
                .session
                .apply(CallEvent::MediaReady { call_id: 6001 })
                .unwrap();
        }

        engine.set_call_muted(true).await.unwrap();
        assert!(engine.call_snapshot().is_muted);

        engine.set_call_held(true).await.unwrap();
        assert!(engine.call_snapshot().is_held);

        engine.set_call_held(false).await.unwrap();
        assert!(!engine.call_snapshot().is_held);

        let evs = events.lock().unwrap();
        assert!(evs.iter().any(|ev| matches!(
            ev,
            CoreEvent::CallStateChanged {
                phase: CallPhase::Active,
                is_muted: true,
                ..
            }
        )));
        assert!(evs.iter().any(|ev| matches!(
            ev,
            CoreEvent::CallStateChanged {
                phase: CallPhase::Active,
                is_held: true,
                ..
            }
        )));
    }

    #[tokio::test]
    async fn set_call_devices_stores_normalized_selection() {
        let events = Arc::new(StdMutex::new(Vec::new()));
        let sink = Arc::new(CollectSink(Arc::clone(&events)));
        let session = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        let engine = CoreEngine::builder(session)
            .db_path(":memory:")
            .sink(sink)
            .call_audio_mode(CallAudioMode::Null)
            .persist_settings(false)
            .build();

        engine
            .set_call_devices(
                Some("alsa_input.usb".to_string()),
                Some("default".to_string()),
            )
            .await
            .unwrap();

        let (mic, spk) = engine.call_manager.selected_devices();
        assert_eq!(mic.as_deref(), Some("alsa_input.usb"));
        assert_eq!(spk, None);
    }

    #[tokio::test]
    async fn outgoing_call_transitions_ringing_connecting_active_with_init_response_ok() {
        let relay_sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let relay_addr = relay_sock.local_addr().unwrap();

        let relay_task = tokio::spawn(async move {
            let mut buf = [0u8; 512];
            for _ in 0..4 {
                if let Ok(Ok((n, from))) =
                    tokio::time::timeout(Duration::from_secs(2), relay_sock.recv_from(&mut buf))
                        .await
                {
                    if let Ok(ZRTPPacket::Control { cmd, seq, uid, .. }) =
                        ZRTPPacket::decode(&buf[..n])
                    {
                        if cmd == ZrtpCmd::Echo as u16 {
                            let reply = ZRTPPacket::Control {
                                is_reply: true,
                                magic: 1,
                                field02: 0,
                                seq,
                                uid,
                                token: 0,
                                cmd,
                                sub_cmd: 0,
                                body: ControlBody::Raw(vec![0, 0, 0, 0]),
                            };
                            let _ = relay_sock.send_to(&reply.encode(), from).await;
                        } else if cmd == ZrtpCmd::InitCallCaller as u16 {
                            let reply = ZRTPPacket::Control {
                                is_reply: true,
                                magic: 1,
                                field02: 0,
                                seq,
                                uid,
                                token: 0x1234_5678,
                                cmd,
                                sub_cmd: 0,
                                body: ControlBody::Raw(vec![0, 0, 0, 0]),
                            };
                            let _ = relay_sock.send_to(&reply.encode(), from).await;
                            break;
                        }
                    }
                }
            }
        });

        let events = Arc::new(StdMutex::new(Vec::new()));
        let sink = Arc::new(CollectSink(Arc::clone(&events)));
        let session = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        let engine = CoreEngine::builder(session)
            .db_path(":memory:")
            .sink(sink)
            .call_audio_mode(CallAudioMode::Null)
            .ring_timeout(Duration::from_secs(60))
            .media_watchdog_timeout(Duration::from_secs(5))
            .echo_probe_timeout(Duration::from_millis(500))
            .persist_settings(false)
            .build();
        let s_snap = engine
            .session_arc()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();

        let start_effects = {
            let mut g = engine.call_manager.state.lock().unwrap();
            g.relay_servers = vec![RelayServerAddr {
                ip: relay_addr.ip().to_string(),
                port: relay_addr.port(),
                server_type: 0,
                rtcp_addr: None,
                rtp_ipv6: None,
                rtcp_ipv6: None,
            }];
            g.session
                .apply(CallEvent::StartOutgoing {
                    call_id: 7001,
                    sess_id: "sess-7001".to_string(),
                    peer_id: "peer-out-1".to_string(),
                    srtp_mode: 1,
                })
                .unwrap()
        };
        engine
            .call_manager
            .execute_call_effects(start_effects)
            .await;
        assert_eq!(engine.call_snapshot().phase, CallPhase::OutgoingRinging);
        assert!(engine.call_snapshot().started_at_ms.is_none());

        let ans_sig = CallSignalWireData::from_value(&json!({
            "cmd": 402,
            "callId": 7001,
            "sessId": "sess-7001",
            "callerId": "self-1",
            "calleeId": "peer-out-1",
            "status": 0,
            "isVideo": 0
        }));
        engine.handle_voip_signal(&s_snap, ans_sig).await;

        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if engine.call_snapshot().phase == CallPhase::Active {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("outgoing call should reach Active");

        let snap = engine.call_snapshot();
        assert_eq!(snap.phase, CallPhase::Active);
        assert!(snap.started_at_ms.is_some());

        engine.end_call().await.unwrap();
        let _ = relay_task.await;
    }

    #[tokio::test]
    async fn outgoing_call_ends_when_init_response_fails() {
        let relay_sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let relay_addr = relay_sock.local_addr().unwrap();

        let relay_task = tokio::spawn(async move {
            let mut buf = [0u8; 512];
            for _ in 0..4 {
                if let Ok(Ok((n, from))) =
                    tokio::time::timeout(Duration::from_secs(2), relay_sock.recv_from(&mut buf))
                        .await
                {
                    if let Ok(ZRTPPacket::Control { cmd, seq, uid, .. }) =
                        ZRTPPacket::decode(&buf[..n])
                    {
                        if cmd == ZrtpCmd::Echo as u16 {
                            let reply = ZRTPPacket::Control {
                                is_reply: true,
                                magic: 1,
                                field02: 0,
                                seq,
                                uid,
                                token: 0,
                                cmd,
                                sub_cmd: 0,
                                body: ControlBody::Raw(vec![0, 0, 0, 0]),
                            };
                            let _ = relay_sock.send_to(&reply.encode(), from).await;
                        } else if cmd == ZrtpCmd::InitCallCaller as u16 {
                            let reply = ZRTPPacket::Control {
                                is_reply: true,
                                magic: 1,
                                field02: 0,
                                seq,
                                uid,
                                token: 0,
                                cmd,
                                sub_cmd: 0,
                                body: ControlBody::Raw(vec![1, 0, 0, 0]),
                            };
                            let _ = relay_sock.send_to(&reply.encode(), from).await;
                            break;
                        }
                    }
                }
            }
        });

        let events = Arc::new(StdMutex::new(Vec::new()));
        let sink = Arc::new(CollectSink(Arc::clone(&events)));
        let session = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        let engine = CoreEngine::builder(session)
            .db_path(":memory:")
            .sink(sink)
            .call_audio_mode(CallAudioMode::Null)
            .ring_timeout(Duration::from_secs(60))
            .media_watchdog_timeout(Duration::from_secs(5))
            .echo_probe_timeout(Duration::from_millis(200))
            .persist_settings(false)
            .build();
        let s_snap = engine
            .session_arc()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();

        let start_effects = {
            let mut g = engine.call_manager.state.lock().unwrap();
            g.relay_servers = vec![RelayServerAddr {
                ip: relay_addr.ip().to_string(),
                port: relay_addr.port(),
                server_type: 0,
                rtcp_addr: None,
                rtp_ipv6: None,
                rtcp_ipv6: None,
            }];
            g.session
                .apply(CallEvent::StartOutgoing {
                    call_id: 7002,
                    sess_id: "sess-7002".to_string(),
                    peer_id: "peer-out-2".to_string(),
                    srtp_mode: 1,
                })
                .unwrap()
        };
        engine
            .call_manager
            .execute_call_effects(start_effects)
            .await;

        let ans_sig = CallSignalWireData::from_value(&json!({
            "cmd": 402,
            "callId": 7002,
            "sessId": "sess-7002",
            "callerId": "self-1",
            "calleeId": "peer-out-2",
            "status": 0,
            "isVideo": 0
        }));
        engine.handle_voip_signal(&s_snap, ans_sig).await;

        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if engine.call_snapshot().phase == CallPhase::Idle {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("call should transition to Idle when InitResponse fails");

        {
            let captured = events.lock().unwrap();
            assert!(!captured.iter().any(|ev| matches!(
                ev,
                CoreEvent::CallStateChanged {
                    phase: CallPhase::Active,
                    ..
                }
            )));
        }
        let _ = relay_task.await;
    }

    #[tokio::test]
    async fn forged_srtp_increments_drop_counter_and_does_not_reset_watchdog() {
        let peer_sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let peer_addr = peer_sock.local_addr().unwrap();

        let events = Arc::new(StdMutex::new(Vec::new()));
        let sink = Arc::new(CollectSink(Arc::clone(&events)));
        let session = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        let engine = CoreEngine::builder(session)
            .db_path(":memory:")
            .sink(sink)
            .call_audio_mode(CallAudioMode::Null)
            .ring_timeout(Duration::from_secs(60))
            .media_watchdog_timeout(Duration::from_millis(120))
            .echo_probe_timeout(Duration::from_millis(50))
            .persist_settings(false)
            .build();
        let s_snap = engine
            .session_arc()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();

        let sig = CallSignalWireData::from_value(&json!({
            "cmd": 401,
            "callId": 7003,
            "sessId": "sess-7003",
            "callerId": "peer-7003",
            "calleeId": "self-1",
            "isVideo": 0,
            "srtpKey": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
            "extendData": {
                "srtpMode": 1,
                "maxFT": 60,
                "extraInfo": { "p2pAddr": format!("{}|{}", peer_addr.ip(), peer_addr.port()) }
            }
        }));
        engine.handle_voip_signal(&s_snap, sig).await;
        engine.answer_call(true).await.unwrap();

        let mut buf = [0u8; 256];
        let (_n, engine_addr) =
            tokio::time::timeout(Duration::from_secs(2), peer_sock.recv_from(&mut buf))
                .await
                .unwrap()
                .unwrap();

        for i in 0..7u16 {
            let forged = ZRTPPacket::P2p {
                magic: 0x00,
                sender_role: 0,
                call_id: 7003,
                kind: crate::protocol::call::P2pKind::Audio,
                body: crate::protocol::call::zrtp::P2pBody::Media(vec![
                    0x80, 111, 0, i as u8, 0, 0, 0, 0, 0, 0, 0, 1, 0xaa, 0xbb,
                ]),
            };
            let _ = peer_sock.send_to(&forged.encode(), engine_addr).await;
            tokio::time::sleep(Duration::from_millis(30)).await;
        }

        tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                if engine.call_snapshot().phase == CallPhase::Idle {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("watchdog must fire despite forged SRTP packets");

        assert!(engine.call_manager.srtp_drop_count() >= 1);
    }

    #[tokio::test]
    async fn init_call_uses_32bit_media_uids_and_ignores_late_echo_replies() {
        let relay_sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let relay_addr = relay_sock.local_addr().unwrap();
        let observed_uids = Arc::new(StdMutex::new(None::<(u32, u32)>));
        let observed_uids_clone = Arc::clone(&observed_uids);

        let relay_task = tokio::spawn(async move {
            let mut buf = [0u8; 512];
            for _ in 0..4 {
                if let Ok(Ok((n, from))) =
                    tokio::time::timeout(Duration::from_secs(2), relay_sock.recv_from(&mut buf))
                        .await
                {
                    if let Ok(ZRTPPacket::Control {
                        cmd,
                        seq,
                        uid,
                        body,
                        ..
                    }) = ZRTPPacket::decode(&buf[..n])
                    {
                        if cmd == ZrtpCmd::Echo as u16 {
                            let reply = ZRTPPacket::Control {
                                is_reply: true,
                                magic: 1,
                                field02: 0,
                                seq,
                                uid,
                                token: 0,
                                cmd,
                                sub_cmd: 0,
                                body: ControlBody::Raw(vec![0xff, 0xff, 0xff, 0xff]),
                            };
                            let _ = relay_sock.send_to(&reply.encode(), from).await;
                            let _ = relay_sock.send_to(&reply.encode(), from).await;
                        } else if cmd == ZrtpCmd::InitCallCaller as u16 {
                            if let ControlBody::InitCall { peer_uid, .. } = body {
                                *observed_uids_clone.lock().unwrap() = Some((uid, peer_uid));
                            }
                            let mut resp_body = Vec::new();
                            resp_body.extend_from_slice(&0i32.to_le_bytes());
                            resp_body.extend_from_slice(&7010u32.to_le_bytes());
                            resp_body.extend_from_slice(&0xCAFE_BABEu32.to_le_bytes());
                            let pub_addr = b"203.0.113.9|49000";
                            resp_body.extend_from_slice(&(pub_addr.len() as u16).to_le_bytes());
                            resp_body.extend_from_slice(pub_addr);
                            let reply = ZRTPPacket::Control {
                                is_reply: true,
                                magic: 1,
                                field02: 0,
                                seq,
                                uid,
                                token: 0xCAFE_BABE,
                                cmd,
                                sub_cmd: 2,
                                body: ControlBody::Raw(resp_body),
                            };
                            let _ = relay_sock.send_to(&reply.encode(), from).await;
                            break;
                        }
                    }
                }
            }
        });

        let events = Arc::new(StdMutex::new(Vec::new()));
        let sink = Arc::new(CollectSink(Arc::clone(&events)));
        let session = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        let engine = CoreEngine::builder(session)
            .db_path(":memory:")
            .sink(sink)
            .call_audio_mode(CallAudioMode::Null)
            .ring_timeout(Duration::from_secs(60))
            .media_watchdog_timeout(Duration::from_secs(5))
            .echo_probe_timeout(Duration::from_millis(500))
            .persist_settings(false)
            .build();
        let _s_snap = engine
            .session_arc()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();

        let start_effects = {
            let mut g = engine.call_manager.state.lock().unwrap();
            g.local_media_uid = Some(314_159_265);
            g.peer_media_uid = Some(271_828_182);
            g.relay_servers = vec![RelayServerAddr {
                ip: relay_addr.ip().to_string(),
                port: relay_addr.port(),
                server_type: 1,
                rtcp_addr: Some(format!("{}:{}", relay_addr.ip(), relay_addr.port())),
                rtp_ipv6: None,
                rtcp_ipv6: None,
            }];
            g.session
                .apply(CallEvent::StartOutgoing {
                    call_id: 7010,
                    sess_id: "0123456789abcdef0123456789ABCDxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"
                        .to_string(),
                    peer_id: "8491234567890123456".to_string(),
                    srtp_mode: 1,
                })
                .unwrap()
        };
        engine
            .call_manager
            .execute_call_effects(start_effects)
            .await;

        let _ = relay_task.await;
        tokio::time::sleep(Duration::from_millis(40)).await;

        assert_eq!(
            *observed_uids.lock().unwrap(),
            Some((314_159_265, 271_828_182))
        );
        {
            let g = engine.call_manager.state.lock().unwrap();
            assert_eq!(g.public_p2p_addr.as_deref(), Some("203.0.113.9|49000"));
            assert!(g.selected_relay.is_some());
        }
        engine.end_call().await.unwrap();
    }

    #[tokio::test]
    async fn incoming_401_then_402_answer_closes_silently_and_suppresses_late_401_replay() {
        let events = Arc::new(StdMutex::new(Vec::new()));
        let sink = Arc::new(CollectSink(Arc::clone(&events)));
        let session = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        let engine = CoreEngine::builder(session)
            .db_path(":memory:")
            .sink(sink)
            .call_audio_mode(CallAudioMode::Null)
            .ring_timeout(Duration::from_secs(60))
            .media_watchdog_timeout(Duration::from_secs(5))
            .echo_probe_timeout(Duration::from_millis(500))
            .persist_settings(false)
            .build();
        let s_snap = engine
            .session_arc()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();

        engine
            .handle_voip_signal(&s_snap, test_signal(401, 8001, "peer-multi-1"))
            .await;
        assert_eq!(engine.call_snapshot().phase, CallPhase::IncomingRinging);

        engine
            .handle_voip_signal(&s_snap, test_signal(402, 8001, "peer-multi-1"))
            .await;
        assert_eq!(engine.call_snapshot().phase, CallPhase::Idle);

        {
            let ev_guard = events.lock().unwrap();
            assert!(!ev_guard
                .iter()
                .any(|e| matches!(e, CoreEvent::CallHistoryRecorded { .. })));
            assert!(ev_guard.iter().any(|e| matches!(
                e,
                CoreEvent::CallStateChanged {
                    phase: CallPhase::Idle,
                    end_reason: Some(reason),
                    ..
                } if reason == "handled_elsewhere"
            )));
        }

        engine
            .handle_voip_signal(&s_snap, test_signal(401, 8001, "peer-multi-1"))
            .await;
        assert_eq!(engine.call_snapshot().phase, CallPhase::Idle);
    }

    #[tokio::test]
    async fn conf_mute_audio_updates_peer_muted_and_settings_sync_devices() {
        let events = Arc::new(StdMutex::new(Vec::new()));
        let sink = Arc::new(CollectSink(Arc::clone(&events)));
        let session = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        let engine = CoreEngine::builder(session)
            .db_path(":memory:")
            .sink(sink)
            .call_audio_mode(CallAudioMode::Null)
            .ring_timeout(Duration::from_secs(60))
            .media_watchdog_timeout(Duration::from_secs(5))
            .echo_probe_timeout(Duration::from_millis(500))
            .persist_settings(false)
            .build();
        let settings = crate::core::settings::AppSettings {
            selected_mic_device: "mic-1".to_string(),
            selected_speaker_device: "spk-2".to_string(),
            auto_mic_agc: false,
            mic_gain_percent: 75,
            ..Default::default()
        };
        engine.apply_call_audio_settings(&settings);
        assert_eq!(
            engine.call_manager.selected_devices(),
            (Some("mic-1".to_string()), Some("spk-2".to_string()))
        );
        assert!(!engine
            .call_manager
            .levels
            .auto_mic_agc
            .load(Ordering::Relaxed));
        assert_eq!(
            engine
                .call_manager
                .levels
                .mic_volume_pct
                .load(Ordering::Relaxed),
            75
        );

        let s_snap = engine
            .session_arc()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        engine
            .handle_voip_signal(&s_snap, test_signal(401, 8100, "peer-mute-1"))
            .await;
        let conf_mute = CallSignalWireData::from_value(&serde_json::json!({
            "cmd": 604,
            "act": "mute_audio",
            "callId": 8100,
            "params": { "type": 1 }
        }));
        engine.handle_voip_signal(&s_snap, conf_mute).await;
        assert!(engine.call_snapshot().peer_muted);

        let conf_unmute = CallSignalWireData::from_value(&serde_json::json!({
            "cmd": 604,
            "act": "mute_audio",
            "callId": 8100,
            "params": { "type": 0 }
        }));
        engine.handle_voip_signal(&s_snap, conf_unmute).await;
        assert!(!engine.call_snapshot().peer_muted);
    }

    #[derive(Default)]
    struct FakeCallSignalingTransport {
        requested: StdMutex<Vec<String>>,
        sent: StdMutex<Vec<CallSignalCode>>,
        log_end_calls: StdMutex<Vec<(u32, u64)>>,
    }

    impl CallSignalingTransport for FakeCallSignalingTransport {
        fn local_uid_u32(&self) -> BoxFuture<'_, u32> {
            Box::pin(async { 1001 })
        }

        fn request_call<'a>(
            &'a self,
            peer_id: &'a str,
        ) -> BoxFuture<'a, Result<CallSignalWireData>> {
            let pid = peer_id.to_string();
            self.requested.lock().unwrap().push(pid.clone());
            Box::pin(async move {
                Ok(CallSignalWireData::from_value(&serde_json::json!({
                    "cmd": 401,
                    "callId": 9200,
                    "sessId": "sess-9200",
                    "calleeId": pid,
                    "extendData": { "srtpMode": 0 }
                })))
            })
        }

        fn send_signal<'a>(
            &'a self,
            sig: CallSignalCode,
            _peer_id: &'a str,
            _call_id: u32,
            _sess_id: &'a str,
            _is_muted: bool,
            _is_camera_enabled: bool,
            _is_ending: bool,
            _ext: ExtendData,
        ) -> BoxFuture<'a, Result<()>> {
            self.sent.lock().unwrap().push(sig);
            Box::pin(async { Ok(()) })
        }

        fn reject_busy<'a>(
            &'a self,
            _peer_id: &'a str,
            _call_id: u32,
            _sess_id: &'a str,
        ) -> BoxFuture<'a, Result<()>> {
            Box::pin(async { Ok(()) })
        }

        fn log_end_call<'a>(
            &'a self,
            _peer_id: &'a str,
            call_id: u32,
            _sess_id: &'a str,
            duration_secs: u64,
        ) -> BoxFuture<'a, Result<()>> {
            self.log_end_calls
                .lock()
                .unwrap()
                .push((call_id, duration_secs));
            Box::pin(async { Ok(()) })
        }

        fn ack_hold<'a>(
            &'a self,
            _hold: bool,
            _peer_id: &'a str,
            _call_id: u32,
            _sess_id: &'a str,
        ) -> BoxFuture<'a, Result<()>> {
            Box::pin(async { Ok(()) })
        }
    }

    struct RecordingCallSink(StdMutex<Vec<CoreEvent>>);

    impl CoreEventSink for RecordingCallSink {
        fn emit(&self, ev: CoreEvent) {
            self.0.lock().unwrap().push(ev);
        }
        fn is_headless(&self) -> bool {
            false
        }
    }

    #[tokio::test]
    async fn call_manager_outbound_lifecycle_drives_signaling_and_teardown() {
        let signaling = Arc::new(FakeCallSignalingTransport::default());
        let sink = Arc::new(RecordingCallSink(StdMutex::new(Vec::new())));
        let mgr = Arc::new(CallManager::with_wiring(
            Duration::from_secs(5),
            Duration::from_secs(5),
            Duration::from_millis(50),
            CallAudioMode::Null,
            Arc::clone(&signaling) as Arc<dyn CallSignalingTransport>,
            None,
            Arc::clone(&sink) as Arc<dyn CoreEventSink>,
        ));

        mgr.start_call("peer-9200".into(), Some("Peer".into()), None)
            .await
            .unwrap();
        assert_eq!(mgr.snapshot().phase, CallPhase::OutgoingRinging);

        mgr.handle_signal_with_peer(
            CallSignalWireData::from_value(&serde_json::json!({
                "cmd": 402,
                "callId": 9200,
                "status": 0
            })),
            None,
        )
        .await;
        assert_eq!(mgr.snapshot().phase, CallPhase::Connecting);

        let ready_effs = {
            let mut g = mgr.state.lock().unwrap();
            g.session
                .apply(CallEvent::MediaReady { call_id: 9200 })
                .unwrap()
        };
        mgr.execute_call_effects(ready_effs).await;
        assert_eq!(mgr.snapshot().phase, CallPhase::Active);

        mgr.set_muted(true).await.unwrap();
        mgr.set_held(true).await.unwrap();
        mgr.end_call().await.unwrap();
        assert_eq!(mgr.snapshot().phase, CallPhase::Idle);

        assert_eq!(
            signaling.requested.lock().unwrap().as_slice(),
            ["peer-9200"]
        );
        let sent = signaling.sent.lock().unwrap().clone();
        assert!(sent.contains(&CallSignalCode::AnswerAck));
        assert!(sent.contains(&CallSignalCode::Conf));
        assert!(sent.contains(&CallSignalCode::HoldReq));
        assert!(sent.contains(&CallSignalCode::EndCall));
        assert_eq!(signaling.log_end_calls.lock().unwrap().len(), 1);
        assert!(sink
            .0
            .lock()
            .unwrap()
            .iter()
            .any(|ev| matches!(ev, CoreEvent::CallHistoryRecorded { .. })));
    }

    #[tokio::test]
    async fn voice_call_capability_guard_allows_null_mode_and_gates_system_mode() {
        let signaling = Arc::new(FakeCallSignalingTransport::default());
        let sink = Arc::new(RecordingCallSink(StdMutex::new(Vec::new())));

        let null_mgr = Arc::new(CallManager::with_wiring(
            Duration::from_secs(5),
            Duration::from_secs(5),
            Duration::from_millis(50),
            CallAudioMode::Null,
            Arc::clone(&signaling) as Arc<dyn CallSignalingTransport>,
            None,
            Arc::clone(&sink) as Arc<dyn CoreEventSink>,
        ));
        assert!(null_mgr.ensure_voice_call_supported().is_ok());
        assert!(null_mgr.start_mic_test(None, true, 100).is_ok());

        let sys_mgr = Arc::new(CallManager::with_wiring(
            Duration::from_secs(5),
            Duration::from_secs(5),
            Duration::from_millis(50),
            CallAudioMode::System,
            Arc::clone(&signaling) as Arc<dyn CallSignalingTransport>,
            None,
            Arc::clone(&sink) as Arc<dyn CoreEventSink>,
        ));
        let supported = crate::services::call_media::is_voice_call_supported();
        assert_eq!(sys_mgr.ensure_voice_call_supported().is_ok(), supported);
        if !supported {
            assert!(sys_mgr
                .start_call("peer-gated".into(), None, None)
                .await
                .is_err());
            assert!(sys_mgr.start_mic_test(None, true, 100).is_err());
            // Rejecting an incoming call remains allowed even without native audio.
            assert!(sys_mgr.answer_call(false).await.is_err());
            assert!(signaling.requested.lock().unwrap().is_empty());
        }
    }

    #[tokio::test]
    async fn call_manager_accepts_incoming_video_invite_and_tracks_camera_conf() {
        let signaling = Arc::new(FakeCallSignalingTransport::default());
        let sink = Arc::new(RecordingCallSink(StdMutex::new(Vec::new())));
        let mgr = Arc::new(CallManager::with_wiring(
            Duration::from_secs(5),
            Duration::from_secs(5),
            Duration::from_millis(50),
            CallAudioMode::Null,
            Arc::clone(&signaling) as Arc<dyn CallSignalingTransport>,
            None,
            Arc::clone(&sink) as Arc<dyn CoreEventSink>,
        ));

        mgr.handle_signal_with_peer(
            CallSignalWireData::from_value(&serde_json::json!({
                "cmd": 401,
                "callId": 9300,
                "sessId": "sess-9300",
                "callerId": "peer-video",
                "isVideo": 1,
                "extendData": { "srtpMode": 0 }
            })),
            Some((Some("Peer Video".into()), None)),
        )
        .await;

        let snap = mgr.snapshot();
        assert_eq!(snap.phase, CallPhase::IncomingRinging);
        assert!(snap.is_video);

        mgr.answer_call(true).await.unwrap();
        let ready_effs = {
            let mut g = mgr.state.lock().unwrap();
            g.session
                .apply(CallEvent::MediaReady { call_id: 9300 })
                .unwrap()
        };
        mgr.execute_call_effects(ready_effs).await;
        assert_eq!(mgr.snapshot().phase, CallPhase::Active);

        mgr.set_camera_enabled(true).await.unwrap();
        assert!(mgr.snapshot().is_camera_enabled);
        assert!(signaling
            .sent
            .lock()
            .unwrap()
            .contains(&CallSignalCode::Conf));

        mgr.handle_signal_with_peer(
            CallSignalWireData::from_value(&serde_json::json!({
                "cmd": 604,
                "callId": 9300,
                "act": "onoff_camera",
                "params": { "type": 1 }
            })),
            None,
        )
        .await;
        assert!(mgr.state.lock().unwrap().peer_camera_enabled);

        mgr.end_call().await.unwrap();
        assert_eq!(mgr.snapshot().phase, CallPhase::Idle);
        assert!(!mgr.state.lock().unwrap().peer_camera_enabled);
    }
}
