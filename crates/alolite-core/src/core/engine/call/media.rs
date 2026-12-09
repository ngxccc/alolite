use std::sync::atomic::Ordering;
use std::sync::Arc;

use anyhow::Result;
use tokio::sync::mpsc;

use super::CallManager;
use crate::common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};
use crate::core::events::CoreEvent;
use crate::protocol::call::{CallDirection, CallEvent, CallState};
use crate::services::call_media::engine::{
    start_mic_test, CallAudioMode, CallMediaConfig, CallMediaEngine, MediaLoopCmd, MediaLoopEvent,
};
use crate::services::call_media::normalize_device_id;

impl CallManager {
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

    pub fn set_camera_device(&self, camera_id: Option<String>) {
        let norm_cam = normalize_device_id(camera_id.as_deref()).map(ToString::to_string);
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        g.selected_camera_id = norm_cam.clone();
        if let Some(ref handle) = g.media_handle {
            handle.send_cmd(MediaLoopCmd::SetCameraDevice(norm_cam));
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
        self.levels
            .ai_noise_suppression
            .store(settings.ai_noise_suppression, Ordering::Relaxed);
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
                return Err(TypedCoreError::with_reason(
                    CoreErrorCode::CallAlreadyActive,
                    CoreErrorReason::CallMicTestBlockedDuringCall,
                    "cannot test microphone while a call is active",
                )
                .into());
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

    pub(super) async fn stop_mic_test_async(&self) {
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

    pub(super) async fn start_media_loop(self: &Arc<Self>) {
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
            init_camera,
            init_camera_enabled,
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
                g.selected_camera_id.clone(),
                g.session.is_camera_enabled() || g.session.is_video(),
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
            init_camera,
            init_camera_enabled,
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
            const MIN_VIDEO_FRAME_INTERVAL: std::time::Duration =
                std::time::Duration::from_millis(66);
            let mut last_local_video_emit: Option<std::time::Instant> = None;
            let mut last_remote_video_emit: Option<std::time::Instant> = None;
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
                        is_local,
                        width,
                        height,
                        i420,
                        is_keyframe: _,
                    } => {
                        let now = std::time::Instant::now();
                        let last_emit = if is_local {
                            &mut last_local_video_emit
                        } else {
                            &mut last_remote_video_emit
                        };
                        if last_emit
                            .is_some_and(|prev| now.duration_since(prev) < MIN_VIDEO_FRAME_INTERVAL)
                        {
                            continue;
                        }
                        use base64::Engine as _;
                        let frame = crate::services::call_media::I420Frame {
                            width,
                            height,
                            data: i420,
                            timestamp_ms: 0,
                        };
                        if let Some(rgba) = crate::services::call_media::video::i420_to_rgba(&frame)
                        {
                            *last_emit = Some(now);
                            let rgba_b64 = base64::engine::general_purpose::STANDARD.encode(rgba);
                            mgr.sink.emit(CoreEvent::CallVideoFrame {
                                is_local,
                                width,
                                height,
                                rgba_b64,
                            });
                        }
                    }
                }
            }
        });

        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        g.media_handle = Some(handle);
        g.media_event_task = Some(event_task);
    }

    pub(super) async fn stop_media_loop(&self, send_end_call_pkt: bool) {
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
