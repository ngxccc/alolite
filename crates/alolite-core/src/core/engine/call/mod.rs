use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use anyhow::Result;

use super::store_handle::StoreHandle;
use super::CoreEngine;
use crate::core::events::{CallPhase, CoreEvent, CoreEventSink, NoopEventSink};
use alolite_call_media::engine::{
    CallAudioLevelState, CallAudioMode, CallMediaHandle, MicTestHandle,
};
use alolite_common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};
use alolite_protocol::call::signaling::{
    CallSignalCode, CallSignalWireData, RelayServerAddr, SrtpKeyMaterial,
};
use alolite_protocol::call::{CallDirection, CallEndReason, CallSession, CallState};
use alolite_protocol::session::Session;

pub mod group_screen_share;
pub mod group_session;
pub mod group_sfu;
mod media;
mod signaling;
#[cfg(test)]
#[allow(
    clippy::let_underscore_must_use,
    reason = "Test cleanup and mock relay sockets"
)]
mod tests;
mod transport;

use transport::NoopCallSignalingTransport;
pub use transport::{BoxFuture, CallSignalingTransport, SessionCallSignalingTransport};

pub const DEFAULT_RING_TIMEOUT: Duration = Duration::from_secs(60);

pub const DEFAULT_MEDIA_WATCHDOG_TIMEOUT: Duration = Duration::from_secs(15);

pub const DEFAULT_ECHO_PROBE_TIMEOUT: Duration = Duration::from_millis(2000);

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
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
    pub is_screen_sharing: bool,
    pub peer_muted: bool,
    pub started_at_ms: Option<i64>,
    pub end_reason: Option<String>,
}

const ENDED_CALL_TTL: Duration = Duration::from_secs(90);
const MAX_ENDED_CALLS: usize = 64;

#[derive(Default)]
pub(super) struct CallManagerState {
    pub(super) session: CallSession,
    pub(super) peer_name: Option<String>,
    pub(super) peer_avatar: Option<String>,
    pub(super) local_media_uid: Option<u32>,
    pub(super) peer_media_uid: Option<u32>,
    pub(super) relay_servers: Vec<RelayServerAddr>,
    pub(super) selected_relay: Option<RelayServerAddr>,
    pub(super) public_p2p_addr: Option<String>,
    pub(super) p2p_candidates: Vec<SocketAddr>,
    pub(super) srtp_key: Option<SrtpKeyMaterial>,
    pub(super) started_at_ms: Option<i64>,
    pub(super) ring_timer_task: Option<tokio::task::JoinHandle<()>>,
    pub(super) media_handle: Option<CallMediaHandle>,
    pub(super) media_event_task: Option<tokio::task::JoinHandle<()>>,
    pub(super) selected_mic_id: Option<String>,
    pub(super) selected_speaker_id: Option<String>,
    pub(super) selected_camera_id: Option<String>,
    pub(super) peer_muted: bool,
    pub(super) peer_camera_enabled: bool,
    pub(super) mic_test_handle: Option<MicTestHandle>,
    pub(super) audio_device_opened_count: usize,
    pub(super) ended_call_ids: std::collections::VecDeque<(u32, Instant)>,
    pub(super) group_screen_share: group_screen_share::GroupScreenShareState,
    pub(super) group_call: group_session::GroupCallRuntimeState,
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

    pub(super) fn remember_ended_call(&mut self, call_id: u32) {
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

    pub(super) fn is_ended_call(&mut self, call_id: u32) -> bool {
        if call_id == 0 {
            return false;
        }
        self.prune_ended_calls(Instant::now());
        self.ended_call_ids.iter().any(|(id, _)| *id == call_id)
    }
}

/// Coordinates the single active 1-1 ZRTC [`CallSession`] outside `CoreEngine::session` (`INV-9`).
pub struct CallManager {
    pub(super) state: StdMutex<CallManagerState>,
    pub(super) ring_timeout: Duration,
    pub(super) media_watchdog_timeout: Duration,
    pub(super) echo_probe_timeout: Duration,
    pub(super) audio_mode: CallAudioMode,
    pub(super) srtp_drop_count: Arc<AtomicU64>,
    pub(super) levels: CallAudioLevelState,
    pub(super) signaling: Arc<dyn CallSignalingTransport>,
    pub(super) store: Option<StoreHandle>,
    pub(super) sink: Arc<dyn CoreEventSink>,
    pub(super) dump_dir: std::path::PathBuf,
    pub(super) video_hub: Arc<alolite_call_media::VideoFrameHub>,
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
            video_hub: Arc::new(alolite_call_media::VideoFrameHub::new()),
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
            video_hub: Arc::new(alolite_call_media::VideoFrameHub::new()),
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

    #[must_use]
    pub fn video_hub(&self) -> Arc<alolite_call_media::VideoFrameHub> {
        Arc::clone(&self.video_hub)
    }

    pub fn set_video_passthrough(&self, enabled: bool) {
        self.video_hub.set_h264_passthrough(enabled);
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
        is_screen_sharing: g.session.is_screen_sharing(),
        peer_muted: g.peer_muted,
        started_at_ms: g.started_at_ms,
        end_reason: end_reason.map(end_reason_label),
    }
}

impl CallManager {
    pub(super) fn ensure_voice_call_supported(&self) -> Result<()> {
        if self.audio_mode == CallAudioMode::System
            && !alolite_call_media::is_voice_call_supported()
        {
            return Err(TypedCoreError::with_reason(
                CoreErrorCode::Internal,
                CoreErrorReason::VoiceCallUnsupported,
                "voice calling is not supported on this platform",
            )
            .into());
        }
        Ok(())
    }

    pub(super) fn emit_snapshot(&self, end_reason: Option<CallEndReason>) {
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
            is_video: snap.is_video,
            is_camera_enabled: snap.is_camera_enabled,
            is_screen_sharing: snap.is_screen_sharing,
            peer_muted: snap.peer_muted,
            started_at_ms: snap.started_at_ms,
            end_reason: snap.end_reason,
        });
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

    pub async fn set_call_screen_share_enabled(self: &Arc<Self>, enabled: bool) -> Result<()> {
        self.call_manager.set_screen_share_enabled(enabled).await
    }

    /// `None` or `"default"` selects the first available camera device.
    pub fn set_call_camera_device(&self, camera_id: Option<String>) {
        self.call_manager.set_camera_device(camera_id);
    }

    #[must_use]
    pub fn call_video_hub(&self) -> Arc<alolite_call_media::VideoFrameHub> {
        self.call_manager.video_hub()
    }

    pub fn set_call_video_passthrough(&self, enabled: bool) {
        self.call_manager.set_video_passthrough(enabled);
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

    pub fn parse_group_call_ws_event(
        &self,
        value: &serde_json::Value,
    ) -> Option<alolite_protocol::call::group::GroupCallEvent> {
        alolite_protocol::call::group::GroupCallEvent::from_ws_value(value)
    }

    pub fn push_group_sfu_pcm_frame(
        &self,
        mixer: &mut alolite_call_media::audio_mixer::PeerAudioMixer,
        ssrc: u32,
        pcm: Vec<i16>,
    ) {
        group_sfu::push_sfu_pcm_frame(mixer, ssrc, pcm);
    }

    pub async fn run_group_sfu_recv_loop(
        &self,
        socket: tokio::net::UdpSocket,
        sfu_addr: SocketAddr,
        srtp: alolite_protocol::call::srtp::SrtpContext,
        tx: tokio::sync::mpsc::Sender<(u32, Vec<u8>)>,
        shutdown: tokio::sync::watch::Receiver<bool>,
    ) -> std::io::Result<()> {
        group_sfu::run_sfu_recv_loop(socket, sfu_addr, srtp, tx, shutdown).await
    }
}
