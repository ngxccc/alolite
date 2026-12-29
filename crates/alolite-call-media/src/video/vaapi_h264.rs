//! Linux VAAPI H.264 hardware encoder and decoder with software fallback (Refs #460).
//!
//! Uses [`super::vaapi_probe::probe_linux_vaapi`] to verify DRM render-node, `libva.so.2`,
//! and `*_drv_video.so` availability before spawning a piped `ffmpeg` VAAPI worker. Any
//! missing prerequisite, runtime failure, or `ALOLITE_DISABLE_VAAPI=1` override returns an
//! error so callers cleanly fall back to software H.264 (`OpenH264`).
#![cfg(target_os = "linux")]

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use anyhow::{bail, Result};

use super::h264::{nal_units, sps_size};
use super::types::{EncodedVideoFrame, I420Frame, VideoDecoderBackend, VideoEncoderBackend};
use super::vaapi_probe::{probe_linux_vaapi, VideoAccelBackend};

const VAAPI_RECV_TIMEOUT: Duration = Duration::from_millis(15);

fn parse_disable_flag(raw: &str) -> bool {
    matches!(
        raw.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

/// Returns `true` when `ALOLITE_DISABLE_VAAPI` explicitly disables Linux VAAPI acceleration.
#[must_use]
pub fn is_vaapi_disabled_by_env() -> bool {
    std::env::var("ALOLITE_DISABLE_VAAPI")
        .map(|v| parse_disable_flag(&v))
        .unwrap_or(false)
}

fn has_ffmpeg_binary() -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path_var).any(|dir| dir.join("ffmpeg").is_file())
}

/// Returns `true` when Linux VAAPI hardware acceleration and `ffmpeg` are available.
#[must_use]
pub fn is_vaapi_h264_available() -> bool {
    if is_vaapi_disabled_by_env() {
        return false;
    }
    probe_linux_vaapi().backend == VideoAccelBackend::Vaapi && has_ffmpeg_binary()
}

#[inline]
fn pack_dims(width: u32, height: u32) -> u64 {
    (u64::from(width) << 32) | u64::from(height)
}

#[inline]
fn unpack_dims(packed: u64) -> (u32, u32) {
    let width = u32::try_from(packed >> 32).unwrap_or(0);
    let height = u32::try_from(packed & 0xffff_ffff).unwrap_or(0);
    (width, height)
}

/// Builds a 1-frame `ffmpeg` probe command verifying `h264_vaapi` encode works on `render_node`.
#[must_use]
pub fn build_vaapi_encoder_probe_args(render_node: &Path) -> Vec<String> {
    let node = render_node.to_string_lossy().into_owned();
    vec![
        "-hide_banner".to_owned(),
        "-loglevel".to_owned(),
        "error".to_owned(),
        "-f".to_owned(),
        "lavfi".to_owned(),
        "-i".to_owned(),
        "color=c=black:s=64x64:d=0.05".to_owned(),
        "-r".to_owned(),
        "30".to_owned(),
        "-vaapi_device".to_owned(),
        node,
        "-vf".to_owned(),
        "format=nv12,hwupload".to_owned(),
        "-c:v".to_owned(),
        "h264_vaapi".to_owned(),
        "-frames:v".to_owned(),
        "1".to_owned(),
        "-f".to_owned(),
        "null".to_owned(),
        "-".to_owned(),
    ]
}

/// Builds a 1-frame `ffmpeg` probe command verifying VAAPI device initialization on `render_node`.
#[must_use]
pub fn build_vaapi_decoder_probe_args(render_node: &Path) -> Vec<String> {
    let node = render_node.to_string_lossy().into_owned();
    vec![
        "-hide_banner".to_owned(),
        "-loglevel".to_owned(),
        "error".to_owned(),
        "-init_hw_device".to_owned(),
        format!("vaapi=va:{node}"),
        "-f".to_owned(),
        "lavfi".to_owned(),
        "-i".to_owned(),
        "nullsrc=s=64x64:d=0.04".to_owned(),
        "-frames:v".to_owned(),
        "1".to_owned(),
        "-f".to_owned(),
        "null".to_owned(),
        "-".to_owned(),
    ]
}

fn verify_ffmpeg_probe(args: &[String], label: &str) -> Result<()> {
    let output = Command::new("ffmpeg")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr.trim();
        if detail.is_empty() {
            bail!("{label} failed with status {}", output.status);
        }
        bail!("{label} failed: {detail}");
    }
    Ok(())
}

/// Builds `ffmpeg` CLI arguments for raw I420 -> H.264 VAAPI Annex-B encoding.
#[must_use]
pub fn build_vaapi_encoder_args(
    render_node: &Path,
    width: u32,
    height: u32,
    bitrate_bps: u32,
    fps: u32,
) -> Vec<String> {
    let size = format!("{width}x{height}");
    let fps_str = fps.max(1).to_string();
    let bitrate_str = bitrate_bps.max(64_000).to_string();
    let node = render_node.to_string_lossy().into_owned();
    vec![
        "-hide_banner".to_owned(),
        "-loglevel".to_owned(),
        "error".to_owned(),
        "-f".to_owned(),
        "rawvideo".to_owned(),
        "-pix_fmt".to_owned(),
        "yuv420p".to_owned(),
        "-s".to_owned(),
        size,
        "-r".to_owned(),
        fps_str.clone(),
        "-i".to_owned(),
        "pipe:0".to_owned(),
        "-vaapi_device".to_owned(),
        node,
        "-vf".to_owned(),
        "format=nv12,hwupload".to_owned(),
        "-c:v".to_owned(),
        "h264_vaapi".to_owned(),
        "-b:v".to_owned(),
        bitrate_str,
        "-g".to_owned(),
        fps_str,
        "-bf".to_owned(),
        "0".to_owned(),
        "-f".to_owned(),
        "h264".to_owned(),
        "pipe:1".to_owned(),
    ]
}

/// Builds `ffmpeg` CLI arguments for H.264 Annex-B -> raw I420 VAAPI decoding.
#[must_use]
pub fn build_vaapi_decoder_args(render_node: &Path) -> Vec<String> {
    let node = render_node.to_string_lossy().into_owned();
    vec![
        "-hide_banner".to_owned(),
        "-loglevel".to_owned(),
        "error".to_owned(),
        "-hwaccel".to_owned(),
        "vaapi".to_owned(),
        "-hwaccel_device".to_owned(),
        node,
        "-f".to_owned(),
        "h264".to_owned(),
        "-i".to_owned(),
        "pipe:0".to_owned(),
        "-f".to_owned(),
        "rawvideo".to_owned(),
        "-pix_fmt".to_owned(),
        "yuv420p".to_owned(),
        "pipe:1".to_owned(),
    ]
}

fn find_start_code(data: &[u8], from: usize) -> Option<(usize, usize)> {
    let mut i = from;
    while i + 3 < data.len() {
        if data[i] == 0 && data[i + 1] == 0 {
            if data[i + 2] == 1 {
                return Some((i, 3));
            }
            if data[i + 2] == 0 && data[i + 3] == 1 {
                return Some((i, 4));
            }
        }
        i += 1;
    }
    None
}

fn is_annex_b_keyframe(annex_b: &[u8]) -> bool {
    nal_units(annex_b)
        .into_iter()
        .any(|nal| matches!(nal.first().map(|b| b & 0x1f), Some(5 | 7)))
}

/// Splits completed H.264 Access Units from a growing Annex-B byte buffer.
///
/// An Access Unit boundary is detected when a new SPS (7), AUD (9), or slice NAL (1/5)
/// appears after a slice NAL has already been seen in the current unit.
fn split_annex_b_access_units(buf: &mut Vec<u8>) -> Vec<Vec<u8>> {
    let mut positions: Vec<(usize, u8)> = Vec::new();
    let mut cursor = 0;
    while let Some((pos, sc_len)) = find_start_code(buf, cursor) {
        let nal_idx = pos + sc_len;
        if let Some(&hdr) = buf.get(nal_idx) {
            positions.push((pos, hdr & 0x1f));
        }
        cursor = nal_idx.saturating_add(1);
    }

    if positions.len() < 2 {
        return Vec::new();
    }

    let mut units = Vec::new();
    let mut unit_start = positions[0].0;
    let mut seen_vcl = matches!(positions[0].1, 1 | 5);
    let mut consumed_until = 0usize;

    for &(pos, nal_type) in &positions[1..] {
        let starts_new_au = seen_vcl && matches!(nal_type, 1 | 5 | 7 | 9);
        if starts_new_au && pos > unit_start {
            units.push(buf[unit_start..pos].to_vec());
            unit_start = pos;
            consumed_until = pos;
            seen_vcl = matches!(nal_type, 1 | 5);
        } else if matches!(nal_type, 1 | 5) {
            seen_vcl = true;
        }
    }

    if consumed_until > 0 {
        buf.drain(..consumed_until);
    }
    units
}

fn cleanup_child(child_shared: &Arc<Mutex<Option<Child>>>) {
    let child_opt = child_shared.lock().ok().and_then(|mut guard| guard.take());
    if let Some(mut child) = child_opt {
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort child process termination during VAAPI teardown"
        )]
        let _ = child.kill();
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort child process reap during VAAPI teardown"
        )]
        let _ = child.wait();
    }
}

pub struct VaapiH264Encoder {
    width: u32,
    height: u32,
    stdin: Option<ChildStdin>,
    rx: Receiver<EncodedVideoFrame>,
    stop_flag: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
    reader_thread: Option<JoinHandle<()>>,
}

impl VaapiH264Encoder {
    pub fn new(width: u32, height: u32, bitrate_bps: u32, fps: u32) -> Result<Self> {
        if width == 0
            || height == 0
            || !width.is_multiple_of(2)
            || !height.is_multiple_of(2)
            || fps == 0
        {
            bail!("invalid VAAPI encoder dimensions {width}x{height}@{fps}");
        }
        if is_vaapi_disabled_by_env() {
            bail!("Linux VAAPI disabled via ALOLITE_DISABLE_VAAPI");
        }
        let probe = probe_linux_vaapi();
        if probe.backend != VideoAccelBackend::Vaapi {
            bail!("Linux VAAPI unavailable: {}", probe.reason);
        }
        let Some(render_node) = probe.render_node else {
            bail!("Linux VAAPI probe returned no DRM render node");
        };
        if !has_ffmpeg_binary() {
            bail!("ffmpeg binary not found in PATH for Linux VAAPI encoder");
        }
        verify_ffmpeg_probe(
            &build_vaapi_encoder_probe_args(&render_node),
            "ffmpeg h264_vaapi encoder probe",
        )?;

        let args = build_vaapi_encoder_args(&render_node, width, height, bitrate_bps, fps);
        let mut child = Command::new("ffmpeg")
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;

        let Some(stdin) = child.stdin.take() else {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort child cleanup when stdin pipe is missing"
            )]
            let _ = child.kill();
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort child wait when stdin pipe is missing"
            )]
            let _ = child.wait();
            bail!("ffmpeg VAAPI encoder stdin pipe missing");
        };
        let Some(mut stdout) = child.stdout.take() else {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort child cleanup when stdout pipe is missing"
            )]
            let _ = child.kill();
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort child wait when stdout pipe is missing"
            )]
            let _ = child.wait();
            bail!("ffmpeg VAAPI encoder stdout pipe missing");
        };

        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_flag);
        let child_shared = Arc::new(Mutex::new(Some(child)));
        let (tx, rx) = mpsc::sync_channel::<EncodedVideoFrame>(4);

        let thread_guard = crate::teardown::track_thread();
        let reader_thread = std::thread::Builder::new()
            .name("alolite-vaapi-enc".to_owned())
            .spawn(move || {
                let _guard = thread_guard;
                let mut accum: Vec<u8> = Vec::with_capacity(64 * 1024);
                let mut chunk = [0u8; 16 * 1024];
                while !stop_clone.load(Ordering::Acquire) {
                    let Ok(n) = stdout.read(&mut chunk) else {
                        break;
                    };
                    if n == 0 {
                        break;
                    }
                    accum.extend_from_slice(&chunk[..n]);
                    for au in split_annex_b_access_units(&mut accum) {
                        let frame = EncodedVideoFrame {
                            is_keyframe: is_annex_b_keyframe(&au),
                            annex_b: au,
                        };
                        #[allow(
                            clippy::let_underscore_must_use,
                            reason = "real-time encoder drops oldest output on backpressure"
                        )]
                        let _ = tx.try_send(frame);
                    }
                }
            })?;

        Ok(Self {
            width,
            height,
            stdin: Some(stdin),
            rx,
            stop_flag,
            child: child_shared,
            reader_thread: Some(reader_thread),
        })
    }
}

impl Drop for VaapiH264Encoder {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        drop(self.stdin.take());
        cleanup_child(&self.child);
        if let Some(jh) = self.reader_thread.take() {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort thread join during Drop"
            )]
            let _ = jh.join();
        }
    }
}

impl VideoEncoderBackend for VaapiH264Encoder {
    fn encode_i420(&mut self, frame: &I420Frame) -> Result<Option<EncodedVideoFrame>> {
        if frame.width != self.width || frame.height != self.height {
            bail!(
                "VAAPI encoder expected {}x{}, got {}x{}",
                self.width,
                self.height,
                frame.width,
                frame.height
            );
        }
        let expected = I420Frame::expected_len(self.width, self.height);
        if frame.data.len() < expected {
            bail!(
                "VAAPI encoder input too short: {} < {}",
                frame.data.len(),
                expected
            );
        }
        let Some(stdin) = self.stdin.as_mut() else {
            bail!("VAAPI encoder stdin closed");
        };
        stdin.write_all(&frame.data[..expected])?;
        stdin.flush()?;

        let mut latest = match self.rx.recv_timeout(VAAPI_RECV_TIMEOUT) {
            Ok(encoded) => Some(encoded),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => bail!("VAAPI encoder worker exited"),
        };
        while let Ok(newer) = self.rx.try_recv() {
            latest = Some(newer);
        }
        Ok(latest)
    }

    fn force_keyframe(&mut self) {
        // Periodic GOP (`-g fps`) emits keyframes every second in the piped VAAPI stream.
    }

    fn backend_name(&self) -> &'static str {
        "vaapi-h264"
    }
}

pub struct VaapiH264Decoder {
    stdin: Option<ChildStdin>,
    rx: Receiver<I420Frame>,
    dims: Arc<AtomicU64>,
    stop_flag: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
    reader_thread: Option<JoinHandle<()>>,
}

impl VaapiH264Decoder {
    pub fn new() -> Result<Self> {
        if is_vaapi_disabled_by_env() {
            bail!("Linux VAAPI disabled via ALOLITE_DISABLE_VAAPI");
        }
        let probe = probe_linux_vaapi();
        if probe.backend != VideoAccelBackend::Vaapi {
            bail!("Linux VAAPI unavailable: {}", probe.reason);
        }
        let Some(render_node) = probe.render_node else {
            bail!("Linux VAAPI probe returned no DRM render node");
        };
        if !has_ffmpeg_binary() {
            bail!("ffmpeg binary not found in PATH for Linux VAAPI decoder");
        }
        verify_ffmpeg_probe(
            &build_vaapi_decoder_probe_args(&render_node),
            "ffmpeg vaapi decoder probe",
        )?;

        let args = build_vaapi_decoder_args(&render_node);
        let mut child = Command::new("ffmpeg")
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;

        let Some(stdin) = child.stdin.take() else {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort child cleanup when stdin pipe is missing"
            )]
            let _ = child.kill();
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort child wait when stdin pipe is missing"
            )]
            let _ = child.wait();
            bail!("ffmpeg VAAPI decoder stdin pipe missing");
        };
        let Some(mut stdout) = child.stdout.take() else {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort child cleanup when stdout pipe is missing"
            )]
            let _ = child.kill();
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort child wait when stdout pipe is missing"
            )]
            let _ = child.wait();
            bail!("ffmpeg VAAPI decoder stdout pipe missing");
        };

        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_flag);
        let dims = Arc::new(AtomicU64::new(0));
        let dims_clone = Arc::clone(&dims);
        let child_shared = Arc::new(Mutex::new(Some(child)));
        let (tx, rx) = mpsc::sync_channel::<I420Frame>(4);

        let thread_guard = crate::teardown::track_thread();
        let reader_thread = std::thread::Builder::new()
            .name("alolite-vaapi-dec".to_owned())
            .spawn(move || {
                let _guard = thread_guard;
                let mut frame_index: u64 = 0;
                while !stop_clone.load(Ordering::Acquire) {
                    let (w, h) = unpack_dims(dims_clone.load(Ordering::Acquire));
                    if w == 0 || h == 0 {
                        std::thread::sleep(Duration::from_millis(2));
                        continue;
                    }
                    let frame_len = I420Frame::expected_len(w, h);
                    let mut buf = vec![0u8; frame_len];
                    if stdout.read_exact(&mut buf).is_err() {
                        break;
                    }
                    let frame = I420Frame {
                        width: w,
                        height: h,
                        data: buf,
                        timestamp_ms: frame_index.saturating_mul(33),
                    };
                    frame_index = frame_index.saturating_add(1);
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "real-time decoder drops stale frame on backpressure"
                    )]
                    let _ = tx.try_send(frame);
                }
            })?;

        Ok(Self {
            stdin: Some(stdin),
            rx,
            dims,
            stop_flag,
            child: child_shared,
            reader_thread: Some(reader_thread),
        })
    }
}

impl Drop for VaapiH264Decoder {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        drop(self.stdin.take());
        cleanup_child(&self.child);
        if let Some(jh) = self.reader_thread.take() {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort thread join during Drop"
            )]
            let _ = jh.join();
        }
    }
}

impl VideoDecoderBackend for VaapiH264Decoder {
    fn decode_annex_b(&mut self, annex_b: &[u8]) -> Result<Option<I420Frame>> {
        if annex_b.is_empty() {
            return Ok(None);
        }
        if let Some((w, h)) = nal_units(annex_b).into_iter().find_map(sps_size) {
            if w > 0 && h > 0 && w.is_multiple_of(2) && h.is_multiple_of(2) {
                self.dims.store(pack_dims(w, h), Ordering::Release);
            }
        }
        let Some(stdin) = self.stdin.as_mut() else {
            bail!("VAAPI decoder stdin closed");
        };
        stdin.write_all(annex_b)?;
        stdin.flush()?;

        let mut latest = match self.rx.recv_timeout(VAAPI_RECV_TIMEOUT) {
            Ok(decoded) => Some(decoded),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => bail!("VAAPI decoder worker exited"),
        };
        while let Ok(newer) = self.rx.try_recv() {
            latest = Some(newer);
        }
        Ok(latest)
    }

    fn backend_name(&self) -> &'static str {
        "vaapi-h264"
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn encoder_and_decoder_args_include_vaapi_device_and_codec() {
        let node = PathBuf::from("/dev/dri/renderD128");
        let enc_args = build_vaapi_encoder_args(&node, 1280, 720, 1_500_000, 30);
        assert!(enc_args.contains(&"-vaapi_device".to_owned()));
        assert!(enc_args.contains(&"/dev/dri/renderD128".to_owned()));
        assert!(enc_args.contains(&"h264_vaapi".to_owned()));
        assert!(enc_args.contains(&"1280x720".to_owned()));

        let dec_args = build_vaapi_decoder_args(&node);
        assert!(dec_args.contains(&"-hwaccel".to_owned()));
        assert!(dec_args.contains(&"vaapi".to_owned()));
        assert!(dec_args.contains(&"/dev/dri/renderD128".to_owned()));
    }

    #[test]
    fn splits_annex_b_stream_into_access_units_and_detects_keyframes() {
        let mut buf = Vec::new();
        // AU 1: SPS (7) + PPS (8) + IDR (5)
        buf.extend_from_slice(&[0, 0, 0, 1, 0x67, 0x42, 0x00, 0x1e]);
        buf.extend_from_slice(&[0, 0, 0, 1, 0x68, 0xce, 0x3c, 0x80]);
        buf.extend_from_slice(&[0, 0, 0, 1, 0x65, 0x88, 0x84]);
        // AU 2: non-IDR slice (1)
        buf.extend_from_slice(&[0, 0, 0, 1, 0x41, 0x9a, 0x01]);
        // AU 3: next non-IDR slice (1)
        buf.extend_from_slice(&[0, 0, 0, 1, 0x41, 0x9a, 0x02]);

        let units = split_annex_b_access_units(&mut buf);
        assert_eq!(units.len(), 2);
        assert!(is_annex_b_keyframe(&units[0]));
        assert!(!is_annex_b_keyframe(&units[1]));
        // AU 3 remains buffered until the next boundary arrives.
        assert_eq!(buf, vec![0, 0, 0, 1, 0x41, 0x9a, 0x02]);
    }

    #[test]
    fn disabled_flag_parses_truthy_values() {
        assert!(parse_disable_flag("1"));
        assert!(parse_disable_flag("true"));
        assert!(parse_disable_flag("YES"));
        assert!(!parse_disable_flag("0"));
        assert!(!parse_disable_flag("false"));
        assert!(!parse_disable_flag(""));
    }

    #[test]
    fn packed_dims_roundtrip_without_tearing() {
        assert_eq!(unpack_dims(pack_dims(1920, 1080)), (1920, 1080));
        assert_eq!(unpack_dims(pack_dims(640, 360)), (640, 360));
        assert_eq!(unpack_dims(pack_dims(0, 0)), (0, 0));
    }

    #[test]
    fn probe_args_target_expected_render_node_and_null_sink() {
        let node = PathBuf::from("/dev/dri/renderD128");
        let enc_probe = build_vaapi_encoder_probe_args(&node);
        assert!(enc_probe.contains(&"h264_vaapi".to_owned()));
        assert!(enc_probe.contains(&"/dev/dri/renderD128".to_owned()));
        assert!(enc_probe.contains(&"null".to_owned()));

        let dec_probe = build_vaapi_decoder_probe_args(&node);
        assert!(dec_probe.contains(&"vaapi=va:/dev/dri/renderD128".to_owned()));
        assert!(dec_probe.contains(&"null".to_owned()));
    }
}
