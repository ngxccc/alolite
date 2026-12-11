#![allow(
    clippy::let_underscore_must_use,
    reason = "Real-time audio/RTP loop ignores dropped channel/UDP sends"
)]

#[cfg(alolite_call_native)]
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
#[cfg(alolite_call_native)]
use std::sync::{Arc, Mutex as StdMutex};
#[cfg(alolite_call_native)]
use std::time::Duration;

use anyhow::Result;
#[cfg(alolite_call_native)]
use tokio::sync::mpsc;

#[cfg(alolite_call_native)]
use crate::services::call_media::FRAME_SAMPLES;
use crate::services::call_media::{
    NetEq, NetEqConfig, NullOpusDecoder, NullOpusEncoder, OpusDecoderBackend, OpusEncoderBackend,
};

pub(super) fn create_opus_encoder() -> Box<dyn OpusEncoderBackend> {
    #[cfg(alolite_call_native)]
    if let Ok(enc) = crate::services::call_media::LibOpusEncoder::new(24_000) {
        return Box::new(enc);
    }
    Box::new(NullOpusEncoder)
}

pub(super) fn create_neteq() -> NetEq<Box<dyn OpusDecoderBackend>> {
    let dec: Box<dyn OpusDecoderBackend> = {
        #[cfg(alolite_call_native)]
        {
            match crate::services::call_media::LibOpusDecoder::new() {
                Ok(d) => Box::new(d),
                Err(_) => Box::new(NullOpusDecoder),
            }
        }
        #[cfg(not(alolite_call_native))]
        {
            Box::new(NullOpusDecoder)
        }
    };
    NetEq::new(dec, NetEqConfig::default())
}

impl OpusDecoderBackend for Box<dyn OpusDecoderBackend> {
    fn decode(&mut self, packet: &[u8], pcm: &mut [i16], decode_fec: bool) -> Result<usize> {
        (**self).decode(packet, pcm, decode_fec)
    }

    fn decode_plc(&mut self, pcm: &mut [i16], frame_samples: usize) -> Result<usize> {
        (**self).decode_plc(pcm, frame_samples)
    }
}

#[cfg(alolite_call_native)]
pub fn scale_pcm_pct(samples: &mut [i16], pct: u8) {
    if pct == 100 {
        return;
    }
    let factor = f32::from(pct) / 100.0;
    for s in samples.iter_mut() {
        let scaled = (f32::from(*s) * factor).round() as i32;
        *s = scaled.clamp(-32_768, 32_767) as i16;
    }
}

#[cfg(alolite_call_native)]
pub fn pcm_level_pct(samples: &[i16]) -> u8 {
    let db = crate::services::call_media::AudioLeveler::compute_level_db(samples);
    let norm = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
    (norm * 100.0).round() as u8
}

#[cfg(alolite_call_native)]
pub(super) struct AudioThreadsConfig {
    pub(super) call_id: u32,
    pub(super) muted: Arc<AtomicBool>,
    pub(super) held: Arc<AtomicBool>,
    pub(super) stop: Arc<AtomicBool>,
    pub(super) reopen_mic: Arc<AtomicBool>,
    pub(super) reopen_spk: Arc<AtomicBool>,
    pub(super) pending_devices: Arc<StdMutex<(Option<String>, Option<String>)>>,
    pub(super) mic_volume_pct: Arc<AtomicU8>,
    pub(super) speaker_volume_pct: Arc<AtomicU8>,
    pub(super) auto_mic_agc: Arc<AtomicBool>,
    pub(super) auto_speaker_agc: Arc<AtomicBool>,
    pub(super) ai_noise_suppression: Arc<AtomicBool>,
    pub(super) live_mic_level: Arc<AtomicU8>,
    pub(super) live_spk_level: Arc<AtomicU8>,
    pub(super) live_mic_gain_pct: Arc<AtomicU8>,
    pub(super) live_spk_gain_pct: Arc<AtomicU8>,
    pub(super) tx_up: mpsc::Sender<[i16; FRAME_SAMPLES]>,
    pub(super) neteq: Arc<StdMutex<NetEq<Box<dyn OpusDecoderBackend>>>>,
    pub(super) dump_dir: std::path::PathBuf,
}

#[cfg(alolite_call_native)]
pub(super) fn spawn_audio_threads(config: AudioThreadsConfig) -> Vec<std::thread::JoinHandle<()>> {
    use std::sync::atomic::AtomicI32;

    use crate::services::call_media::{
        media_timer, normalize_device_id, teardown,
        wav_dump::{self, WavDumpMsg},
        Apm, AudioLeveler, LevelerConfig, NativeCapture, NativePlayback, PcmGainLimiter,
        PopOutcome, CHANNELS, SAMPLE_RATE_HZ,
    };

    let AudioThreadsConfig {
        call_id,
        muted,
        held,
        stop,
        reopen_mic,
        reopen_spk,
        pending_devices,
        mic_volume_pct,
        speaker_volume_pct,
        auto_mic_agc,
        auto_speaker_agc,
        ai_noise_suppression,
        live_mic_level,
        live_spk_level,
        live_mic_gain_pct,
        live_spk_gain_pct,
        tx_up,
        neteq,
        dump_dir,
    } = config;

    let (cap_wav_tx, pb_wav_tx, wav_handle) = match wav_dump::start_from_env(call_id, &dump_dir) {
        Some((c, p, h)) => (Some(c), Some(p), Some(h)),
        None => (None, None, None),
    };

    let apm: Option<Arc<StdMutex<Apm>>> =
        match Apm::new(SAMPLE_RATE_HZ as i32, CHANNELS as i32, true, true, true) {
            Ok(a) => {
                crate::logger::call_debug("[DEBUG-call] webrtc_apm enabled (AEC+NS+HPF+AGC)");
                Some(Arc::new(StdMutex::new(a)))
            }
            Err(e) => {
                crate::logger::call_debug(&format!("[DEBUG-call] webrtc_apm unavailable: {e}"));
                None
            }
        };

    let cap_latency_ms = Arc::new(AtomicI32::new(20));
    let pb_latency_ms = Arc::new(AtomicI32::new(60));
    let far_active = Arc::new(AtomicBool::new(false));

    let (init_mic, init_spk) = pending_devices
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();

    let cap_stop = Arc::clone(&stop);
    let cap_held = Arc::clone(&held);
    let cap_pending = Arc::clone(&pending_devices);
    let cap_apm = apm.as_ref().map(Arc::clone);
    let cap_lat_out = Arc::clone(&cap_latency_ms);
    let cap_far_active = Arc::clone(&far_active);
    let cap_thread_guard = teardown::track_thread();
    let cap_handle = std::thread::spawn(move || {
        let _thread_guard = cap_thread_guard;
        let _media_timer = media_timer::acquire();
        let open_cap = |mic: Option<&str>| -> Option<NativeCapture> {
            match NativeCapture::open(normalize_device_id(mic)) {
                Ok(c) => {
                    crate::logger::call_debug(&format!(
                        "[DEBUG-call] capture_open ok mic={:?}",
                        normalize_device_id(mic)
                    ));
                    Some(c)
                }
                Err(e) => {
                    crate::logger::call_debug(&format!(
                        "[DEBUG-call] capture_open FAILED mic={:?} err={e}",
                        normalize_device_id(mic)
                    ));
                    crate::logger::log_error(
                        "call::audio",
                        &format!("NativeCapture open failed: {e}"),
                    );
                    None
                }
            }
        };

        let mut capture = open_cap(init_mic.as_deref());
        let mut mic_leveler =
            AudioLeveler::new(LevelerConfig::mic(), Some(Arc::clone(&cap_far_active)));
        let mut mic_limiter = PcmGainLimiter::default();
        let mut dfn: Option<alolite_deepfilternet::DeepFilterNet16k> = None;
        let mut cap_buf = [0i16; FRAME_SAMPLES];
        let silence = [0i16; FRAME_SAMPLES];
        let mut last_stats_at = std::time::Instant::now();
        let mut cap_ok: u64 = 0;
        let mut cap_err: u64 = 0;
        let mut cap_peak: i32 = 0;
        let mut cap_max_ms: u128 = 0;
        let mut tx_up_drop: u64 = 0;

        while !cap_stop.load(Ordering::Relaxed) {
            if reopen_mic.swap(false, Ordering::AcqRel) {
                let mic = cap_pending
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .0
                    .clone();
                drop(capture);
                mic_limiter.reset();
                if let Some(ref mut d) = dfn {
                    d.reset();
                }
                capture = open_cap(mic.as_deref());
            }

            let t0 = std::time::Instant::now();
            let read_ok = match capture.as_mut() {
                Some(cap) => match cap.read_frame(&mut cap_buf) {
                    Ok(()) => true,
                    Err(e) => {
                        cap_err += 1;
                        if cap_err == 1 {
                            crate::logger::call_debug(&format!(
                                "[DEBUG-call] audio_read_err err={e}"
                            ));
                        }
                        std::thread::sleep(Duration::from_millis(20));
                        false
                    }
                },
                None => {
                    std::thread::sleep(Duration::from_millis(20));
                    cap_buf = silence;
                    true
                }
            };

            if read_ok && !cap_held.load(Ordering::Relaxed) {
                cap_ok += 1;
                cap_max_ms = cap_max_ms.max(t0.elapsed().as_millis());
                let raw_buf = cap_buf;
                if !muted.load(Ordering::Relaxed) {
                    if let Some(ref a) = cap_apm {
                        a.lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .process_capture(&mut cap_buf);
                    }
                    if ai_noise_suppression.load(Ordering::Relaxed) {
                        if dfn.is_none()
                            && crate::services::call_media::dfn_weights::ensure_weights_ready_nonblocking()
                        {
                            dfn = alolite_deepfilternet::DeepFilterNet16k::try_new();
                        }
                        if let Some(ref mut filter) = dfn {
                            filter.process_i16(&mut cap_buf);
                        }
                    } else if let Some(ref mut d) = dfn {
                        d.reset();
                    }
                    if auto_mic_agc.load(Ordering::Relaxed) {
                        mic_leveler.process(&mut cap_buf);
                        mic_limiter.limit_unity(&mut cap_buf);
                        live_mic_gain_pct.store(mic_leveler.gain_pct(), Ordering::Relaxed);
                    } else {
                        let pct = mic_volume_pct.load(Ordering::Relaxed);
                        mic_limiter.process_pct(&mut cap_buf, pct);
                        live_mic_gain_pct.store(pct, Ordering::Relaxed);
                    }
                    live_mic_level.store(pcm_level_pct(&cap_buf), Ordering::Relaxed);
                    for &s in &cap_buf {
                        cap_peak = cap_peak.max((s as i32).abs());
                    }
                    if let Some(ref tx) = cap_wav_tx {
                        let _ = tx.try_send(WavDumpMsg::Capture {
                            raw: raw_buf,
                            proc: cap_buf,
                        });
                    }
                    if tx_up.try_send(cap_buf).is_err() {
                        tx_up_drop += 1;
                    }
                } else {
                    mic_limiter.reset();
                    if let Some(ref mut d) = dfn {
                        d.reset();
                    }
                    live_mic_level.store(0, Ordering::Relaxed);
                    if let Some(ref tx) = cap_wav_tx {
                        let _ = tx.try_send(WavDumpMsg::Capture {
                            raw: raw_buf,
                            proc: silence,
                        });
                    }
                    if tx_up.try_send(silence).is_err() {
                        tx_up_drop += 1;
                    }
                }
            }

            if last_stats_at.elapsed() >= Duration::from_secs(1) {
                if let Some(us) = capture.as_ref().and_then(NativeCapture::latency_us) {
                    let ms = i32::try_from((us / 1000).min(200)).unwrap_or(20);
                    cap_lat_out.store(ms, Ordering::Relaxed);
                }
                crate::logger::call_debug(&format!(
                    "[DEBUG-call] capture_stats cap_ok={cap_ok} cap_err={cap_err} cap_peak={cap_peak} cap_max_ms={cap_max_ms} tx_up_drop={tx_up_drop}"
                ));
                last_stats_at = std::time::Instant::now();
                cap_ok = 0;
                cap_err = 0;
                cap_peak = 0;
                cap_max_ms = 0;
                tx_up_drop = 0;
            }
        }
    });

    let pb_pending = Arc::clone(&pending_devices);
    let pb_thread_guard = teardown::track_thread();
    let pb_handle = std::thread::spawn(move || {
        let _thread_guard = pb_thread_guard;
        let _media_timer = media_timer::acquire();
        let open_pb = |spk: Option<&str>| -> Option<NativePlayback> {
            match NativePlayback::open(normalize_device_id(spk)) {
                Ok(p) => {
                    crate::logger::call_debug(&format!(
                        "[DEBUG-call] playback_open ok spk={:?}",
                        normalize_device_id(spk)
                    ));
                    Some(p)
                }
                Err(e) => {
                    crate::logger::call_debug(&format!(
                        "[DEBUG-call] playback_open FAILED spk={:?} err={e}",
                        normalize_device_id(spk)
                    ));
                    crate::logger::log_error(
                        "call::audio",
                        &format!("NativePlayback open failed: {e}"),
                    );
                    None
                }
            }
        };

        let mut playback = open_pb(init_spk.as_deref());
        let mut spk_leveler = AudioLeveler::new(LevelerConfig::speaker(), None);
        let mut spk_limiter = PcmGainLimiter::default();
        let mut last_far_speech = std::time::Instant::now()
            .checked_sub(Duration::from_secs(1))
            .unwrap_or_else(std::time::Instant::now);
        let mut play_buf = [0i16; FRAME_SAMPLES];
        let silence = [0i16; FRAME_SAMPLES];
        let mut last_stats_at = std::time::Instant::now();
        let mut play_ok: u64 = 0;
        let mut play_plc: u64 = 0;
        let mut play_buf_wait: u64 = 0;
        let mut play_err: u64 = 0;
        let mut play_peak: i32 = 0;
        let mut play_max_ms: u128 = 0;

        while !stop.load(Ordering::Relaxed) {
            if reopen_spk.swap(false, Ordering::AcqRel) {
                let spk = pb_pending
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .1
                    .clone();
                drop(playback);
                spk_limiter.reset();
                playback = open_pb(spk.as_deref());
            }

            let frame = if held.load(Ordering::Relaxed) {
                spk_limiter.reset();
                far_active.store(false, Ordering::Relaxed);
                live_spk_level.store(0, Ordering::Relaxed);
                silence
            } else {
                let outcome = {
                    let mut g = neteq.lock().unwrap_or_else(|e| e.into_inner());
                    g.pop_frame(&mut play_buf)
                };
                match outcome {
                    Ok(
                        PopOutcome::Decoded { .. } | PopOutcome::Carry | PopOutcome::FecRecovered,
                    ) => {
                        play_ok += 1;
                        if auto_speaker_agc.load(Ordering::Relaxed) {
                            spk_leveler.process(&mut play_buf);
                            spk_limiter.limit_unity(&mut play_buf);
                            live_spk_gain_pct.store(spk_leveler.gain_pct(), Ordering::Relaxed);
                        } else {
                            let pct = speaker_volume_pct.load(Ordering::Relaxed);
                            spk_limiter.process_pct(&mut play_buf, pct);
                            live_spk_gain_pct.store(pct, Ordering::Relaxed);
                        }
                        live_spk_level.store(pcm_level_pct(&play_buf), Ordering::Relaxed);
                        let sum_sq: i64 =
                            play_buf.iter().map(|&v| i64::from(v) * i64::from(v)).sum();
                        if sum_sq / FRAME_SAMPLES as i64 > 100_000 {
                            last_far_speech = std::time::Instant::now();
                            far_active.store(true, Ordering::Relaxed);
                        } else if last_far_speech.elapsed() >= Duration::from_millis(300) {
                            far_active.store(false, Ordering::Relaxed);
                        }
                        for &s in &play_buf {
                            play_peak = play_peak.max((s as i32).abs());
                        }
                        play_buf
                    }
                    Ok(PopOutcome::Plc) => {
                        play_plc += 1;
                        if auto_speaker_agc.load(Ordering::Relaxed) {
                            spk_leveler.process(&mut play_buf);
                            spk_limiter.limit_unity(&mut play_buf);
                            live_spk_gain_pct.store(spk_leveler.gain_pct(), Ordering::Relaxed);
                        } else {
                            let pct = speaker_volume_pct.load(Ordering::Relaxed);
                            spk_limiter.process_pct(&mut play_buf, pct);
                            live_spk_gain_pct.store(pct, Ordering::Relaxed);
                        }
                        live_spk_level.store(pcm_level_pct(&play_buf), Ordering::Relaxed);
                        play_buf
                    }
                    Ok(PopOutcome::Buffering) => {
                        play_buf_wait += 1;
                        live_spk_level.store(0, Ordering::Relaxed);
                        if last_far_speech.elapsed() >= Duration::from_millis(300) {
                            far_active.store(false, Ordering::Relaxed);
                        }
                        spk_limiter.finish_pcm().unwrap_or(silence)
                    }
                    Err(e) => {
                        play_err += 1;
                        live_spk_level.store(0, Ordering::Relaxed);
                        if play_err == 1 {
                            crate::logger::call_debug(&format!(
                                "[DEBUG-call] neteq_pop_err err={e}"
                            ));
                        }
                        silence
                    }
                }
            };

            if let Some(ref tx) = pb_wav_tx {
                let _ = tx.try_send(WavDumpMsg::Render(frame));
            }
            if let Some(ref a) = apm {
                a.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .process_render(&frame);
            }

            let t1 = std::time::Instant::now();
            match playback.as_mut() {
                Some(pb) => {
                    if let Err(e) = pb.write_frame(&frame) {
                        play_err += 1;
                        if play_err == 1 {
                            crate::logger::call_debug(&format!(
                                "[DEBUG-call] audio_write_err err={e}"
                            ));
                        }
                        std::thread::sleep(Duration::from_millis(20));
                    } else {
                        play_max_ms = play_max_ms.max(t1.elapsed().as_millis());
                    }
                }
                None => {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }

            if last_stats_at.elapsed() >= Duration::from_secs(1) {
                if let Some(us) = playback.as_ref().and_then(NativePlayback::latency_us) {
                    let ms = i32::try_from((us / 1000).min(200)).unwrap_or(60);
                    pb_latency_ms.store(ms, Ordering::Relaxed);
                }
                let total_delay = (cap_latency_ms.load(Ordering::Relaxed)
                    + pb_latency_ms.load(Ordering::Relaxed))
                .clamp(20, 250);
                if let Some(ref a) = apm {
                    a.lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .set_delay_ms(total_delay);
                }
                crate::logger::call_debug(&format!(
                    "[DEBUG-call] playout_stats play_ok={play_ok} play_plc={play_plc} play_wait={play_buf_wait} play_err={play_err} play_peak={play_peak} play_max_ms={play_max_ms} apm_delay_ms={total_delay}"
                ));
                last_stats_at = std::time::Instant::now();
                play_ok = 0;
                play_plc = 0;
                play_buf_wait = 0;
                play_err = 0;
                play_peak = 0;
                play_max_ms = 0;
            }
        }
    });

    let mut handles = vec![cap_handle, pb_handle];
    if let Some(h) = wav_handle {
        handles.push(h);
    }
    handles
}
