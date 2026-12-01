//! 1-1 ZRTC audio call coordinator (`CallManager`) for [`CoreEngine`].
//!
//! Enforces `INV-7` (single active `CallSession`), `INV-8` (SRTP + redacted logs),
//! `INV-9` (`CallManager` lives outside `CoreEngine::session` mutex), and `EDGE-5`
//! (headless mode ignores `401` invites and never opens local audio devices).

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use tokio::sync::mpsc;

use super::CoreEngine;
use crate::clock::now_ms;
use crate::core::events::{CallPhase, CoreEvent};
use crate::protocol::call::signaling::{
    answer_call, cancel_call, end_call as send_end_call_http, hold_request, hold_response,
    log_end_call, request_call, send_answer_ack, send_conf, send_request, send_ring_ring,
    unhold_request, unhold_response, CallSignalCode, CallSignalWireData, ExtendData,
    RelayServerAddr, SrtpKeyMaterial,
};
use crate::protocol::call::{
    CallDirection, CallEffect, CallEndReason, CallEvent, CallSession, CallState,
};
use crate::protocol::messaging::{CallOutcome, ChatMessage, MessageKind};
use crate::protocol::session::Session;
use crate::services::call_media::engine::{
    CallAudioLevelState, CallAudioMode, CallMediaConfig, CallMediaEngine, CallMediaHandle,
    MediaLoopCmd, MediaLoopEvent,
};
use crate::services::call_media::normalize_device_id;
#[cfg(all(feature = "call", target_os = "linux"))]
use crate::services::call_media::FRAME_SAMPLES;

/// Default ring timeout before unanswered incoming/outgoing calls auto-cancel (`60 s`).
pub const DEFAULT_RING_TIMEOUT: Duration = Duration::from_secs(60);

/// Default active media watchdog timeout when zero UDP packets arrive (`15 s`).
pub const DEFAULT_MEDIA_WATCHDOG_TIMEOUT: Duration = Duration::from_secs(15);

/// Default ZRTP Echo probe timeout (`2000 ms`).
pub const DEFAULT_ECHO_PROBE_TIMEOUT: Duration = Duration::from_millis(2000);

/// Snapshot of the current 1-1 call state for IPC and tests.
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
    mic_test_stop: Option<Arc<AtomicBool>>,
    mic_test_thread: Option<std::thread::JoinHandle<()>>,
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
}

/// Domain alias for [`CallManager`] coordinating the single active [`CallSession`] (`INV-7`).
pub type CallCoordinator = CallManager;

impl Default for CallManager {
    fn default() -> Self {
        Self::new()
    }
}

impl CallManager {
    /// Create a [`CallManager`] with production ZRTC timeouts (`60s` ring, `15s` watchdog, `2000ms` echo).
    pub fn new() -> Self {
        Self {
            state: StdMutex::new(CallManagerState::default()),
            ring_timeout: DEFAULT_RING_TIMEOUT,
            media_watchdog_timeout: DEFAULT_MEDIA_WATCHDOG_TIMEOUT,
            echo_probe_timeout: DEFAULT_ECHO_PROBE_TIMEOUT,
            audio_mode: CallAudioMode::System,
            srtp_drop_count: Arc::new(AtomicU64::new(0)),
            levels: CallAudioLevelState::default(),
        }
    }

    /// Create a [`CallManager`] with custom timeouts and null audio (used by unit/integration tests).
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
        }
    }

    /// Number of SRTP packets dropped due to authentication failure (`ADV-3`).
    pub fn srtp_drop_count(&self) -> u64 {
        self.srtp_drop_count.load(Ordering::Relaxed)
    }

    /// Return a UI-safe snapshot of the current call state without touching `CoreEngine::session`.
    pub fn snapshot(&self) -> CallSnapshot {
        let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        snapshot_from_state(&g, None)
    }

    /// Number of times a real audio device was opened (used to verify `EDGE-5` headless guard).
    pub fn audio_device_opened_count(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .audio_device_opened_count
    }

    /// Return the currently selected `(mic_id, speaker_id)` preferences (`None` = system default).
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

fn build_call_history_message(
    call_id: u32,
    peer_id: &str,
    peer_name: Option<&str>,
    is_outgoing: bool,
    was_connected: bool,
    duration_secs: u64,
    reason: CallEndReason,
    ts_ms: i64,
) -> ChatMessage {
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
        peer_muted: g.peer_muted,
        started_at_ms: g.started_at_ms,
        end_reason: end_reason.map(end_reason_label),
    }
}

impl CoreEngine {
    /// Return the current 1-1 call snapshot (`INV-9`: never acquires `CoreEngine::session`).
    pub fn call_snapshot(&self) -> CallSnapshot {
        self.call_manager.snapshot()
    }

    /// Start an outgoing 1-1 audio call to `peer_id` (`11300 requestcall`).
    ///
    /// # Errors
    /// Returns an error if another call is already active (`INV-7`), the user is not logged in,
    /// or `requestcall` signaling fails.
    pub async fn start_call(
        self: &Arc<Self>,
        peer_id: String,
        peer_name: Option<String>,
        peer_avatar: Option<String>,
    ) -> Result<()> {
        {
            let g = self
                .call_manager
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if g.session.state() != CallState::Idle {
                bail!("Đang có cuộc gọi khác");
            }
        }

        let s = self.session.lock().await.clone();
        let resp = match request_call(&s, &peer_id, 0, &ExtendData::default()).await {
            Ok(r) => r,
            Err(err) => {
                eprintln!("[alolite::call] start_call failed: {err:#}");
                crate::logger::log_error("call::signal", &format!("start_call failed: {err}"));
                return Err(err);
            }
        };
        let call_id = match resp.call_id_u32() {
            Some(id) => id,
            None => {
                eprintln!(
                    "[alolite::call] start_call response missing callId (cmd={:?})",
                    resp.cmd
                );
                crate::logger::log_error(
                    "call::signal",
                    "start_call response missing numeric callId",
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

        let (resolved_name, resolved_avatar) =
            self.resolve_call_peer(&peer_id, peer_name, peer_avatar);

        let effects = {
            let mut g = self
                .call_manager
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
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
            g.session.apply(CallEvent::StartOutgoing {
                call_id,
                sess_id,
                peer_id,
                srtp_mode,
            })?
        };

        self.execute_call_effects(&s, effects).await;
        Ok(())
    }

    /// Accept (`accept = true`) or reject (`accept = false`) the current incoming call (`11303 answer`).
    ///
    /// # Errors
    /// Returns an error if no matching incoming ringing call is active.
    pub async fn answer_call(self: &Arc<Self>, accept: bool) -> Result<()> {
        let s = self.session.lock().await.clone();
        let (call_id, effects) = {
            let mut g = self
                .call_manager
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let Some(cid) = g.session.call_id() else {
                bail!("Không có cuộc gọi đến nào đang đổ chuông");
            };
            let ev = if accept {
                CallEvent::AcceptIncoming { call_id: cid }
            } else {
                CallEvent::RejectIncoming { call_id: cid }
            };
            (cid, g.session.apply(ev)?)
        };
        let _ = call_id;
        self.execute_call_effects(&s, effects).await;
        Ok(())
    }

    /// End or cancel the current call (`11305 cancel` / `11306 endcall`, `ADV-4` idempotent).
    pub async fn end_call(self: &Arc<Self>) -> Result<()> {
        let effects = {
            let mut g = self
                .call_manager
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            g.session.apply(CallEvent::LocalEnd)?
        };
        if effects.is_empty() {
            return Ok(());
        }
        let s = self.session.lock().await.clone();
        self.execute_call_effects(&s, effects).await;
        Ok(())
    }

    /// Mute or unmute local microphone during an active call (`12006 conf`).
    pub async fn set_call_muted(self: &Arc<Self>, muted: bool) -> Result<()> {
        let effects = {
            let mut g = self
                .call_manager
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            g.session.apply(CallEvent::SetMuted { muted })?
        };
        if effects.is_empty() {
            return Ok(());
        }
        let s = self.session.lock().await.clone();
        self.execute_call_effects(&s, effects).await;
        Ok(())
    }

    /// Put the active call on hold or resume (`11307 holdreq` / `11309 unholdreq`).
    pub async fn set_call_held(self: &Arc<Self>, held: bool) -> Result<()> {
        let effects = {
            let mut g = self
                .call_manager
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            g.session.apply(CallEvent::SetHeld { held })?
        };
        if effects.is_empty() {
            return Ok(());
        }
        let s = self.session.lock().await.clone();
        self.execute_call_effects(&s, effects).await;
        Ok(())
    }

    /// Select microphone and speaker devices for active and future calls (`None` / `"default"` = system default).
    ///
    /// # Errors
    /// Returns `Ok(())` after storing the normalized device selection and notifying any active media loop.
    pub async fn set_call_devices(
        self: &Arc<Self>,
        mic_id: Option<String>,
        speaker_id: Option<String>,
    ) -> Result<()> {
        let norm_mic = normalize_device_id(mic_id.as_deref()).map(ToString::to_string);
        let norm_spk = normalize_device_id(speaker_id.as_deref()).map(ToString::to_string);
        {
            let mut g = self
                .call_manager
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            g.selected_mic_id = norm_mic.clone();
            g.selected_speaker_id = norm_spk.clone();
            if let Some(ref handle) = g.media_handle {
                handle.send_cmd(MediaLoopCmd::SetDevices {
                    mic_id: norm_mic,
                    speaker_id: norm_spk,
                });
            }
        }
        self.persist_call_audio_settings();
        Ok(())
    }

    /// Adjust live software microphone and speaker volume percentages (`0..=150`).
    pub fn set_call_volume(&self, mic_pct: u8, speaker_pct: u8) {
        self.call_manager
            .levels
            .mic_volume_pct
            .store(mic_pct.min(150), Ordering::Relaxed);
        self.call_manager
            .levels
            .speaker_volume_pct
            .store(speaker_pct.min(150), Ordering::Relaxed);
    }

    /// Configure Auto (AGC) vs Manual mode and volume percentages (`0..=150`) for mic and speaker.
    pub fn set_call_audio_config(
        &self,
        auto_mic: bool,
        auto_speaker: bool,
        mic_pct: u8,
        speaker_pct: u8,
    ) {
        self.call_manager
            .levels
            .auto_mic_agc
            .store(auto_mic, Ordering::Relaxed);
        self.call_manager
            .levels
            .auto_speaker_agc
            .store(auto_speaker, Ordering::Relaxed);
        self.set_call_volume(mic_pct, speaker_pct);
        self.persist_call_audio_settings();
    }

    /// Synchronize persistent [`super::settings::AppSettings`] into runtime `CallManager` state.
    pub fn apply_call_audio_settings(&self, settings: &crate::core::settings::AppSettings) {
        let norm_mic = normalize_device_id(Some(settings.selected_mic_device.as_str()))
            .map(ToString::to_string);
        let norm_spk = normalize_device_id(Some(settings.selected_speaker_device.as_str()))
            .map(ToString::to_string);
        let mic_pct = u8::try_from(settings.mic_gain_percent.min(150)).unwrap_or(100);
        let spk_pct = u8::try_from(settings.speaker_gain_percent.min(150)).unwrap_or(100);

        self.call_manager
            .levels
            .auto_mic_agc
            .store(settings.auto_mic_agc, Ordering::Relaxed);
        self.call_manager
            .levels
            .auto_speaker_agc
            .store(settings.auto_speaker_agc, Ordering::Relaxed);
        self.set_call_volume(mic_pct, spk_pct);

        let mut g = self
            .call_manager
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner());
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

    fn persist_call_audio_settings(&self) {
        if self.sink.is_headless() || self.call_manager.audio_mode == CallAudioMode::Null {
            return;
        }
        let (mic_id, spk_id) = self.call_manager.selected_devices();
        let mut settings = crate::core::settings::AppSettings::load();
        settings.selected_mic_device = mic_id.unwrap_or_default();
        settings.selected_speaker_device = spk_id.unwrap_or_default();
        settings.auto_mic_agc = self
            .call_manager
            .levels
            .auto_mic_agc
            .load(Ordering::Relaxed);
        settings.auto_speaker_agc = self
            .call_manager
            .levels
            .auto_speaker_agc
            .load(Ordering::Relaxed);
        settings.mic_gain_percent = u32::from(
            self.call_manager
                .levels
                .mic_volume_pct
                .load(Ordering::Relaxed),
        );
        settings.speaker_gain_percent = u32::from(
            self.call_manager
                .levels
                .speaker_volume_pct
                .load(Ordering::Relaxed),
        );
        settings.save();
    }

    /// Start a pre-call local microphone test that emits [`CoreEvent::CallAudioLevels`]
    /// every 100 ms while `CallPhase::Idle`.
    ///
    /// # Errors
    /// Returns an error if a call is currently active.
    pub fn start_call_mic_test(
        self: &Arc<Self>,
        mic_id: Option<String>,
        auto_mic: bool,
        mic_pct: u8,
    ) -> Result<()> {
        self.stop_call_mic_test();
        let norm_mic = normalize_device_id(mic_id.as_deref()).map(ToString::to_string);
        {
            let g = self
                .call_manager
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if g.session.state() != CallState::Idle {
                anyhow::bail!("Không thể thử micro khi đang có cuộc gọi");
            }
        }
        self.call_manager
            .levels
            .auto_mic_agc
            .store(auto_mic, Ordering::Relaxed);
        self.call_manager
            .levels
            .mic_volume_pct
            .store(mic_pct.min(150), Ordering::Relaxed);

        #[cfg(all(feature = "call", target_os = "linux"))]
        if !self.sink.is_headless() && self.call_manager.audio_mode == CallAudioMode::System {
            use crate::services::call_media::engine::{pcm_level_pct, scale_pcm_pct};
            use crate::services::call_media::{
                Apm, AudioLeveler, LevelerConfig, PulseCapture, CHANNELS, SAMPLE_RATE_HZ,
            };
            let stop_flag = Arc::new(AtomicBool::new(false));
            let stop_worker = Arc::clone(&stop_flag);
            let engine = Arc::clone(self);
            let auto_flag = Arc::clone(&self.call_manager.levels.auto_mic_agc);
            let vol_pct = Arc::clone(&self.call_manager.levels.mic_volume_pct);
            let handle = std::thread::Builder::new()
                .name("alolite-mic-test".to_string())
                .spawn(move || {
                    let mut cap = match PulseCapture::open(norm_mic.as_deref()) {
                        Ok(c) => c,
                        Err(_) => return,
                    };
                    let apm =
                        Apm::new(SAMPLE_RATE_HZ as i32, CHANNELS as i32, false, true, true).ok();
                    let mut leveler = AudioLeveler::new(LevelerConfig::mic(), None);
                    let mut buf = [0i16; FRAME_SAMPLES];
                    let mut last_emit = std::time::Instant::now();
                    while !stop_worker.load(Ordering::Relaxed) {
                        if cap.read_frame(&mut buf).is_err() {
                            std::thread::sleep(Duration::from_millis(20));
                            continue;
                        }
                        if let Some(ref a) = apm {
                            a.process_capture(&mut buf);
                        }
                        let gain_pct = if auto_flag.load(Ordering::Relaxed) {
                            leveler.process(&mut buf);
                            leveler.gain_pct()
                        } else {
                            let pct = vol_pct.load(Ordering::Relaxed);
                            scale_pcm_pct(&mut buf, pct);
                            pct
                        };
                        if last_emit.elapsed() >= Duration::from_millis(100) {
                            last_emit = std::time::Instant::now();
                            engine.emit(CoreEvent::CallAudioLevels {
                                mic_level: pcm_level_pct(&buf),
                                speaker_level: 0,
                                mic_gain_pct: gain_pct,
                                speaker_gain_pct: engine
                                    .call_manager
                                    .levels
                                    .live_spk_gain_pct
                                    .load(Ordering::Relaxed),
                            });
                        }
                    }
                })
                .ok();
            if let Some(jh) = handle {
                let mut g = self
                    .call_manager
                    .state
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                g.mic_test_stop = Some(stop_flag);
                g.mic_test_thread = Some(jh);
            }
        }
        #[cfg(not(all(feature = "call", target_os = "linux")))]
        let _ = norm_mic;

        Ok(())
    }

    /// Stop any active pre-call microphone test and reset the live mic meter to 0.
    pub fn stop_call_mic_test(&self) {
        let (stop, thread) = {
            let mut g = self
                .call_manager
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            (g.mic_test_stop.take(), g.mic_test_thread.take())
        };
        if let Some(flag) = stop {
            flag.store(true, Ordering::Relaxed);
        }
        if let Some(jh) = thread {
            let _ = jh.join();
        }
        self.emit(CoreEvent::CallAudioLevels {
            mic_level: 0,
            speaker_level: 0,
            mic_gain_pct: self
                .call_manager
                .levels
                .live_mic_gain_pct
                .load(Ordering::Relaxed),
            speaker_gain_pct: self
                .call_manager
                .levels
                .live_spk_gain_pct
                .load(Ordering::Relaxed),
        });
    }

    /// Dispatch a parsed VoIP signaling event (`401..409`) from WS `604` or `601..603`.
    pub async fn handle_voip_signal(
        self: &Arc<Self>,
        s_snap: &Session,
        signal: CallSignalWireData,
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
                if signal.is_video_call() {
                    crate::logger::log_error(
                        "call::signal",
                        &format!("ignored unsupported video call invite call_id={call_id}"),
                    );
                    return;
                }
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
                let (resolved_name, resolved_avatar) = self.resolve_call_peer(
                    &peer_id,
                    signal.peer_display_name(),
                    signal.peer_avatar_url(),
                );

                let mut g = self
                    .call_manager
                    .state
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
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
                let mut g = self
                    .call_manager
                    .state
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                g.session
                    .apply(CallEvent::PeerRingRing { call_id })
                    .unwrap_or_default()
            }
            CallSignalCode::Answer => {
                let accepted = signal.status_i64().unwrap_or(0) == 0;
                let relays = signal.relay_servers();
                let p2p_cands = signal.p2p_candidates();
                let srtp_key = signal.srtp_key_material();
                let mut g = self
                    .call_manager
                    .state
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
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
                let mut g = self
                    .call_manager
                    .state
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                g.remember_ended_call(call_id);
                g.session
                    .apply(CallEvent::PeerCancelled { call_id })
                    .unwrap_or_default()
            }
            CallSignalCode::EndCall => {
                let mut g = self
                    .call_manager
                    .state
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                g.remember_ended_call(call_id);
                g.session
                    .apply(CallEvent::PeerEnded { call_id })
                    .unwrap_or_default()
            }
            CallSignalCode::HoldReq | CallSignalCode::UnholdReq => {
                let ack = {
                    let g = self
                        .call_manager
                        .state
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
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
                    let s_clone = s_snap.clone();
                    tokio::spawn(async move {
                        let res = if code == CallSignalCode::HoldReq {
                            hold_response(&s_clone, &peer_id, call_id, &sess_id, 0).await
                        } else {
                            unhold_response(&s_clone, &peer_id, call_id, &sess_id, 0).await
                        };
                        if let Err(e) = res {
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
                if let Some(peer_muted) = signal.peer_muted_update() {
                    let changed = {
                        let mut g = self
                            .call_manager
                            .state
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        if g.session.call_id() == Some(call_id) && g.peer_muted != peer_muted {
                            g.peer_muted = peer_muted;
                            true
                        } else {
                            false
                        }
                    };
                    if changed {
                        self.emit_call_snapshot(None);
                    }
                }
                return;
            }
            _ => return,
        };

        if !effects.is_empty() {
            self.execute_call_effects(s_snap, effects).await;
        }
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

    fn emit_call_snapshot(&self, end_reason: Option<CallEndReason>) {
        let snap = {
            let g = self
                .call_manager
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            snapshot_from_state(&g, end_reason)
        };
        self.emit(CoreEvent::CallStateChanged {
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

    async fn execute_call_effects(self: &Arc<Self>, s_snap: &Session, effects: Vec<CallEffect>) {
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
                            let mut g = self
                                .call_manager
                                .state
                                .lock()
                                .unwrap_or_else(|e| e.into_inner());
                            if g.started_at_ms.is_none() {
                                g.started_at_ms = Some(now_ms() as i64);
                            }
                        }
                        CallState::Ending => {
                            self.cancel_ring_timer();
                        }
                        CallState::Idle => {
                            self.cancel_ring_timer();
                        }
                    }
                    self.emit_call_snapshot(finished_reason);
                }
                CallEffect::SendSignal(sig) => {
                    self.dispatch_outbound_signal(s_snap, sig).await;
                }
                CallEffect::RejectBusy {
                    call_id,
                    sess_id,
                    peer_id,
                } => {
                    let s_clone = s_snap.clone();
                    tokio::spawn(async move {
                        if let Err(err) = answer_call(
                            &s_clone,
                            &peer_id,
                            call_id,
                            &sess_id,
                            1,
                            &ExtendData::default(),
                        )
                        .await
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
                    self.stop_call_mic_test();
                    self.start_media_loop(s_snap);
                }
                CallEffect::StopZrtpAndMedia { send_end_call_pkt } => {
                    self.stop_media_loop(send_end_call_pkt).await;
                    needs_teardown_complete = true;
                }
                CallEffect::MuteChanged(muted) => {
                    let g = self
                        .call_manager
                        .state
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    if let Some(ref handle) = g.media_handle {
                        handle.send_cmd(MediaLoopCmd::SetMuted(muted));
                    }
                    drop(g);
                    self.emit_call_snapshot(None);
                }
                CallEffect::HoldChanged(held) => {
                    let g = self
                        .call_manager
                        .state
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    if let Some(ref handle) = g.media_handle {
                        handle.send_cmd(MediaLoopCmd::SetHeld(held));
                    }
                    drop(g);
                    self.emit_call_snapshot(None);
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
                let mut g = self
                    .call_manager
                    .state
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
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
                        if call_id != 0 && !peer_id.is_empty() && s_snap.has_live_credentials() {
                            if let Err(err) =
                                log_end_call(s_snap, &peer_id, call_id, &sess_id, duration_secs, 0)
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
                            let msg = build_call_history_message(
                                call_id,
                                &peer_id,
                                peer_name.as_deref(),
                                is_outgoing,
                                was_connected,
                                duration_secs,
                                reason,
                                now_ms() as i64,
                            );
                            self.persist_call_history_message(&peer_id, &msg).await;
                            self.emit(CoreEvent::CallHistoryRecorded {
                                thread_id: peer_id.clone(),
                                msg,
                            });
                        }
                        self.emit_call_snapshot(end_reason_for_idle);
                    }
                    _ => {}
                }
            }
        }
    }

    async fn persist_call_history_message(&self, thread_id: &str, msg: &ChatMessage) {
        self.store.persist_call_history(thread_id, msg).await;
    }

    async fn dispatch_outbound_signal(&self, s_snap: &Session, sig: CallSignalCode) {
        if !s_snap.has_live_credentials() {
            return;
        }
        let (call_id, sess_id, peer_id, is_muted) = {
            let g = self
                .call_manager
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            (
                g.session.call_id().unwrap_or(0),
                g.session.sess_id().unwrap_or_default().to_string(),
                g.session.peer_id().unwrap_or_default().to_string(),
                g.session.is_muted(),
            )
        };
        if call_id == 0 || peer_id.is_empty() {
            return;
        }
        crate::logger::call_debug(&format!(
            "[DEBUG-call] send_signal sig={sig:?} call_id={call_id}"
        ));

        let res = match sig {
            CallSignalCode::Request => {
                let (server_addr, extra_info) = {
                    let g = self
                        .call_manager
                        .state
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    build_signal_relay_and_p2p_fields(
                        g.selected_relay.as_ref(),
                        &g.relay_servers,
                        g.public_p2p_addr.as_deref(),
                    )
                };
                let ext = ExtendData {
                    server_addr,
                    extra_info,
                    ..ExtendData::default()
                };
                send_request(s_snap, &peer_id, call_id, &sess_id, &ext).await
            }
            CallSignalCode::RingRing => {
                send_ring_ring(s_snap, &peer_id, call_id, &sess_id, 0).await
            }
            CallSignalCode::Answer => {
                let (status, server_addr, extra_info) = {
                    let g = self
                        .call_manager
                        .state
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    let st = if g.session.state() == CallState::Ending {
                        1
                    } else {
                        0
                    };
                    let (srv, p2p_info) = build_signal_relay_and_p2p_fields(
                        g.selected_relay.as_ref(),
                        &g.relay_servers,
                        g.public_p2p_addr.as_deref(),
                    );
                    (st, srv, p2p_info)
                };
                let ext = ExtendData {
                    server_addr,
                    extra_info,
                    ..ExtendData::default()
                };
                answer_call(s_snap, &peer_id, call_id, &sess_id, status, &ext).await
            }
            CallSignalCode::AnswerAck => send_answer_ack(s_snap, &peer_id, call_id, &sess_id).await,
            CallSignalCode::Cancel => cancel_call(s_snap, &peer_id, call_id, &sess_id).await,
            CallSignalCode::EndCall => {
                send_end_call_http(s_snap, &peer_id, call_id, &sess_id, 0).await
            }
            CallSignalCode::HoldReq => hold_request(s_snap, &peer_id, call_id, &sess_id).await,
            CallSignalCode::UnholdReq => unhold_request(s_snap, &peer_id, call_id, &sess_id).await,
            CallSignalCode::Conf => {
                // In Zalo's 12006 `/api/voicecall/conf` contract, `isOnMic: 1` means mic is muted
                // on the peer's UI and `0` clears the mute indicator.
                send_conf(s_snap, &peer_id, call_id, false, is_muted, None).await
            }
            _ => return,
        };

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
        let engine = Arc::clone(self);
        let timeout = self.call_manager.ring_timeout;
        let handle = tokio::spawn(async move {
            tokio::time::sleep(timeout).await;
            let effects = {
                let mut g = engine
                    .call_manager
                    .state
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                g.ring_timer_task = None;
                g.session.apply(CallEvent::RingTimeout).unwrap_or_default()
            };
            if !effects.is_empty() {
                let s = engine.session.lock().await.clone();
                engine.execute_call_effects(&s, effects).await;
            }
        });
        let mut g = self
            .call_manager
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        g.ring_timer_task = Some(handle);
    }

    fn cancel_ring_timer(&self) {
        let handle = {
            let mut g = self
                .call_manager
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            g.ring_timer_task.take()
        };
        if let Some(h) = handle {
            h.abort();
        }
    }

    fn start_media_loop(self: &Arc<Self>, s_snap: &Session) {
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
            let g = self
                .call_manager
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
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

        let uid: u32 = local_media_uid.unwrap_or_else(|| {
            s_snap
                .login
                .as_ref()
                .and_then(|l| l.uin.parse::<u64>().ok())
                .unwrap_or(0) as u32
        });
        let peer_uid: u32 =
            peer_media_uid.unwrap_or_else(|| peer_id.parse::<u64>().unwrap_or(0) as u32);
        let audio_mode = if self.sink.is_headless() {
            CallAudioMode::Null
        } else {
            self.call_manager.audio_mode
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
            echo_timeout: self.call_manager.echo_probe_timeout,
            watchdog_timeout: self.call_manager.media_watchdog_timeout,
            audio_mode,
            levels: self.call_manager.levels.clone(),
            srtp_drop_count: Arc::clone(&self.call_manager.srtp_drop_count),
        };

        let (event_tx, mut event_rx) = mpsc::unbounded_channel::<MediaLoopEvent>();
        let handle = CallMediaEngine::start(config, event_tx);
        let engine = Arc::clone(self);
        let s_clone = s_snap.clone();
        let event_task = tokio::spawn(async move {
            while let Some(ev) = event_rx.recv().await {
                match ev {
                    MediaLoopEvent::RelaySelected {
                        relay,
                        public_p2p_addr,
                    } => {
                        let mut g = engine
                            .call_manager
                            .state
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        g.selected_relay = Some(relay);
                        g.public_p2p_addr = public_p2p_addr;
                    }
                    MediaLoopEvent::MediaReady { call_id } => {
                        let effs = {
                            let mut g = engine
                                .call_manager
                                .state
                                .lock()
                                .unwrap_or_else(|e| e.into_inner());
                            g.session
                                .apply(CallEvent::MediaReady { call_id })
                                .unwrap_or_default()
                        };
                        if !effs.is_empty() {
                            engine.execute_call_effects(&s_clone, effs).await;
                        }
                    }
                    MediaLoopEvent::MediaWatchdogTimeout => {
                        let effs = {
                            let mut g = engine
                                .call_manager
                                .state
                                .lock()
                                .unwrap_or_else(|e| e.into_inner());
                            g.session
                                .apply(CallEvent::MediaWatchdogTimeout)
                                .unwrap_or_default()
                        };
                        if !effs.is_empty() {
                            let eng = Arc::clone(&engine);
                            let sc = s_clone.clone();
                            tokio::spawn(async move {
                                eng.execute_call_effects(&sc, effs).await;
                            });
                        }
                    }
                    MediaLoopEvent::AudioDeviceOpened => {
                        let mut g = engine
                            .call_manager
                            .state
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        g.audio_device_opened_count += 1;
                    }
                    MediaLoopEvent::AudioLevels {
                        mic_level,
                        speaker_level,
                        mic_gain_pct,
                        speaker_gain_pct,
                    } => {
                        engine.emit(CoreEvent::CallAudioLevels {
                            mic_level,
                            speaker_level,
                            mic_gain_pct,
                            speaker_gain_pct,
                        });
                    }
                }
            }
        });

        let mut g = self
            .call_manager
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        g.media_handle = Some(handle);
        g.media_event_task = Some(event_task);
    }

    async fn stop_media_loop(&self, send_end_call_pkt: bool) {
        let (handle, event_task) = {
            let mut g = self
                .call_manager
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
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

fn build_signal_relay_and_p2p_fields(
    selected_relay: Option<&RelayServerAddr>,
    relays: &[RelayServerAddr],
    public_p2p_addr: Option<&str>,
) -> (Option<serde_json::Value>, Option<serde_json::Value>) {
    let mut ordered: Vec<&RelayServerAddr> = Vec::with_capacity(relays.len() + 1);
    if let Some(sel) = selected_relay {
        ordered.push(sel);
    }
    for r in relays {
        if !ordered
            .iter()
            .any(|existing| existing.ip == r.ip && existing.port == r.port)
        {
            ordered.push(r);
        }
    }
    let server_addr = if ordered.is_empty() {
        None
    } else {
        Some(serde_json::Value::Array(
            ordered
                .into_iter()
                .map(|r| {
                    serde_json::json!({
                        "rtp": r.rtp_host_port(),
                        "rtcp": r.rtcp_host_port(),
                        "rtpIPv6": r.rtp_ipv6.as_deref().unwrap_or(""),
                        "rtcpIPv6": r.rtcp_ipv6.as_deref().unwrap_or(""),
                        "tpType": 0,
                    })
                })
                .collect(),
        ))
    };
    let extra_info = public_p2p_addr
        .filter(|s| !s.is_empty())
        .map(|addr| serde_json::json!({ "p2pAddr": addr }));
    (server_addr, extra_info)
}

#[cfg(test)]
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
        let session = Session::new(false, false, false).unwrap();
        let engine = CoreEngine::headless(session, ":memory:");
        let s_snap = engine.session_arc().lock().await.clone();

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
        let session = Session::new(false, false, false).unwrap();
        let engine = CoreEngine::with_db_path(session, ":memory:", sink);
        let s_snap = engine.session_arc().lock().await.clone();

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
        let session = Session::new(false, false, false).unwrap();
        let engine = CoreEngine::with_call_timeouts(
            session,
            ":memory:",
            sink,
            Duration::from_millis(30),
            Duration::from_secs(15),
            Duration::from_millis(50),
        );
        let s_snap = engine.session_arc().lock().await.clone();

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
        let session = Session::new(false, false, false).unwrap();
        let engine = CoreEngine::with_call_timeouts(
            session,
            ":memory:",
            sink,
            Duration::from_secs(60),
            Duration::from_millis(60),
            Duration::from_millis(20),
        );
        let s_snap = engine.session_arc().lock().await.clone();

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
        let session = Session::new(false, false, false).unwrap();
        let engine = CoreEngine::with_db_path(session, ":memory:", sink);
        let s_snap = engine.session_arc().lock().await.clone();

        engine
            .handle_voip_signal(&s_snap, test_signal(401, 5001, "peer-1"))
            .await;

        let _session_guard = engine.session_arc().lock().await;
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
        let session = Session::new(false, false, false).unwrap();
        let engine = CoreEngine::with_call_timeouts(
            session,
            ":memory:",
            sink,
            Duration::from_secs(60),
            Duration::from_millis(500),
            Duration::from_millis(20),
        );
        let s_snap = engine.session_arc().lock().await.clone();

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
        let session = Session::new(false, false, false).unwrap();
        let engine = CoreEngine::with_call_timeouts(
            session,
            &db_str,
            sink,
            Duration::from_millis(60),
            Duration::from_millis(60),
            Duration::from_millis(20),
        );
        let s_snap = engine.session_arc().lock().await.clone();

        engine
            .handle_voip_signal(&s_snap, test_signal(401, 6001, "peer-hist-1"))
            .await;
        engine.answer_call(false).await.unwrap();
        assert_eq!(engine.call_snapshot().phase, CallPhase::Idle);

        engine
            .handle_voip_signal(&s_snap, test_signal(401, 6002, "peer-hist-1"))
            .await;
        tokio::time::sleep(Duration::from_millis(160)).await;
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
        let session = Session::new(false, false, false).unwrap();
        let engine = CoreEngine::with_db_path(session, ":memory:", sink);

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
        let session = Session::new(false, false, false).unwrap();
        let engine = CoreEngine::with_db_path(session, ":memory:", sink);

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
        let session = Session::new(false, false, false).unwrap();
        let engine = CoreEngine::with_call_timeouts(
            session,
            ":memory:",
            sink,
            Duration::from_secs(60),
            Duration::from_secs(5),
            Duration::from_millis(500),
        );
        let s_snap = engine.session_arc().lock().await.clone();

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
        engine.execute_call_effects(&s_snap, start_effects).await;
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
        let session = Session::new(false, false, false).unwrap();
        let engine = CoreEngine::with_call_timeouts(
            session,
            ":memory:",
            sink,
            Duration::from_secs(60),
            Duration::from_secs(5),
            Duration::from_millis(200),
        );
        let s_snap = engine.session_arc().lock().await.clone();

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
        engine.execute_call_effects(&s_snap, start_effects).await;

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
        let session = Session::new(false, false, false).unwrap();
        let engine = CoreEngine::with_call_timeouts(
            session,
            ":memory:",
            sink,
            Duration::from_secs(60),
            Duration::from_millis(120),
            Duration::from_millis(50),
        );
        let s_snap = engine.session_arc().lock().await.clone();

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
        let session = Session::new(false, false, false).unwrap();
        let engine = CoreEngine::with_call_timeouts(
            session,
            ":memory:",
            sink,
            Duration::from_secs(60),
            Duration::from_secs(5),
            Duration::from_millis(500),
        );
        let s_snap = engine.session_arc().lock().await.clone();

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
        engine.execute_call_effects(&s_snap, start_effects).await;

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
        let session = Session::new(false, false, false).unwrap();
        let engine = CoreEngine::with_call_timeouts(
            session,
            ":memory:",
            sink,
            Duration::from_secs(60),
            Duration::from_secs(5),
            Duration::from_millis(500),
        );
        let s_snap = engine.session_arc().lock().await.clone();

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
        let session = Session::new(false, false, false).unwrap();
        let engine = CoreEngine::with_call_timeouts(
            session,
            ":memory:",
            sink,
            Duration::from_secs(60),
            Duration::from_secs(5),
            Duration::from_millis(500),
        );
        let mut settings = crate::core::settings::AppSettings::default();
        settings.selected_mic_device = "mic-1".to_string();
        settings.selected_speaker_device = "spk-2".to_string();
        settings.auto_mic_agc = false;
        settings.mic_gain_percent = 75;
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

        let s_snap = engine.session_arc().lock().await.clone();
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
}
