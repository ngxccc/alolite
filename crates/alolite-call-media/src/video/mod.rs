//! Clean-room ZRTC H.264/RTP video pipeline, OpenH264 codec FFI, and camera capture.
use std::collections::{BTreeMap, HashMap};

use anyhow::{bail, Result};

pub mod constants;
pub mod hub;
pub mod mf_camera;
pub mod mf_h264;
pub mod pacer;
pub mod types;

use self::constants::START_CODE;
pub use constants::*;
pub use hub::{VideoFrameHub, VideoFrameSubscription, VideoHubStats};
#[cfg(target_os = "windows")]
pub use mf_camera::{list_mf_camera_devices, MfCameraBackend};
#[cfg(target_os = "windows")]
pub use mf_h264::{MfH264Decoder, MfH264Encoder};
pub use pacer::RtpPacer;
pub use types::*;

#[must_use]
pub fn is_video_fragment(payload: &[u8]) -> bool {
    payload.len() >= 2 && payload[0] == 0x1c && (payload[1] & 0x3f) == 0
}

#[must_use]
pub fn packetize_h264_frame(annex_b: &[u8], max_chunk: usize) -> Vec<Vec<u8>> {
    if annex_b.is_empty() {
        return Vec::new();
    }
    let chunk = max_chunk.max(1);
    if annex_b.len() <= chunk {
        return vec![annex_b.to_vec()];
    }
    let mut out = Vec::with_capacity(annex_b.len().div_ceil(chunk));
    let mut off = 0;
    while off < annex_b.len() {
        let end = (off + chunk).min(annex_b.len());
        let flag = if off == 0 {
            0x80
        } else if end == annex_b.len() {
            0x40
        } else {
            0x00
        };
        let mut pkt = Vec::with_capacity(2 + (end - off));
        pkt.push(0x1c);
        pkt.push(flag);
        pkt.extend_from_slice(&annex_b[off..end]);
        out.push(pkt);
        off = end;
    }
    out
}

#[must_use]
pub fn nal_units(annex_b: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 2 < annex_b.len() {
        if annex_b[i] == 0 && annex_b[i + 1] == 0 && annex_b[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut units = Vec::with_capacity(starts.len());
    for (idx, &st) in starts.iter().enumerate() {
        let mut end = if idx + 1 < starts.len() {
            starts[idx + 1] - 3
        } else {
            annex_b.len()
        };
        if idx + 1 < starts.len() && end > st && annex_b[end - 1] == 0 {
            end -= 1;
        }
        if end > st {
            units.push(&annex_b[st..end]);
        }
    }
    units
}

#[must_use]
pub fn avc_codec_string(annex_b: &[u8]) -> Option<String> {
    let mut i = 0;
    while i + 6 < annex_b.len() {
        if annex_b[i] == 0
            && annex_b[i + 1] == 0
            && annex_b[i + 2] == 1
            && (annex_b[i + 3] & 0x1f) == 7
        {
            return Some(format!(
                "avc1.{:02x}{:02x}{:02x}",
                annex_b[i + 4],
                annex_b[i + 5],
                annex_b[i + 6]
            ));
        }
        i += 1;
    }
    None
}

struct BitReader<'a> {
    bytes: &'a [u8],
    bit_pos: usize,
}

impl<'a> BitReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, bit_pos: 0 }
    }

    fn read_bit(&mut self) -> Option<u32> {
        let byte_idx = self.bit_pos >> 3;
        let byte = *self.bytes.get(byte_idx)?;
        let shift = 7 - (self.bit_pos & 7);
        self.bit_pos += 1;
        Some(u32::from((byte >> shift) & 1))
    }

    fn read_bits(&mut self, n: usize) -> Option<u32> {
        let mut val = 0u32;
        for _ in 0..n {
            val = (val << 1) | self.read_bit()?;
        }
        Some(val)
    }

    fn read_ue(&mut self) -> Option<u32> {
        let mut zeros = 0usize;
        while self.read_bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        let suffix = if zeros > 0 { self.read_bits(zeros)? } else { 0 };
        Some(((1u32 << zeros) - 1).saturating_add(suffix))
    }

    fn read_se(&mut self) -> Option<i32> {
        let k = self.read_ue()?;
        let val = i64::from(k);
        let signed = if k & 1 == 1 {
            (val + 1) / 2
        } else {
            -(val / 2)
        };
        i32::try_from(signed).ok()
    }
}

/// Parses coded picture dimensions `(width, height)` from an H.264 SPS (NAL 7) or subset SPS (NAL 15).
#[must_use]
pub fn sps_size(nal: &[u8]) -> Option<(u32, u32)> {
    if nal.len() < 4 || !matches!(nal[0] & 0x1f, 7 | 15) {
        return None;
    }
    let mut rbsp = Vec::with_capacity(nal.len());
    for i in 1..nal.len() {
        if i >= 3 && nal[i] == 3 && nal[i - 1] == 0 && nal[i - 2] == 0 {
            continue;
        }
        rbsp.push(nal[i]);
    }
    let mut r = BitReader::new(&rbsp);
    let profile_idc = r.read_bits(8)?;
    let _constraints_and_level = r.read_bits(16)?;
    let _seq_param_set_id = r.read_ue()?;

    let mut chroma_format_idc = 1u32;
    if matches!(
        profile_idc,
        100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135
    ) {
        chroma_format_idc = r.read_ue()?;
        if chroma_format_idc > 3 {
            return None;
        }
        if chroma_format_idc == 3 {
            let _ = r.read_bit()?;
        }
        let _ = r.read_ue()?;
        let _ = r.read_ue()?;
        let _ = r.read_bit()?;
        if r.read_bit()? == 1 {
            let list_count = if chroma_format_idc == 3 { 12 } else { 8 };
            for i in 0..list_count {
                if r.read_bit()? == 0 {
                    continue;
                }
                let size = if i < 6 { 16 } else { 64 };
                let mut last = 8i32;
                let mut next = 8i32;
                for _ in 0..size {
                    if next != 0 {
                        let delta = r.read_se()?;
                        next = (last + delta).rem_euclid(256);
                    }
                    if next != 0 {
                        last = next;
                    }
                }
            }
        }
    }

    let _log2_max_frame_num = r.read_ue()?;
    let pic_order_cnt_type = r.read_ue()?;
    if pic_order_cnt_type == 0 {
        let _ = r.read_ue()?;
    } else if pic_order_cnt_type == 1 {
        let _ = r.read_bit()?;
        let _ = r.read_se()?;
        let _ = r.read_se()?;
        let num_ref = r.read_ue()?;
        if num_ref > 255 {
            return None;
        }
        for _ in 0..num_ref {
            let _ = r.read_se()?;
        }
    }
    let _max_num_ref_frames = r.read_ue()?;
    let _gaps_in_frame_num = r.read_bit()?;
    let pic_width_in_mbs = r.read_ue()?.saturating_add(1);
    let pic_height_in_map_units = r.read_ue()?.saturating_add(1);
    let frame_mbs_only = r.read_bit()?;
    if frame_mbs_only == 0 {
        let _mb_adaptive = r.read_bit()?;
    }
    let _direct_8x8 = r.read_bit()?;

    let (mut crop_l, mut crop_r, mut crop_t, mut crop_b) = (0u32, 0u32, 0u32, 0u32);
    if r.read_bit()? == 1 {
        crop_l = r.read_ue()?;
        crop_r = r.read_ue()?;
        crop_t = r.read_ue()?;
        crop_b = r.read_ue()?;
    }
    let cx: u32 = if chroma_format_idc == 0 { 1 } else { 2 };
    let cy = (if chroma_format_idc == 1 { 2 } else { 1 }) * (2 - frame_mbs_only);
    let width = pic_width_in_mbs
        .saturating_mul(16)
        .checked_sub(cx.saturating_mul(crop_l.saturating_add(crop_r)))?;
    let height = (2 - frame_mbs_only)
        .saturating_mul(pic_height_in_map_units)
        .saturating_mul(16)
        .checked_sub(cy.saturating_mul(crop_t.saturating_add(crop_b)))?;
    Some((width, height))
}

const MAX_PARTS_PER_FRAME: usize = 256;
const MAX_FRAME_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug)]
struct PendingFrame {
    parts: BTreeMap<u64, Vec<u8>>,
    total_bytes: usize,
    key: bool,
    end: Option<u64>,
    order_seq: u64,
}

#[derive(Debug)]
struct ReadyFrame {
    key: bool,
    data: Vec<u8>,
    ts: u32,
    last: u64,
    since_ms: u64,
}

#[derive(Debug)]
pub struct VideoAssembler {
    group: bool,
    pending: HashMap<u32, PendingFrame>,
    next_order_seq: u64,
    ready: BTreeMap<u64, ReadyFrame>,
    last_idx: Option<u64>,
    inferred_roc: u32,
    last_raw_seq: Option<u16>,
    started: bool,
    need_key: bool,
    sps: Option<Vec<u8>>,
    pps: Option<Vec<u8>>,
    pub stats: VideoAssemblerStats,
    pub gap_detected: bool,
}

impl Default for VideoAssembler {
    fn default() -> Self {
        Self::new(false)
    }
}

impl VideoAssembler {
    #[must_use]
    pub fn new(group: bool) -> Self {
        Self {
            group,
            pending: HashMap::new(),
            next_order_seq: 0,
            ready: BTreeMap::new(),
            last_idx: None,
            inferred_roc: 0,
            last_raw_seq: None,
            started: false,
            need_key: false,
            sps: None,
            pps: None,
            stats: VideoAssemblerStats::default(),
            gap_detected: false,
        }
    }

    pub fn push(&mut self, pkt: &VideoRtpPacket, now_ms: u64) -> Vec<AssembledVideoFrame> {
        #[cfg(feature = "tracy")]
        let _tracy_span = tracing::info_span!("video.reassembler_push").entered();
        let mut emitted = Vec::new();
        let allowed_pt = if self.group {
            pkt.pt != VIDEO_FEC_PT && (96..=127).contains(&pkt.pt)
        } else {
            pkt.pt == VIDEO_KEY_PT || pkt.pt == VIDEO_DELTA_PT
        };
        if !allowed_pt || pkt.payload.is_empty() {
            return emitted;
        }

        let effective_roc = if pkt.roc > 0 {
            self.inferred_roc = pkt.roc;
            self.last_raw_seq = Some(pkt.seq);
            pkt.roc
        } else {
            let roc = match self.last_raw_seq {
                Some(prev) if pkt.seq < 0x4000 && prev > 0xc000 => {
                    self.inferred_roc = self.inferred_roc.saturating_add(1);
                    self.inferred_roc
                }
                Some(prev) if pkt.seq > 0xc000 && prev < 0x4000 => {
                    self.inferred_roc.saturating_sub(1)
                }
                _ => self.inferred_roc,
            };
            if self.last_raw_seq.is_none_or(|prev| {
                let d = pkt.seq.wrapping_sub(prev);
                d > 0 && d < 0x8000
            }) {
                self.last_raw_seq = Some(pkt.seq);
            }
            roc
        };
        let idx = (u64::from(effective_roc) << 16) | u64::from(pkt.seq);
        if self.last_idx.is_some_and(|last| idx <= last) {
            return emitted;
        }

        if !self.pending.contains_key(&pkt.ts) && self.pending.len() >= MAX_PENDING_FRAMES {
            if let Some(oldest_ts) = self
                .pending
                .iter()
                .min_by_key(|(_, f)| f.order_seq)
                .map(|(ts, _)| *ts)
            {
                self.pending.remove(&oldest_ts);
                self.stats.dropped += 1;
            }
        }

        let order_seq = self.next_order_seq;
        self.next_order_seq = self.next_order_seq.saturating_add(1);
        let entry = self.pending.entry(pkt.ts).or_insert_with(|| PendingFrame {
            parts: BTreeMap::new(),
            total_bytes: 0,
            key: false,
            end: None,
            order_seq,
        });
        if entry.parts.len() >= MAX_PARTS_PER_FRAME
            || entry.total_bytes.saturating_add(pkt.payload.len()) > MAX_FRAME_BYTES
        {
            self.pending.remove(&pkt.ts);
            self.stats.dropped += 1;
            self.gap_detected = true;
            return emitted;
        }
        if let Some(prev_payload) = entry.parts.insert(idx, pkt.payload.clone()) {
            entry.total_bytes = entry.total_bytes.saturating_sub(prev_payload.len());
        }
        entry.total_bytes = entry.total_bytes.saturating_add(pkt.payload.len());
        if pkt.pt == VIDEO_KEY_PT {
            entry.key = true;
        }
        if pkt.marker {
            entry.end = Some(idx);
        }

        if entry.end.is_some() {
            self.try_complete(pkt.ts, now_ms);
        }
        self.flush(now_ms, &mut emitted);
        emitted
    }

    pub fn poll_flush(&mut self, now_ms: u64) -> Vec<AssembledVideoFrame> {
        let mut emitted = Vec::new();
        self.flush(now_ms, &mut emitted);
        emitted
    }

    fn try_complete(&mut self, ts: u32, now_ms: u64) {
        let Some(f) = self.pending.get(&ts) else {
            return;
        };
        let Some(end_idx) = f.end else {
            return;
        };
        let Some((&first_idx, first_payload)) = f.parts.iter().next() else {
            return;
        };
        if first_idx == end_idx {
            if is_video_fragment(first_payload) {
                return;
            }
        } else {
            if !is_video_fragment(first_payload) || first_payload[1] != 0x80 {
                return;
            }
            let mut prev = first_idx;
            for (&idx, payload) in f.parts.iter().skip(1) {
                if idx != prev + 1 || !is_video_fragment(payload) {
                    return;
                }
                let expected_flag = if idx == end_idx { 0x40 } else { 0x00 };
                if payload[1] != expected_flag {
                    return;
                }
                prev = idx;
            }
            if prev != end_idx {
                return;
            }
        }

        let Some(f) = self.pending.remove(&ts) else {
            return;
        };
        let total_len: usize = f
            .parts
            .values()
            .map(|p| {
                if is_video_fragment(p) {
                    p.len() - 2
                } else {
                    p.len()
                }
            })
            .sum();
        let mut data = Vec::with_capacity(total_len);
        for p in f.parts.values() {
            if is_video_fragment(p) {
                data.extend_from_slice(&p[2..]);
            } else {
                data.extend_from_slice(p);
            }
        }
        let mut key = f.key;

        let units = nal_units(&data);
        if self.group {
            key = units.iter().any(|u| {
                let t = u[0] & 0x1f;
                t == 7 || t == 5
            });
            let kept: Vec<&[u8]> = units
                .iter()
                .copied()
                .filter(|u| !matches!(u[0] & 0x1f, 14 | 15 | 20))
                .collect();
            if kept.is_empty() {
                self.stats.dropped += 1;
                return;
            }
            let mut has_sps = false;
            let mut has_pps = false;
            for u in &kept {
                match u[0] & 0x1f {
                    7 => {
                        self.sps = Some((*u).to_vec());
                        has_sps = true;
                    }
                    8 => {
                        self.pps = Some((*u).to_vec());
                        has_pps = true;
                    }
                    _ => {}
                }
            }
            let needs_prefix =
                key && self.sps.is_some() && (!has_sps || (!has_pps && self.pps.is_some()));
            if kept.len() != units.len() || needs_prefix {
                let mut rebuilt = Vec::with_capacity(data.len() + 128);
                if needs_prefix && !has_sps {
                    if let Some(sps) = self.sps.as_deref() {
                        rebuilt.extend_from_slice(&START_CODE);
                        rebuilt.extend_from_slice(sps);
                    }
                }
                if needs_prefix && has_sps && !has_pps {
                    // Emit new SPS first, then cached PPS, then remaining NALs.
                    for u in &kept {
                        if (u[0] & 0x1f) == 7 {
                            rebuilt.extend_from_slice(&START_CODE);
                            rebuilt.extend_from_slice(u);
                        }
                    }
                    if let Some(pps) = self.pps.as_deref() {
                        rebuilt.extend_from_slice(&START_CODE);
                        rebuilt.extend_from_slice(pps);
                    }
                    for u in &kept {
                        if (u[0] & 0x1f) != 7 {
                            rebuilt.extend_from_slice(&START_CODE);
                            rebuilt.extend_from_slice(u);
                        }
                    }
                } else {
                    if needs_prefix && !has_pps {
                        if let Some(pps) = self.pps.as_deref() {
                            rebuilt.extend_from_slice(&START_CODE);
                            rebuilt.extend_from_slice(pps);
                        }
                    }
                    for u in &kept {
                        rebuilt.extend_from_slice(&START_CODE);
                        rebuilt.extend_from_slice(u);
                    }
                }
                data = rebuilt;
            }
        } else {
            let mut has_sps = false;
            let mut has_pps = false;
            for u in &units {
                match u[0] & 0x1f {
                    7 => {
                        self.sps = Some((*u).to_vec());
                        has_sps = true;
                    }
                    8 => {
                        self.pps = Some((*u).to_vec());
                        has_pps = true;
                    }
                    _ => {}
                }
            }
            if key && !has_sps && self.sps.is_some() {
                let mut prefixed = Vec::with_capacity(data.len() + 128);
                if let Some(sps) = self.sps.as_deref() {
                    prefixed.extend_from_slice(&START_CODE);
                    prefixed.extend_from_slice(sps);
                }
                if !has_pps {
                    if let Some(pps) = self.pps.as_deref() {
                        prefixed.extend_from_slice(&START_CODE);
                        prefixed.extend_from_slice(pps);
                    }
                }
                prefixed.extend_from_slice(&data);
                data = prefixed;
            }
        }

        self.ready.insert(
            first_idx,
            ReadyFrame {
                key,
                data,
                ts,
                last: end_idx,
                since_ms: now_ms,
            },
        );
    }

    fn flush(&mut self, now_ms: u64, out: &mut Vec<AssembledVideoFrame>) {
        loop {
            let Some(&first_idx) = self.ready.keys().next() else {
                return;
            };
            if let Some(last_idx) = self.last_idx {
                if first_idx == last_idx + 1 {
                    if let Some(fr) = self.ready.remove(&first_idx) {
                        self.emit_frame(fr, out);
                    }
                    continue;
                }
                let waited = self
                    .ready
                    .get(&first_idx)
                    .map_or(0, |f| now_ms.saturating_sub(f.since_ms));
                if self.ready.len() <= REORDER_FRAMES && waited < REORDER_MS {
                    return;
                }
                self.stats.gaps += 1;
                self.gap_detected = true;
                if self.group {
                    self.need_key = true;
                }
            } else if !self.started {
                let is_key = self.ready.get(&first_idx).is_some_and(|f| f.key);
                if !is_key {
                    self.ready.remove(&first_idx);
                    self.stats.dropped += 1;
                    continue;
                }
            }

            if let Some(fr) = self.ready.remove(&first_idx) {
                self.emit_frame(fr, out);
            }
        }
    }

    fn emit_frame(&mut self, fr: ReadyFrame, out: &mut Vec<AssembledVideoFrame>) {
        if self.group && self.need_key && !fr.key {
            self.last_idx = Some(fr.last);
            self.stats.dropped += 1;
            return;
        }
        self.last_idx = Some(fr.last);
        if fr.key {
            self.need_key = false;
        }
        let stale_ts: Vec<u32> = self
            .pending
            .iter()
            .filter_map(|(ts, f)| {
                let max_idx = f.parts.keys().next_back().copied()?;
                if max_idx <= fr.last {
                    Some(*ts)
                } else {
                    None
                }
            })
            .collect();
        for ts in stale_ts {
            self.pending.remove(&ts);
            self.stats.dropped += 1;
        }
        self.started = self.started || fr.key;
        self.stats.frames += 1;
        if fr.key {
            self.stats.keys += 1;
        }
        out.push(AssembledVideoFrame {
            key: fr.key,
            data: fr.data,
            ts: fr.ts,
        });
    }
}

/// Computes `B_target = clamp(B_est * (1 - headroom), B_min, B_max)` in bps.
#[must_use]
pub fn compute_target_bitrate(
    estimated_bps: u32,
    headroom_pct: u8,
    min_bps: u32,
    max_bps: u32,
) -> u32 {
    let keep_pct = u64::from(100u8.saturating_sub(headroom_pct.min(50)));
    let scaled = (u64::from(estimated_bps) * keep_pct) / 100;
    let clamped = scaled.clamp(u64::from(min_bps), u64::from(max_bps.max(min_bps)));
    u32::try_from(clamped).unwrap_or(max_bps)
}

/// Selects the highest quality tier fitting within `allocated_bps` and max dimensions/fps.
#[must_use]
pub fn select_video_tier(
    allocated_bps: u32,
    max_width: u32,
    max_height: u32,
    max_fps: u32,
) -> VideoQualityTier {
    let mut chosen = DEFAULT_VIDEO_LADDER[0];
    for tier in DEFAULT_VIDEO_LADDER {
        if tier.target_bitrate_bps <= allocated_bps
            && tier.width <= max_width
            && tier.height <= max_height
            && tier.fps <= max_fps
        {
            chosen = tier;
        }
    }
    chosen
}

/// Computes target H.264 bitrate from resolution and frame rate (480p->4K ladder, 1.5x at 60 fps, capped at 20 Mbps).
#[must_use]
pub fn bitrate_for_resolution_fps(width: u32, height: u32, fps: u32) -> u32 {
    let pixels = u64::from(width).saturating_mul(u64::from(height));
    let base_30fps: u64 = if pixels >= 3840 * 2160 {
        14_000_000
    } else if pixels >= 2560 * 1440 {
        10_000_000
    } else if pixels >= 1920 * 1080 {
        7_000_000
    } else if pixels >= 1280 * 720 {
        4_000_000
    } else {
        2_500_000
    };
    let scaled = if fps >= 50 {
        base_30fps.saturating_mul(3) / 2
    } else {
        base_30fps
    };
    u32::try_from(scaled.min(u64::from(MAX_VIDEO_BITRATE_BPS))).unwrap_or(MAX_VIDEO_BITRATE_BPS)
}

#[derive(Debug, Default)]
pub struct NullVideoEncoder {
    force_key: bool,
    encoded_count: u64,
}

impl VideoEncoderBackend for NullVideoEncoder {
    fn encode_i420(&mut self, frame: &I420Frame) -> Result<Option<EncodedVideoFrame>> {
        if frame.data.len() < I420Frame::expected_len(frame.width, frame.height) {
            bail!("I420 frame buffer too small");
        }
        let is_keyframe = self.force_key || self.encoded_count == 0;
        self.force_key = false;
        self.encoded_count += 1;
        let annex_b = if is_keyframe {
            vec![
                0, 0, 0, 1, 0x67, 0x42, 0xe0, 0x1e, 0x8d, 0x68, 0x14, 0x05, 0xff, 0x2e, 0x00, 0x00,
                0x00, 0x01, 0x68, 0xce, 0x3c, 0x80, 0, 0, 0, 1, 0x65, 0x88, 0x84,
            ]
        } else {
            vec![0, 0, 0, 1, 0x41, 0x9a, 0x24]
        };
        Ok(Some(EncodedVideoFrame {
            is_keyframe,
            annex_b,
        }))
    }

    fn force_keyframe(&mut self) {
        self.force_key = true;
    }
}

#[derive(Debug, Default)]
pub struct NullVideoDecoder {
    pub width: u32,
    pub height: u32,
}

impl VideoDecoderBackend for NullVideoDecoder {
    fn decode_annex_b(&mut self, annex_b: &[u8]) -> Result<Option<I420Frame>> {
        if annex_b.is_empty() {
            return Ok(None);
        }
        let w = if self.width > 0 {
            self.width
        } else {
            DEFAULT_VIDEO_WIDTH
        };
        let h = if self.height > 0 {
            self.height
        } else {
            DEFAULT_VIDEO_HEIGHT
        };
        Ok(Some(I420Frame::black(w, h, 0)))
    }
}

#[derive(Debug, Default)]
pub struct NullCameraBackend {
    pub width: u32,
    pub height: u32,
    frame_index: u64,
}

impl CameraBackend for NullCameraBackend {
    fn read_i420_frame(&mut self) -> Result<Option<I420Frame>> {
        let w = if self.width > 0 {
            self.width
        } else {
            DEFAULT_VIDEO_WIDTH
        };
        let h = if self.height > 0 {
            self.height
        } else {
            DEFAULT_VIDEO_HEIGHT
        };
        let ts = self.frame_index.saturating_mul(42);
        self.frame_index = self.frame_index.saturating_add(1);
        Ok(Some(I420Frame::black(w, h, ts)))
    }
}

mod camera;
pub use camera::list_camera_devices;
#[cfg(all(alolite_call_native, target_os = "linux"))]
pub use camera::V4l2FfmpegCamera;

#[cfg(test)]
mod tests;
