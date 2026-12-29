#![allow(
    clippy::let_underscore_must_use,
    reason = "Real-time video RTP loop ignores dropped worker/hub sends"
)]

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Instant;

use tokio::sync::mpsc;

use super::rtp::{
    assemble_video_rtp_packet, build_rtcp_pli, build_video_rtp, create_video_camera,
    create_video_decoder, create_video_encoder_with_size, is_rtcp_keyframe_request,
    route_assembled_video_frames, PliCooldown,
};
use super::CallAudioMode;
use crate::screen::{default_screen_capture_backend, NullScreenCapture, ScreenCaptureBackend};
use crate::teardown;
use crate::video::{
    bitrate_for_resolution_fps, downscale_i420, packetize_h264_frame, AdaptivePresetController,
    CameraBackend, EncodedVideoFrame, RtpPacer, VideoAssembler, VideoEncoderBackend, VideoFrame,
    VideoFrameHub, VideoHubStats, DEFAULT_VIDEO_FPS, DEFAULT_VIDEO_HEIGHT, DEFAULT_VIDEO_WIDTH,
    KEYFRAME_INTERVAL_FRAMES, MAX_VIDEO_CHUNK, PLI_COOLDOWN_MS, VIDEO_DELTA_PT, VIDEO_KEY_PT,
};
use alolite_protocol::call::{P2pController, P2pOutbound, SrtpContext, SrtpKeyMaterial};

pub(super) struct VideoSessionConfig {
    pub(super) uid: u32,
    pub(super) peer_uid: u32,
    pub(super) audio_mode: CallAudioMode,
    pub(super) stop: Arc<AtomicBool>,
    pub(super) srtp_key: Option<SrtpKeyMaterial>,
    pub(super) init_camera: Option<String>,
    pub(super) init_camera_enabled: bool,
    pub(super) srtp_drop_count: Arc<AtomicU64>,
    pub(super) video_hub: Arc<VideoFrameHub>,
}

pub(super) struct VideoRxOutcome {
    pub(super) received_valid: bool,
    pub(super) pli_outbound: Option<P2pOutbound>,
}

pub(super) struct VideoSessionStats {
    pub(super) paced_packets: u64,
    pub(super) dropped_packets: u64,
    pub(super) rx_pli_sent: u64,
    pub(super) rx_pli_suppressed: u64,
    pub(super) tx_srtp_err: u64,
    pub(super) target_bitrate: u32,
    pub(super) hub: VideoHubStats,
}

/// Encapsulates the full call video media lifecycle: camera capture, async
/// encode/decode worker threads, H.264 packetization/reassembly, SRTP
/// protection, RTP pacing, and PLI keyframe recovery.
pub(super) struct VideoMediaSession {
    uid: u32,
    peer_uid: u32,
    audio_mode: CallAudioMode,
    stop_flag: Arc<AtomicBool>,
    camera_enabled: bool,
    screen_sharing: bool,
    selected_camera_id: Option<String>,
    video_camera: Option<Box<dyn CameraBackend>>,
    screen_capture: Option<Box<dyn ScreenCaptureBackend>>,
    video_assembler: VideoAssembler,
    video_srtp_tx: Option<SrtpContext>,
    video_srtp_rx: Option<SrtpContext>,
    srtp_drop_count: Arc<AtomicU64>,
    video_hub: Arc<VideoFrameHub>,
    video_tx_seq: u16,
    video_tx_ts: u32,
    video_tx_frames: u64,
    pending_force_keyframe: bool,
    video_target_bitrate: u32,
    video_pacer: RtpPacer<P2pOutbound>,
    pli_cooldown: PliCooldown,
    rx_pli_sent: u64,
    rx_pli_suppressed: u64,
    tx_srtp_err: u64,
    enc_job_tx: Option<std::sync::mpsc::SyncSender<(VideoFrame, bool, u32)>>,
    enc_out_rx: mpsc::Receiver<EncodedVideoFrame>,
    dec_job_tx: Option<std::sync::mpsc::SyncSender<Vec<u8>>>,
}

fn apply_adaptive_preset_frame(
    frame: VideoFrame,
    tier: crate::video::VideoQualityTier,
) -> VideoFrame {
    let (dst_w, dst_h) =
        crate::video::fit_within_tier_even(frame.width, frame.height, tier.width, tier.height);
    if dst_w == frame.width && dst_h == frame.height {
        return frame;
    }
    frame
        .to_i420()
        .and_then(|i420| downscale_i420(&i420, dst_w, dst_h))
        .map(VideoFrame::from_i420)
        .unwrap_or(frame)
}

impl VideoMediaSession {
    pub(super) fn new(
        config: VideoSessionConfig,
        spawned_threads: &mut Vec<JoinHandle<()>>,
    ) -> Self {
        let video_srtp_tx = config
            .srtp_key
            .as_ref()
            .and_then(|k| SrtpContext::from_combined(k.as_bytes()).ok());
        let video_srtp_rx = config
            .srtp_key
            .as_ref()
            .and_then(|k| SrtpContext::from_combined(k.as_bytes()).ok());
        let video_camera = config
            .init_camera_enabled
            .then(|| create_video_camera(config.audio_mode, config.init_camera.as_deref()));
        let video_target_bitrate = bitrate_for_resolution_fps(
            DEFAULT_VIDEO_WIDTH,
            DEFAULT_VIDEO_HEIGHT,
            DEFAULT_VIDEO_FPS,
        );

        // Dedicated video encode worker thread (keeps 1080p encode off the 20 ms Opus select! loop).
        let (enc_job_tx, enc_job_rx) = std::sync::mpsc::sync_channel::<(VideoFrame, bool, u32)>(2);
        let (enc_out_tx, enc_out_rx) = mpsc::channel::<EncodedVideoFrame>(4);
        let enc_stop = Arc::clone(&config.stop);
        let enc_thread_guard = teardown::track_thread();
        if let Ok(jh) = std::thread::Builder::new()
            .name("alolite-video-enc".to_string())
            .spawn(move || {
                let _guard = enc_thread_guard;
                let mut encoder: Option<Box<dyn VideoEncoderBackend>> = None;
                let mut dims = (0u32, 0u32);
                let mut bitrate = 0u32;
                let mut preset_ctrl = AdaptivePresetController::new();
                let mut enc_frame_idx: u64 = 0;
                while !enc_stop.load(Ordering::Acquire) {
                    let Ok((frame, force_key, target_bps)) = enc_job_rx.recv() else {
                        break;
                    };
                    if enc_stop.load(Ordering::Acquire) {
                        break;
                    }
                    let frame_idx = enc_frame_idx;
                    enc_frame_idx = enc_frame_idx.saturating_add(1);

                    let is_sw_encoder = encoder
                        .as_ref()
                        .is_some_and(|e| !matches!(e.backend_name(), "mf-h264-hw" | "vaapi-h264"));
                    if is_sw_encoder && preset_ctrl.should_skip_frame(frame_idx, DEFAULT_VIDEO_FPS)
                    {
                        continue;
                    }

                    let active_tier = preset_ctrl.current_tier();
                    let adaptive_active = is_sw_encoder && preset_ctrl.tier_index() > 0;
                    let effective_frame = if adaptive_active {
                        apply_adaptive_preset_frame(frame, active_tier)
                    } else {
                        frame
                    };
                    let effective_bps = if adaptive_active {
                        target_bps.min(active_tier.target_bitrate_bps)
                    } else {
                        target_bps
                    };

                    if encoder.is_none() || dims != (effective_frame.width, effective_frame.height)
                    {
                        encoder = Some(create_video_encoder_with_size(
                            effective_frame.width,
                            effective_frame.height,
                            effective_bps,
                        ));
                        dims = (effective_frame.width, effective_frame.height);
                        bitrate = effective_bps;
                    } else if bitrate != effective_bps {
                        if let Some(enc) = encoder.as_mut() {
                            enc.set_bitrate(effective_bps);
                        }
                        bitrate = effective_bps;
                    }
                    if let Some(enc) = encoder.as_mut() {
                        if force_key {
                            enc.force_keyframe();
                        }
                        let started = Instant::now();
                        if let Ok(Some(encoded)) = enc.encode_frame(&effective_frame) {
                            let _ = enc_out_tx.try_send(encoded);
                        }
                        if !matches!(enc.backend_name(), "mf-h264-hw" | "vaapi-h264") {
                            let elapsed_ms =
                                u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                            let _ = preset_ctrl.observe_encode_duration_ms(elapsed_ms);
                        }
                    }
                }
            })
        {
            spawned_threads.push(jh);
        }

        // Dedicated video decode worker thread (used when WebCodecs passthrough is inactive).
        let (dec_job_tx, dec_job_rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(4);
        let dec_hub = Arc::clone(&config.video_hub);
        let dec_stop = Arc::clone(&config.stop);
        let dec_thread_guard = teardown::track_thread();
        if let Ok(jh) = std::thread::Builder::new()
            .name("alolite-video-dec".to_string())
            .spawn(move || {
                let _guard = dec_thread_guard;
                let mut decoder = create_video_decoder();
                while !dec_stop.load(Ordering::Acquire) {
                    let Ok(annex_b) = dec_job_rx.recv() else {
                        break;
                    };
                    if dec_stop.load(Ordering::Acquire) {
                        break;
                    }
                    if let Ok(Some(frame)) = decoder.decode_annex_b_frame(&annex_b) {
                        let _ = dec_hub.publish_yuv(false, &frame);
                    }
                }
            })
        {
            spawned_threads.push(jh);
        }

        Self {
            uid: config.uid,
            peer_uid: config.peer_uid,
            audio_mode: config.audio_mode,
            stop_flag: config.stop,
            camera_enabled: config.init_camera_enabled,
            screen_sharing: false,
            selected_camera_id: config.init_camera,
            video_camera,
            screen_capture: None,
            video_assembler: VideoAssembler::new(false),
            video_srtp_tx,
            video_srtp_rx,
            srtp_drop_count: config.srtp_drop_count,
            video_hub: config.video_hub,
            video_tx_seq: 1,
            video_tx_ts: 0,
            video_tx_frames: 0,
            pending_force_keyframe: true,
            video_target_bitrate,
            video_pacer: RtpPacer::new(video_target_bitrate, Instant::now()),
            pli_cooldown: PliCooldown::new(PLI_COOLDOWN_MS),
            rx_pli_sent: 0,
            rx_pli_suppressed: 0,
            tx_srtp_err: 0,
            enc_job_tx: Some(enc_job_tx),
            enc_out_rx,
            dec_job_tx: Some(dec_job_tx),
        }
    }

    pub(super) fn set_camera_enabled(&mut self, enabled: bool) {
        let prev = std::mem::replace(&mut self.camera_enabled, enabled);
        if enabled && !prev {
            self.video_camera = Some(create_video_camera(
                self.audio_mode,
                self.selected_camera_id.as_deref(),
            ));
            self.video_tx_frames = 0;
            self.pending_force_keyframe = true;
        } else if !enabled && prev {
            self.video_camera = None;
            if !self.screen_sharing {
                self.video_pacer.clear();
            }
        }
    }

    pub(super) fn set_screen_share_enabled(&mut self, enabled: bool) {
        if enabled == self.screen_sharing {
            return;
        }
        if enabled {
            let mut backend: Box<dyn ScreenCaptureBackend> = match self.audio_mode {
                CallAudioMode::Null => Box::new(NullScreenCapture::default()),
                _ => default_screen_capture_backend(),
            };
            match backend.open() {
                Ok(_) => {
                    self.screen_capture = Some(backend);
                    self.screen_sharing = true;
                    self.video_tx_frames = 0;
                    self.pending_force_keyframe = true;
                }
                Err(err) => {
                    alolite_common::logger::log_tag(
                        "call::video",
                        alolite_common::logger::LogLevel::Warn,
                        &format!("screen capture open failed: {err}"),
                    );
                }
            }
        } else {
            if let Some(mut cap) = self.screen_capture.take() {
                cap.close();
            }
            self.screen_sharing = false;
            if self.camera_enabled {
                self.pending_force_keyframe = true;
            } else {
                self.video_pacer.clear();
            }
        }
    }

    pub(super) fn set_camera_device(&mut self, camera_id: Option<String>) {
        let changed = self.selected_camera_id != camera_id;
        self.selected_camera_id = camera_id;
        if changed && self.camera_enabled {
            self.video_camera = Some(create_video_camera(
                self.audio_mode,
                self.selected_camera_id.as_deref(),
            ));
        }
    }

    pub(super) fn on_rtcp_payload(&mut self, rtcp_payload: &[u8]) {
        if is_rtcp_keyframe_request(rtcp_payload) {
            self.pending_force_keyframe = true;
        }
    }

    pub(super) fn on_incoming_relay_video(
        &mut self,
        payload: &[u8],
        held: bool,
        now_ms: u64,
        p2p: &mut P2pController,
    ) -> VideoRxOutcome {
        if is_rtcp_keyframe_request(payload) {
            self.pending_force_keyframe = true;
            return VideoRxOutcome {
                received_valid: true,
                pli_outbound: None,
            };
        }
        self.on_incoming_video_rtp(payload, held, now_ms, p2p)
    }

    pub(super) fn on_incoming_video_rtp(
        &mut self,
        payload: &[u8],
        held: bool,
        now_ms: u64,
        p2p: &mut P2pController,
    ) -> VideoRxOutcome {
        if held {
            return VideoRxOutcome {
                received_valid: false,
                pli_outbound: None,
            };
        }
        let Some(frames) = assemble_video_rtp_packet(
            payload,
            self.video_srtp_rx.as_mut(),
            &mut self.video_assembler,
            &self.srtp_drop_count,
            now_ms,
        ) else {
            return VideoRxOutcome {
                received_valid: false,
                pli_outbound: None,
            };
        };

        if let Some(ref dec_job_tx) = self.dec_job_tx {
            route_assembled_video_frames(frames, &self.video_hub, dec_job_tx);
        }

        let need_pli = std::mem::take(&mut self.video_assembler.gap_detected)
            || self.video_hub.take_pli_request();
        let pli_outbound = if need_pli {
            self.maybe_build_pli(now_ms, p2p)
        } else {
            None
        };

        VideoRxOutcome {
            received_valid: true,
            pli_outbound,
        }
    }

    pub(super) fn on_video_tick(
        &mut self,
        held: bool,
        has_route: bool,
        now_ms: u64,
        p2p: &mut P2pController,
    ) -> Option<P2pOutbound> {
        let pli_outbound = if self.video_hub.take_pli_request() && has_route {
            self.maybe_build_pli(now_ms, p2p)
        } else {
            None
        };

        if (self.screen_sharing || self.camera_enabled) && !held {
            let next_frame = if self.screen_sharing {
                self.screen_capture
                    .as_mut()
                    .and_then(|cap| cap.read_frame().ok().flatten())
                    .map(VideoFrame::from_i420)
            } else {
                self.video_camera
                    .as_mut()
                    .and_then(|cam| cam.read_frame().ok().flatten())
            };
            if let Some(frame) = next_frame {
                let _ = self.video_hub.publish_yuv(true, &frame);
                if has_route {
                    let next_bps =
                        bitrate_for_resolution_fps(frame.width, frame.height, DEFAULT_VIDEO_FPS);
                    if next_bps != self.video_target_bitrate {
                        self.video_target_bitrate = next_bps;
                        self.video_pacer.set_bitrate_bps(next_bps);
                    }
                    let periodic_key = self.video_tx_frames == 0
                        || self.video_tx_frames == 24
                        || self
                            .video_tx_frames
                            .is_multiple_of(KEYFRAME_INTERVAL_FRAMES);
                    let force_key = self.pending_force_keyframe || periodic_key;
                    if let Some(ref enc_job_tx) = self.enc_job_tx {
                        if enc_job_tx
                            .try_send((frame, force_key, self.video_target_bitrate))
                            .is_ok()
                        {
                            self.pending_force_keyframe = false;
                        }
                    }
                }
            }
        }

        pli_outbound
    }

    pub(super) async fn recv_encoded(&mut self) -> Option<EncodedVideoFrame> {
        self.enc_out_rx.recv().await
    }

    pub(super) fn on_encoded_frame(
        &mut self,
        encoded: EncodedVideoFrame,
        held: bool,
        p2p: &mut P2pController,
        now: Instant,
    ) -> Vec<P2pOutbound> {
        if (!self.camera_enabled && !self.screen_sharing) || held {
            return Vec::new();
        }
        self.video_tx_frames = self.video_tx_frames.saturating_add(1);
        let pt = if encoded.is_keyframe {
            VIDEO_KEY_PT
        } else {
            VIDEO_DELTA_PT
        };
        let chunks = packetize_h264_frame(&encoded.annex_b, MAX_VIDEO_CHUNK);
        let count = chunks.len();
        let mut paced_items = Vec::with_capacity(count);
        for (idx, chunk) in chunks.into_iter().enumerate() {
            let seq = self.video_tx_seq;
            self.video_tx_seq = self.video_tx_seq.wrapping_add(1);
            // Derive a video SSRC distinct from audio SSRC (`uid.max(1)`) so audio and video
            // never share the same (key, salt, SSRC, ROC, seq) AES-128-CTR keystream.
            let video_ssrc = (self.uid.max(1) ^ 0x8000_0000).max(1);
            let rtp = build_video_rtp(
                seq,
                self.video_tx_ts,
                pt,
                idx + 1 == count,
                video_ssrc,
                &chunk,
            );
            let Some(ctx) = self.video_srtp_tx.as_mut() else {
                self.tx_srtp_err += 1;
                continue;
            };
            let wire = match ctx.protect_rtp(&rtp) {
                Ok(p) => p,
                Err(_) => {
                    self.tx_srtp_err += 1;
                    continue;
                }
            };
            let wire_len = wire.len();
            paced_items.push((p2p.build_outbound_video(wire), wire_len));
        }
        self.video_tx_ts = self.video_tx_ts.wrapping_add(3750);
        self.video_pacer.enqueue_frame(paced_items, now);
        self.video_pacer.poll_ready(now)
    }

    pub(super) fn has_paced_packets(&self) -> bool {
        self.video_pacer.queued_len() > 0
    }

    pub(super) fn next_pacer_wake(&self, now: Instant) -> Option<Instant> {
        self.video_pacer.next_wake_at(now)
    }

    pub(super) fn poll_paced(&mut self, now: Instant) -> Vec<P2pOutbound> {
        self.video_pacer.poll_ready(now)
    }

    pub(super) fn stats(&self) -> VideoSessionStats {
        VideoSessionStats {
            paced_packets: self.video_pacer.paced_packets(),
            dropped_packets: self.video_pacer.dropped_packets(),
            rx_pli_sent: self.rx_pli_sent,
            rx_pli_suppressed: self.rx_pli_suppressed,
            tx_srtp_err: self.tx_srtp_err,
            target_bitrate: self.video_target_bitrate,
            hub: self.video_hub.stats(),
        }
    }

    pub(super) fn shutdown(&mut self) -> Option<Box<dyn CameraBackend>> {
        self.stop_flag.store(true, Ordering::Release);
        self.enc_job_tx.take();
        self.dec_job_tx.take();
        self.video_pacer.clear();
        self.video_camera.take()
    }

    fn maybe_build_pli(&mut self, now_ms: u64, p2p: &mut P2pController) -> Option<P2pOutbound> {
        if self.pli_cooldown.try_trigger(now_ms) {
            self.rx_pli_sent += 1;
            let pli = build_rtcp_pli(self.uid, self.peer_uid);
            Some(p2p.build_outbound_video_rtcp(pli))
        } else {
            self.rx_pli_suppressed += 1;
            None
        }
    }
}

impl Drop for VideoMediaSession {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}
