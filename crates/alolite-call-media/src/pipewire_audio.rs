//! Native Linux PipeWire audio capture/playback backend with automatic
//! `libpulse-simple` fallback (Refs #366).

use std::path::{Path, PathBuf};

/// User-selectable Linux audio backend preference (`ALOLITE_AUDIO_BACKEND`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AudioBackendPreference {
    /// Prefer native PipeWire when a PipeWire daemon socket is reachable,
    /// falling back automatically to `libpulse-simple`.
    #[default]
    Auto,
    /// Force native PipeWire (no automatic PulseAudio fallback).
    PipeWire,
    /// Force `libpulse-simple` (skip native PipeWire).
    Pulse,
}

/// Parses `ALOLITE_AUDIO_BACKEND` (`auto` | `pipewire` | `pw` | `pulse` | `pulseaudio`).
#[must_use]
pub fn parse_audio_backend_preference(raw: &str) -> AudioBackendPreference {
    match raw.trim().to_ascii_lowercase().as_str() {
        "pipewire" | "pw" => AudioBackendPreference::PipeWire,
        "pulse" | "pulseaudio" | "pa" => AudioBackendPreference::Pulse,
        _ => AudioBackendPreference::Auto,
    }
}

/// Reads the active `ALOLITE_AUDIO_BACKEND` environment preference.
#[must_use]
pub fn audio_backend_preference() -> AudioBackendPreference {
    std::env::var("ALOLITE_AUDIO_BACKEND")
        .map(|v| parse_audio_backend_preference(&v))
        .unwrap_or(AudioBackendPreference::Auto)
}

/// Resolves the expected PipeWire daemon socket path from `PIPEWIRE_REMOTE` and `XDG_RUNTIME_DIR`.
#[must_use]
pub fn resolve_pipewire_socket_path(
    runtime_dir: Option<&Path>,
    pipewire_remote: Option<&str>,
) -> Option<PathBuf> {
    let remote = pipewire_remote
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("pipewire-0");
    let remote_path = Path::new(remote);
    if remote_path.is_absolute() {
        return Some(remote_path.to_path_buf());
    }
    runtime_dir.map(|dir| dir.join(remote_path))
}

/// Returns `true` when the local PipeWire daemon socket exists on disk.
#[must_use]
pub fn is_pipewire_runtime_available() -> bool {
    let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let remote = std::env::var("PIPEWIRE_REMOTE").ok();
    resolve_pipewire_socket_path(runtime_dir.as_deref(), remote.as_deref())
        .is_some_and(|p| p.exists())
}

#[cfg(all(alolite_call_native, target_os = "linux"))]
mod native {
    use std::collections::VecDeque;
    use std::io::Cursor;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{mpsc, Arc, Condvar, Mutex, Once};
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};

    use anyhow::{bail, Result};
    use pipewire as pw;
    use pw::properties::properties;
    use pw::spa::param::audio::{AudioFormat, AudioInfoRaw};
    use pw::spa::pod::serialize::PodSerializer;
    use pw::spa::pod::Pod;
    use pw::spa::utils::Direction;

    use crate::{AudioBackend, CHANNELS, FRAME_SAMPLES, SAMPLE_RATE_HZ};

    const MAX_RING_SAMPLES: usize = FRAME_SAMPLES * 25; // 500 ms cap
    const IO_WAIT_TIMEOUT: Duration = Duration::from_secs(2);
    static PW_INIT: Once = Once::new();

    fn ensure_pw_init() {
        PW_INIT.call_once(|| {
            pw::init();
        });
    }

    fn build_pcm_format_pod() -> Result<Vec<u8>> {
        let mut audio_info = AudioInfoRaw::new();
        audio_info.set_format(AudioFormat::S16LE);
        audio_info.set_rate(SAMPLE_RATE_HZ);
        audio_info.set_channels(u32::try_from(CHANNELS).unwrap_or(1));

        let obj = pw::spa::pod::Object {
            type_: pw::spa::utils::SpaTypes::ObjectParamFormat.as_raw(),
            id: pw::spa::param::ParamType::EnumFormat.as_raw(),
            properties: audio_info.into(),
        };
        let bytes =
            PodSerializer::serialize(Cursor::new(Vec::new()), &pw::spa::pod::Value::Object(obj))
                .map_err(|err| {
                    anyhow::anyhow!("failed to serialize PipeWire SPA audio format: {err:?}")
                })?
                .0
                .into_inner();
        Ok(bytes)
    }

    fn stream_latency_us(stream: &pw::stream::Stream) -> Option<u64> {
        let time = stream.time().ok()?;
        let rate = time.rate();
        let denom = u64::from(rate.denom);
        if denom == 0 {
            return None;
        }
        let delay_ticks = u64::try_from(time.delay().max(0)).ok()?;
        let num = u64::from(rate.num.max(1));
        let us = delay_ticks.saturating_mul(num).saturating_mul(1_000_000) / denom;
        Some(us.min(500_000))
    }

    /// `pipewire = "0.10.1"` does not re-export `pw::keys::TARGET_OBJECT`.
    const TARGET_OBJECT_KEY: &str = "target.object";

    fn build_stream_props(
        category: &str,
        target_dev: Option<&str>,
    ) -> pw::properties::PropertiesBox {
        let mut props = properties! {
            *pw::keys::MEDIA_TYPE => "Audio",
            *pw::keys::MEDIA_CATEGORY => category,
            *pw::keys::MEDIA_ROLE => "Communication",
            *pw::keys::APP_NAME => "AloLite",
            *pw::keys::NODE_LATENCY => "320/16000",
        };
        if let Some(dev) = target_dev {
            props.insert(TARGET_OBJECT_KEY, dev);
        }
        props
    }

    fn handle_capture_process(
        stream: &pw::stream::Stream,
        latency_cb: &AtomicU64,
        ring_cb: &(Mutex<VecDeque<i16>>, Condvar),
    ) {
        if let Some(us) = stream_latency_us(stream) {
            latency_cb.store(us, Ordering::Relaxed);
        }
        let Some(mut buffer) = stream.dequeue_buffer() else {
            return;
        };
        let datas = buffer.datas_mut();
        let Some(data) = datas.first_mut() else {
            return;
        };
        let chunk = data.chunk();
        let offset = usize::try_from(chunk.offset()).unwrap_or(0);
        let size = usize::try_from(chunk.size()).unwrap_or(0);
        let Some(slice) = data.data() else {
            return;
        };
        let end = offset.saturating_add(size).min(slice.len());
        if end <= offset {
            return;
        }
        let bytes = &slice[offset..end];
        let (lock, cvar) = ring_cb;
        if let Ok(mut q) = lock.lock() {
            for &sample_bytes in bytes.as_chunks::<2>().0 {
                let sample = i16::from_le_bytes(sample_bytes);
                if q.len() >= MAX_RING_SAMPLES {
                    q.pop_front();
                }
                q.push_back(sample);
            }
            if q.len() >= FRAME_SAMPLES {
                cvar.notify_one();
            }
        }
    }

    fn handle_playback_process(
        stream: &pw::stream::Stream,
        latency_cb: &AtomicU64,
        ring_cb: &Mutex<VecDeque<i16>>,
    ) {
        if let Some(us) = stream_latency_us(stream) {
            latency_cb.store(us, Ordering::Relaxed);
        }
        let Some(mut buffer) = stream.dequeue_buffer() else {
            return;
        };
        let datas = buffer.datas_mut();
        let Some(data) = datas.first_mut() else {
            return;
        };
        let stride = 2usize;
        let Some(slice) = data.data() else {
            return;
        };
        let max_samples = slice.len() / stride;
        let n_samples = max_samples.min(FRAME_SAMPLES);
        if let Ok(mut q) = ring_cb.lock() {
            for i in 0..n_samples {
                let sample: i16 = q.pop_front().unwrap_or(0);
                let bytes = sample.to_le_bytes();
                let off = i * stride;
                slice[off] = bytes[0];
                slice[off + 1] = bytes[1];
            }
        } else {
            slice[..n_samples * stride].fill(0);
        }
        let chunk = data.chunk_mut();
        *chunk.offset_mut() = 0;
        *chunk.stride_mut() = i32::try_from(stride).unwrap_or(2);
        *chunk.size_mut() = u32::try_from(n_samples.saturating_mul(stride)).unwrap_or(0);
    }

    /// Native PipeWire audio capture stream (`16 kHz`, mono, `S16LE`, `20 ms` frames).
    pub struct PipeWireCapture {
        ring: Arc<(Mutex<VecDeque<i16>>, Condvar)>,
        closed: Arc<AtomicBool>,
        latency_us: Arc<AtomicU64>,
        quit_tx: Option<pw::channel::Sender<()>>,
        worker: Option<JoinHandle<()>>,
    }

    impl PipeWireCapture {
        pub fn open(capture_dev: Option<&str>) -> Result<Self> {
            ensure_pw_init();
            let ring = Arc::new((
                Mutex::new(VecDeque::with_capacity(FRAME_SAMPLES * 4)),
                Condvar::new(),
            ));
            let closed = Arc::new(AtomicBool::new(false));
            let latency_us = Arc::new(AtomicU64::new(0));
            let (quit_tx, quit_rx) = pw::channel::channel::<()>();
            let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<()>>(1);

            let ring_worker = Arc::clone(&ring);
            let ring_cb = Arc::clone(&ring);
            let closed_worker = Arc::clone(&closed);
            let latency_cb = Arc::clone(&latency_us);
            let target_dev = capture_dev.map(ToOwned::to_owned);
            let thread_guard = crate::teardown::track_thread();

            let worker = std::thread::Builder::new()
                .name("alolite-pw-cap".to_owned())
                .spawn(move || {
                    let _guard = thread_guard;
                    let init_res = (|| -> Result<()> {
                        let mainloop = pw::main_loop::MainLoopRc::new(None)
                            .map_err(|e| anyhow::anyhow!("PipeWire MainLoop init failed: {e}"))?;
                        let context = pw::context::ContextRc::new(&mainloop, None)
                            .map_err(|e| anyhow::anyhow!("PipeWire Context init failed: {e}"))?;
                        let core = context
                            .connect_rc(None)
                            .map_err(|e| anyhow::anyhow!("PipeWire daemon connect failed: {e}"))?;

                        let props = build_stream_props("Capture", target_dev.as_deref());

                        let stream = pw::stream::StreamBox::new(&core, "AloLite Capture", props)
                            .map_err(|e| anyhow::anyhow!("PipeWire capture stream failed: {e}"))?;

                        let _listener = stream
                            .add_local_listener_with_user_data(())
                            .process(move |stream, ()| {
                                handle_capture_process(stream, &latency_cb, &ring_cb);
                            })
                            .register()
                            .map_err(|e| {
                                anyhow::anyhow!("PipeWire capture listener failed: {e}")
                            })?;

                        let pod_bytes = build_pcm_format_pod()?;
                        let pod = Pod::from_bytes(&pod_bytes)
                            .ok_or_else(|| anyhow::anyhow!("invalid PipeWire format pod"))?;
                        stream
                            .connect(
                                Direction::Input,
                                None,
                                pw::stream::StreamFlags::AUTOCONNECT
                                    | pw::stream::StreamFlags::MAP_BUFFERS
                                    | pw::stream::StreamFlags::RT_PROCESS,
                                &mut [pod],
                            )
                            .map_err(|e| {
                                anyhow::anyhow!("PipeWire capture stream connect failed: {e}")
                            })?;

                        let ml_quit = mainloop.downgrade();
                        let _quit_attach = quit_rx.attach(mainloop.loop_(), move |()| {
                            if let Some(ml) = ml_quit.upgrade() {
                                ml.quit();
                            }
                        });

                        #[allow(
                            clippy::let_underscore_must_use,
                            reason = "caller may have timed out before ready signal"
                        )]
                        let _ = ready_tx.send(Ok(()));
                        mainloop.run();
                        Ok(())
                    })();

                    if let Err(err) = init_res {
                        #[allow(
                            clippy::let_underscore_must_use,
                            reason = "caller may have already timed out"
                        )]
                        let _ = ready_tx.send(Err(err));
                    }
                    closed_worker.store(true, Ordering::Release);
                    let (_, cvar) = &*ring_worker;
                    cvar.notify_all();
                })?;

            match ready_rx.recv_timeout(IO_WAIT_TIMEOUT) {
                Ok(Ok(())) => Ok(Self {
                    ring,
                    closed,
                    latency_us,
                    quit_tx: Some(quit_tx),
                    worker: Some(worker),
                }),
                Ok(Err(err)) => {
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "best-effort quit signal on init failure"
                    )]
                    let _ = quit_tx.send(());
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "best-effort join on init failure"
                    )]
                    let _ = worker.join();
                    Err(err)
                }
                Err(_) => {
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "best-effort quit signal on init timeout"
                    )]
                    let _ = quit_tx.send(());
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "best-effort join on init timeout"
                    )]
                    let _ = worker.join();
                    bail!("timed out initializing PipeWire capture stream")
                }
            }
        }

        pub fn read_frame(&mut self, pcm: &mut [i16]) -> Result<()> {
            if pcm.len() != FRAME_SAMPLES {
                bail!(
                    "expected {FRAME_SAMPLES} PCM samples for capture, got {}",
                    pcm.len()
                );
            }
            let (lock, cvar) = &*self.ring;
            let mut guard = lock
                .lock()
                .map_err(|_poisoned| anyhow::anyhow!("PipeWire capture ring poisoned"))?;
            let deadline = Instant::now() + IO_WAIT_TIMEOUT;
            while guard.len() < FRAME_SAMPLES {
                if self.closed.load(Ordering::Acquire) {
                    bail!("PipeWire capture stream closed");
                }
                let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                    bail!("timed out waiting for PipeWire capture frame");
                };
                let (next_guard, wait_res) = cvar
                    .wait_timeout(guard, remaining)
                    .map_err(|_poisoned| anyhow::anyhow!("PipeWire capture condvar poisoned"))?;
                guard = next_guard;
                if wait_res.timed_out() && guard.len() < FRAME_SAMPLES {
                    bail!("timed out waiting for PipeWire capture frame");
                }
            }
            for slot in pcm.iter_mut() {
                *slot = guard.pop_front().unwrap_or(0);
            }
            Ok(())
        }

        #[must_use]
        pub fn latency_us(&self) -> Option<u64> {
            let us = self.latency_us.load(Ordering::Relaxed);
            (us > 0).then_some(us)
        }
    }

    impl Drop for PipeWireCapture {
        fn drop(&mut self) {
            self.closed.store(true, Ordering::Release);
            if let Some(tx) = self.quit_tx.take() {
                #[allow(
                    clippy::let_underscore_must_use,
                    reason = "best-effort PipeWire mainloop shutdown"
                )]
                let _ = tx.send(());
            }
            let (_, cvar) = &*self.ring;
            cvar.notify_all();
            if let Some(jh) = self.worker.take() {
                #[allow(
                    clippy::let_underscore_must_use,
                    reason = "best-effort thread join during Drop"
                )]
                let _ = jh.join();
            }
        }
    }

    /// Native PipeWire audio playback stream (`16 kHz`, mono, `S16LE`, `20 ms` frames).
    pub struct PipeWirePlayback {
        ring: Arc<Mutex<VecDeque<i16>>>,
        closed: Arc<AtomicBool>,
        latency_us: Arc<AtomicU64>,
        quit_tx: Option<pw::channel::Sender<()>>,
        worker: Option<JoinHandle<()>>,
    }

    impl PipeWirePlayback {
        pub fn open(playback_dev: Option<&str>) -> Result<Self> {
            ensure_pw_init();
            let ring = Arc::new(Mutex::new(VecDeque::with_capacity(FRAME_SAMPLES * 6)));
            let closed = Arc::new(AtomicBool::new(false));
            let latency_us = Arc::new(AtomicU64::new(0));
            let (quit_tx, quit_rx) = pw::channel::channel::<()>();
            let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<()>>(1);

            let ring_cb = Arc::clone(&ring);
            let closed_worker = Arc::clone(&closed);
            let latency_cb = Arc::clone(&latency_us);
            let target_dev = playback_dev.map(ToOwned::to_owned);
            let thread_guard = crate::teardown::track_thread();

            let worker = std::thread::Builder::new()
                .name("alolite-pw-play".to_owned())
                .spawn(move || {
                    let _guard = thread_guard;
                    let init_res = (|| -> Result<()> {
                        let mainloop = pw::main_loop::MainLoopRc::new(None)
                            .map_err(|e| anyhow::anyhow!("PipeWire MainLoop init failed: {e}"))?;
                        let context = pw::context::ContextRc::new(&mainloop, None)
                            .map_err(|e| anyhow::anyhow!("PipeWire Context init failed: {e}"))?;
                        let core = context
                            .connect_rc(None)
                            .map_err(|e| anyhow::anyhow!("PipeWire daemon connect failed: {e}"))?;

                        let props = build_stream_props("Playback", target_dev.as_deref());

                        let stream = pw::stream::StreamBox::new(&core, "AloLite Playback", props)
                            .map_err(|e| {
                            anyhow::anyhow!("PipeWire playback stream failed: {e}")
                        })?;

                        let _listener = stream
                            .add_local_listener_with_user_data(())
                            .process(move |stream, ()| {
                                handle_playback_process(stream, &latency_cb, &ring_cb);
                            })
                            .register()
                            .map_err(|e| {
                                anyhow::anyhow!("PipeWire playback listener failed: {e}")
                            })?;

                        let pod_bytes = build_pcm_format_pod()?;
                        let pod = Pod::from_bytes(&pod_bytes)
                            .ok_or_else(|| anyhow::anyhow!("invalid PipeWire format pod"))?;
                        stream
                            .connect(
                                Direction::Output,
                                None,
                                pw::stream::StreamFlags::AUTOCONNECT
                                    | pw::stream::StreamFlags::MAP_BUFFERS
                                    | pw::stream::StreamFlags::RT_PROCESS,
                                &mut [pod],
                            )
                            .map_err(|e| {
                                anyhow::anyhow!("PipeWire playback stream connect failed: {e}")
                            })?;

                        let ml_quit = mainloop.downgrade();
                        let _quit_attach = quit_rx.attach(mainloop.loop_(), move |()| {
                            if let Some(ml) = ml_quit.upgrade() {
                                ml.quit();
                            }
                        });

                        #[allow(
                            clippy::let_underscore_must_use,
                            reason = "caller may have timed out before ready signal"
                        )]
                        let _ = ready_tx.send(Ok(()));
                        mainloop.run();
                        Ok(())
                    })();

                    if let Err(err) = init_res {
                        #[allow(
                            clippy::let_underscore_must_use,
                            reason = "caller may have already timed out"
                        )]
                        let _ = ready_tx.send(Err(err));
                    }
                    closed_worker.store(true, Ordering::Release);
                })?;

            match ready_rx.recv_timeout(IO_WAIT_TIMEOUT) {
                Ok(Ok(())) => Ok(Self {
                    ring,
                    closed,
                    latency_us,
                    quit_tx: Some(quit_tx),
                    worker: Some(worker),
                }),
                Ok(Err(err)) => {
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "best-effort quit signal on init failure"
                    )]
                    let _ = quit_tx.send(());
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "best-effort join on init failure"
                    )]
                    let _ = worker.join();
                    Err(err)
                }
                Err(_) => {
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "best-effort quit signal on init timeout"
                    )]
                    let _ = quit_tx.send(());
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "best-effort join on init timeout"
                    )]
                    let _ = worker.join();
                    bail!("timed out initializing PipeWire playback stream")
                }
            }
        }

        pub fn write_frame(&mut self, pcm: &[i16]) -> Result<()> {
            if pcm.len() != FRAME_SAMPLES {
                bail!(
                    "expected {FRAME_SAMPLES} PCM samples for playback, got {}",
                    pcm.len()
                );
            }
            if self.closed.load(Ordering::Acquire) {
                bail!("PipeWire playback stream closed");
            }
            let mut guard = self
                .ring
                .lock()
                .map_err(|_poisoned| anyhow::anyhow!("PipeWire playback ring poisoned"))?;
            for &sample in pcm {
                if guard.len() >= MAX_RING_SAMPLES {
                    guard.pop_front();
                }
                guard.push_back(sample);
            }
            Ok(())
        }

        #[must_use]
        pub fn latency_us(&self) -> Option<u64> {
            let us = self.latency_us.load(Ordering::Relaxed);
            (us > 0).then_some(us)
        }
    }

    impl Drop for PipeWirePlayback {
        fn drop(&mut self) {
            self.closed.store(true, Ordering::Release);
            if let Some(tx) = self.quit_tx.take() {
                #[allow(
                    clippy::let_underscore_must_use,
                    reason = "best-effort PipeWire mainloop shutdown"
                )]
                let _ = tx.send(());
            }
            if let Some(jh) = self.worker.take() {
                #[allow(
                    clippy::let_underscore_must_use,
                    reason = "best-effort thread join during Drop"
                )]
                let _ = jh.join();
            }
        }
    }

    /// Full-duplex native PipeWire audio backend implementing [`AudioBackend`].
    pub struct PipeWireAudioBackend {
        playback: PipeWirePlayback,
        capture: PipeWireCapture,
    }

    impl PipeWireAudioBackend {
        pub fn open() -> Result<Self> {
            Self::open_with_devices(None, None)
        }

        pub fn open_with_devices(
            playback_dev: Option<&str>,
            capture_dev: Option<&str>,
        ) -> Result<Self> {
            let playback = PipeWirePlayback::open(playback_dev)?;
            let capture = PipeWireCapture::open(capture_dev)?;
            Ok(Self { playback, capture })
        }
    }

    impl AudioBackend for PipeWireAudioBackend {
        fn name(&self) -> &'static str {
            "pipewire"
        }

        fn read_frame(&mut self, pcm: &mut [i16]) -> Result<()> {
            self.capture.read_frame(pcm)
        }

        fn write_frame(&mut self, pcm: &[i16]) -> Result<()> {
            self.playback.write_frame(pcm)
        }

        fn total_latency_ms(&self) -> Option<i32> {
            let pb_us = self.playback.latency_us()?;
            let cap_us = self.capture.latency_us()?;
            let total_ms = (pb_us.saturating_add(cap_us) / 1000).min(500);
            i32::try_from(total_ms).ok()
        }
    }
}

#[cfg(all(alolite_call_native, target_os = "linux"))]
pub use native::{PipeWireAudioBackend, PipeWireCapture, PipeWirePlayback};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_audio_backend_preference_values() {
        assert_eq!(
            parse_audio_backend_preference("pipewire"),
            AudioBackendPreference::PipeWire
        );
        assert_eq!(
            parse_audio_backend_preference("PW"),
            AudioBackendPreference::PipeWire
        );
        assert_eq!(
            parse_audio_backend_preference("pulse"),
            AudioBackendPreference::Pulse
        );
        assert_eq!(
            parse_audio_backend_preference("pulseaudio"),
            AudioBackendPreference::Pulse
        );
        assert_eq!(
            parse_audio_backend_preference("auto"),
            AudioBackendPreference::Auto
        );
        assert_eq!(
            parse_audio_backend_preference(""),
            AudioBackendPreference::Auto
        );
    }

    #[test]
    fn resolves_pipewire_socket_path_from_runtime_dir_and_remote() {
        let rt = Path::new("/run/user/1000");
        assert_eq!(
            resolve_pipewire_socket_path(Some(rt), None),
            Some(PathBuf::from("/run/user/1000/pipewire-0"))
        );
        assert_eq!(
            resolve_pipewire_socket_path(Some(rt), Some("pipewire-1")),
            Some(PathBuf::from("/run/user/1000/pipewire-1"))
        );
        assert_eq!(
            resolve_pipewire_socket_path(Some(rt), Some("/tmp/custom-pw")),
            Some(PathBuf::from("/tmp/custom-pw"))
        );
        assert_eq!(resolve_pipewire_socket_path(None, None), None);
    }
}
