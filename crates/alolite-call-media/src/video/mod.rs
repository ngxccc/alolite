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

#[cfg(target_os = "linux")]
pub(crate) fn is_valid_v4l2_device_id(device_id: &str) -> bool {
    device_id
        .strip_prefix("/dev/video")
        .is_some_and(|suffix| !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()))
}

#[must_use]
pub fn list_camera_devices() -> Vec<CameraDeviceInfo> {
    #[cfg(target_os = "linux")]
    {
        let Ok(entries) = std::fs::read_dir("/sys/class/video4linux") else {
            return Vec::new();
        };
        let mut devices = Vec::new();
        for entry in entries.flatten() {
            let dev_name = entry.file_name().to_string_lossy().into_owned();
            let id = format!("/dev/{dev_name}");
            if !is_valid_v4l2_device_id(&id) {
                continue;
            }
            let name_file = entry.path().join("name");
            let label = std::fs::read_to_string(name_file)
                .map_or_else(|_| dev_name.clone(), |s| s.trim().to_string());
            devices.push(CameraDeviceInfo { id, name: label });
        }
        devices.sort_by(|a, b| a.id.cmp(&b.id));
        devices
    }
    #[cfg(target_os = "windows")]
    {
        mf_camera::list_mf_camera_devices()
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        Vec::new()
    }
}

#[cfg(alolite_call_native)]
mod native_openh264 {
    use super::*;
    use std::ffi::c_int;

    #[repr(C)]
    struct AloliteH264Encoder {
        _private: [u8; 0],
    }

    #[repr(C)]
    struct AloliteH264Decoder {
        _private: [u8; 0],
    }

    extern "C" {
        fn alolite_openh264_available() -> c_int;
        fn alolite_h264_encoder_create(
            width: c_int,
            height: c_int,
            bitrate_bps: c_int,
            fps: c_int,
        ) -> *mut AloliteH264Encoder;
        fn alolite_h264_encoder_destroy(enc: *mut AloliteH264Encoder);
        fn alolite_h264_encoder_force_keyframe(enc: *mut AloliteH264Encoder);
        fn alolite_h264_encoder_encode(
            enc: *mut AloliteH264Encoder,
            i420_data: *const u8,
            i420_len: c_int,
            out_buf: *mut u8,
            out_cap: c_int,
            out_is_keyframe: *mut c_int,
        ) -> c_int;
        fn alolite_h264_decoder_create() -> *mut AloliteH264Decoder;
        fn alolite_h264_decoder_destroy(dec: *mut AloliteH264Decoder);
        fn alolite_h264_decoder_decode(
            dec: *mut AloliteH264Decoder,
            annex_b: *const u8,
            annex_b_len: c_int,
            out_i420: *mut u8,
            out_cap: c_int,
            out_width: *mut c_int,
            out_height: *mut c_int,
        ) -> c_int;
    }

    #[must_use]
    pub fn is_openh264_available() -> bool {
        // SAFETY: side-effect-free capability check returning 0 or 1.
        unsafe { alolite_openh264_available() == 1 }
    }

    extern "C" {
        fn alolite_h264_encoder_set_bitrate(
            enc: *mut AloliteH264Encoder,
            bitrate_bps: c_int,
        ) -> c_int;
    }

    pub struct OpenH264Encoder {
        raw: *mut AloliteH264Encoder,
        width: u32,
        height: u32,
        scratch: Vec<u8>,
    }

    // SAFETY: OpenH264 encoder instance is owned exclusively and only accessed via `&mut self`.
    unsafe impl Send for OpenH264Encoder {}

    impl OpenH264Encoder {
        pub fn new(width: u32, height: u32, bitrate_bps: u32, fps: u32) -> Result<Self> {
            if width == 0
                || height == 0
                || !width.is_multiple_of(2)
                || !height.is_multiple_of(2)
                || fps == 0
            {
                bail!("invalid OpenH264 encoder dimensions {width}x{height}@{fps}");
            }
            // SAFETY: width, height, bitrate_bps, and fps are validated positive/even above.
            let raw = unsafe {
                alolite_h264_encoder_create(
                    c_int::try_from(width)?,
                    c_int::try_from(height)?,
                    c_int::try_from(bitrate_bps.max(1))?,
                    c_int::try_from(fps)?,
                )
            };
            if raw.is_null() {
                bail!("OpenH264 encoder unavailable or initialization failed");
            }
            Ok(Self {
                raw,
                width,
                height,
                scratch: vec![0u8; 512 * 1024],
            })
        }
    }

    impl Drop for OpenH264Encoder {
        fn drop(&mut self) {
            if !self.raw.is_null() {
                // SAFETY: `self.raw` was created by `alolite_h264_encoder_create`.
                unsafe { alolite_h264_encoder_destroy(self.raw) };
                self.raw = std::ptr::null_mut();
            }
        }
    }

    impl VideoEncoderBackend for OpenH264Encoder {
        fn encode_i420(&mut self, frame: &I420Frame) -> Result<Option<EncodedVideoFrame>> {
            if frame.width != self.width || frame.height != self.height {
                bail!(
                    "OpenH264 encoder expected {}x{}, got {}x{}",
                    self.width,
                    self.height,
                    frame.width,
                    frame.height
                );
            }
            if frame.data.len() < I420Frame::expected_len(self.width, self.height) {
                bail!("I420 frame buffer smaller than expected");
            }
            let mut is_key: c_int = 0;
            loop {
                // SAFETY: `self.raw` is non-null and input/output slice lengths are passed accurately.
                let len = unsafe {
                    alolite_h264_encoder_encode(
                        self.raw,
                        frame.data.as_ptr(),
                        c_int::try_from(frame.data.len())?,
                        self.scratch.as_mut_ptr(),
                        c_int::try_from(self.scratch.len())?,
                        &raw mut is_key,
                    )
                };
                if len == -2 && self.scratch.len() < 4 * 1024 * 1024 {
                    self.scratch.resize(self.scratch.len() * 2, 0);
                    continue;
                }
                if len < 0 {
                    bail!("OpenH264 encode failed");
                }
                if len == 0 {
                    return Ok(None);
                }
                let n = usize::try_from(len)?;
                return Ok(Some(EncodedVideoFrame {
                    is_keyframe: is_key != 0,
                    annex_b: self.scratch[..n].to_vec(),
                }));
            }
        }

        fn force_keyframe(&mut self) {
            // SAFETY: `self.raw` is valid for `&mut self`.
            unsafe { alolite_h264_encoder_force_keyframe(self.raw) };
        }

        fn set_bitrate(&mut self, bitrate_bps: u32) {
            if let Ok(br) = c_int::try_from(bitrate_bps.max(1)) {
                // SAFETY: `self.raw` is valid for `&mut self` and `br` is positive.
                let _ = unsafe { alolite_h264_encoder_set_bitrate(self.raw, br) };
            }
        }
    }

    pub struct OpenH264Decoder {
        raw: *mut AloliteH264Decoder,
        scratch: Vec<u8>,
    }

    // SAFETY: OpenH264 decoder instance is owned exclusively and only accessed via `&mut self`.
    unsafe impl Send for OpenH264Decoder {}

    impl OpenH264Decoder {
        pub fn new() -> Result<Self> {
            // SAFETY: allocates and initializes OpenH264 decoder handle.
            let raw = unsafe { alolite_h264_decoder_create() };
            if raw.is_null() {
                bail!("OpenH264 decoder unavailable or initialization failed");
            }
            Ok(Self {
                raw,
                scratch: vec![0u8; 1920 * 1080 * 3 / 2],
            })
        }
    }

    impl Drop for OpenH264Decoder {
        fn drop(&mut self) {
            if !self.raw.is_null() {
                // SAFETY: `self.raw` was created by `alolite_h264_decoder_create`.
                unsafe { alolite_h264_decoder_destroy(self.raw) };
                self.raw = std::ptr::null_mut();
            }
        }
    }

    impl VideoDecoderBackend for OpenH264Decoder {
        fn decode_annex_b(&mut self, annex_b: &[u8]) -> Result<Option<I420Frame>> {
            if annex_b.is_empty() {
                return Ok(None);
            }
            let mut w: c_int = 0;
            let mut h: c_int = 0;
            // SAFETY: `self.raw` is non-null and input/output slice lengths and out-ptrs are valid.
            let len = unsafe {
                alolite_h264_decoder_decode(
                    self.raw,
                    annex_b.as_ptr(),
                    c_int::try_from(annex_b.len())?,
                    self.scratch.as_mut_ptr(),
                    c_int::try_from(self.scratch.len())?,
                    &raw mut w,
                    &raw mut h,
                )
            };
            if len == -2 && w > 0 && h > 0 && w <= 3840 && h <= 2160 {
                let needed = I420Frame::expected_len(u32::try_from(w)?, u32::try_from(h)?);
                if needed > self.scratch.len() {
                    self.scratch.resize(needed, 0);
                    // SAFETY: `self.raw` is non-null and resized `scratch` fits `w * h * 3 / 2`.
                    let retry = unsafe {
                        alolite_h264_decoder_decode(
                            self.raw,
                            annex_b.as_ptr(),
                            c_int::try_from(annex_b.len())?,
                            self.scratch.as_mut_ptr(),
                            c_int::try_from(self.scratch.len())?,
                            &raw mut w,
                            &raw mut h,
                        )
                    };
                    if retry > 0 {
                        let n = usize::try_from(retry)?;
                        return Ok(Some(I420Frame {
                            width: u32::try_from(w)?,
                            height: u32::try_from(h)?,
                            data: self.scratch[..n].to_vec(),
                            timestamp_ms: 0,
                        }));
                    }
                }
            }
            if len < 0 {
                bail!("OpenH264 decode failed");
            }
            if len == 0 || w <= 0 || h <= 0 {
                return Ok(None);
            }
            let n = usize::try_from(len)?;
            Ok(Some(I420Frame {
                width: u32::try_from(w)?,
                height: u32::try_from(h)?,
                data: self.scratch[..n].to_vec(),
                timestamp_ms: 0,
            }))
        }
    }
}

#[cfg(alolite_call_native)]
pub use native_openh264::{is_openh264_available, OpenH264Decoder, OpenH264Encoder};

#[cfg(all(alolite_call_native, target_os = "linux"))]
pub struct V4l2FfmpegCamera {
    stop_flag: std::sync::Arc<std::sync::atomic::AtomicBool>,
    child: std::sync::Arc<std::sync::Mutex<Option<std::process::Child>>>,
    rx: std::sync::mpsc::Receiver<I420Frame>,
    done_rx: std::sync::mpsc::Receiver<()>,
    reader_thread: Option<std::thread::JoinHandle<()>>,
}

#[cfg(all(alolite_call_native, target_os = "linux"))]
impl V4l2FfmpegCamera {
    pub fn open(device_id: &str, width: u32, height: u32, fps: u32) -> Result<Self> {
        use std::io::Read;
        use std::process::{Command, Stdio};
        if !is_valid_v4l2_device_id(device_id) {
            bail!("invalid V4L2 camera device id: {device_id}");
        }
        if width == 0
            || height == 0
            || !width.is_multiple_of(2)
            || !height.is_multiple_of(2)
            || fps == 0
        {
            bail!("invalid camera dimensions {width}x{height}@{fps}");
        }
        let size_arg = format!("{width}x{height}");
        let fps_arg = fps.to_string();
        let mut child = Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "v4l2",
                "-video_size",
                &size_arg,
                "-framerate",
                &fps_arg,
                "-i",
                device_id,
                "-f",
                "rawvideo",
                "-pix_fmt",
                "yuv420p",
                "-",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let Some(mut stdout) = child.stdout.take() else {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort child process cleanup when stdout is missing"
            )]
            let _ = child.kill();
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort child wait when stdout is missing"
            )]
            let _ = child.wait();
            bail!("ffmpeg camera stdout pipe missing");
        };

        let stop_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_clone = std::sync::Arc::clone(&stop_flag);
        let child_shared = std::sync::Arc::new(std::sync::Mutex::new(Some(child)));
        let child_for_thread = std::sync::Arc::clone(&child_shared);
        let (tx, rx) = std::sync::mpsc::sync_channel::<I420Frame>(2);
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let expected_len = I420Frame::expected_len(width, height);
        let frame_step_ms = u64::from(1000 / fps.max(1));

        let cam_thread_guard = crate::teardown::track_thread();
        let reader_thread = match std::thread::Builder::new()
            .name("alolite-v4l2-cam".to_string())
            .spawn(move || {
                let _thread_guard = cam_thread_guard;
                let _done_tx = done_tx;
                let mut buf = vec![0u8; expected_len];
                let mut frame_index: u64 = 0;
                while !stop_clone.load(std::sync::atomic::Ordering::Acquire) {
                    if stdout.read_exact(&mut buf).is_err() {
                        break;
                    }
                    let ts = frame_index.saturating_mul(frame_step_ms);
                    frame_index = frame_index.saturating_add(1);
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "best-effort frame drop when capture channel is full"
                    )]
                    let _ = tx.try_send(I420Frame {
                        width,
                        height,
                        data: buf.clone(),
                        timestamp_ms: ts,
                    });
                }
                let child_opt = child_for_thread
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take();
                if let Some(mut c) = child_opt {
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "best-effort ffmpeg process kill on capture thread exit"
                    )]
                    let _ = c.kill();
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "best-effort ffmpeg process reap on capture thread exit"
                    )]
                    let _ = c.wait();
                }
            }) {
            Ok(jh) => jh,
            Err(e) => {
                let child_opt = child_shared
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take();
                if let Some(mut c) = child_opt {
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "best-effort ffmpeg kill when reader thread spawn fails"
                    )]
                    let _ = c.kill();
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "best-effort ffmpeg reap when reader thread spawn fails"
                    )]
                    let _ = c.wait();
                }
                return Err(e.into());
            }
        };

        Ok(Self {
            stop_flag,
            child: child_shared,
            rx,
            done_rx,
            reader_thread: Some(reader_thread),
        })
    }
}

#[cfg(all(alolite_call_native, target_os = "linux"))]
impl Drop for V4l2FfmpegCamera {
    fn drop(&mut self) {
        self.stop_flag
            .store(true, std::sync::atomic::Ordering::Release);
        // Kill the ffmpeg child immediately so a blocking `stdout.read_exact`
        // in the capture thread unblocks instead of deadlocking `join()`.
        if let Some(ref mut c) = *self
            .child
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
        {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort ffmpeg kill to unblock camera stdout read"
            )]
            let _ = c.kill();
        }
        if let Some(handle) = self.reader_thread.take() {
            match self
                .done_rx
                .recv_timeout(std::time::Duration::from_millis(500))
            {
                Ok(()) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "best-effort camera reader thread join after exit signal"
                    )]
                    let _ = handle.join();
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    alolite_common::logger::log_error(
                        "call::video",
                        "M-17: Linux camera capture thread did not exit within 500ms; detaching",
                    );
                    drop(handle);
                }
            }
        }
    }
}

#[cfg(all(alolite_call_native, target_os = "linux"))]
impl CameraBackend for V4l2FfmpegCamera {
    fn read_i420_frame(&mut self) -> Result<Option<I420Frame>> {
        match self.rx.try_recv() {
            Ok(frame) => Ok(Some(frame)),
            Err(std::sync::mpsc::TryRecvError::Empty) => Ok(None),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Ok(None),
        }
    }
}

<<<<<<< HEAD:crates/alolite-call-media/src/video/mod.rs
=======
pub struct VideoCallPipeline {
    camera: Box<dyn CameraBackend>,
    screen: Option<Box<dyn super::screen::ScreenCaptureBackend>>,
    encoder: Box<dyn VideoEncoderBackend>,
    decoder: Box<dyn VideoDecoderBackend>,
    assembler: VideoAssembler,
    tx_seq: u16,
    tx_roc: u32,
}

impl VideoCallPipeline {
    #[must_use]
    pub fn new(
        camera: Box<dyn CameraBackend>,
        encoder: Box<dyn VideoEncoderBackend>,
        decoder: Box<dyn VideoDecoderBackend>,
        group: bool,
    ) -> Self {
        Self {
            camera,
            screen: None,
            encoder,
            decoder,
            assembler: VideoAssembler::new(group),
            tx_seq: 1,
            tx_roc: 0,
        }
    }

    pub fn set_screen_capture(
        &mut self,
        mut screen: Option<Box<dyn super::screen::ScreenCaptureBackend>>,
    ) {
        if let Some(prev) = self.screen.as_mut() {
            prev.close();
        }
        if let Some(next) = screen.as_mut() {
            if let Err(err) = next.open() {
                crate::logger::log_tag(
                    "call::video",
                    crate::logger::LogLevel::Warn,
                    &format!("screen capture open failed: {err}"),
                );
            }
        }
        self.screen = screen;
    }

    pub fn capture_screen_and_packetize(&mut self, rtp_ts: u32) -> Result<Vec<VideoRtpPacket>> {
        let Some(screen) = self.screen.as_mut() else {
            return Ok(Vec::new());
        };
        let Some(frame) = screen.read_frame()? else {
            return Ok(Vec::new());
        };
        self.encode_and_packetize_i420(&frame, rtp_ts)
    }

    pub fn capture_and_packetize(&mut self, rtp_ts: u32) -> Result<Vec<VideoRtpPacket>> {
        let Some(frame) = self.camera.read_i420_frame()? else {
            return Ok(Vec::new());
        };
        self.encode_and_packetize_i420(&frame, rtp_ts)
    }

    fn encode_and_packetize_i420(
        &mut self,
        frame: &I420Frame,
        rtp_ts: u32,
    ) -> Result<Vec<VideoRtpPacket>> {
        let Some(encoded) = self.encoder.encode_i420(frame)? else {
            return Ok(Vec::new());
        };
        let pt = if encoded.is_keyframe {
            VIDEO_KEY_PT
        } else {
            VIDEO_DELTA_PT
        };
        let chunks = packetize_h264_frame(&encoded.annex_b, MAX_VIDEO_CHUNK);
        let count = chunks.len();
        let mut packets = Vec::with_capacity(count);
        for (i, payload) in chunks.into_iter().enumerate() {
            let seq = self.tx_seq;
            let roc = self.tx_roc;
            let (next_seq, wrapped) = self.tx_seq.overflowing_add(1);
            self.tx_seq = next_seq;
            if wrapped {
                self.tx_roc = self.tx_roc.saturating_add(1);
            }
            packets.push(VideoRtpPacket {
                ts: rtp_ts,
                pt,
                marker: i + 1 == count,
                payload,
                seq,
                roc,
            });
        }
        Ok(packets)
    }

    pub fn push_rtp_and_decode(
        &mut self,
        pkt: &VideoRtpPacket,
        now_ms: u64,
    ) -> Result<Vec<I420Frame>> {
        let assembled = self.assembler.push(pkt, now_ms);
        let mut decoded = Vec::new();
        for frame in assembled {
            if let Some(i420) = self.decoder.decode_annex_b(&frame.data)? {
                decoded.push(i420);
            }
        }
        Ok(decoded)
    }

    pub fn force_keyframe(&mut self) {
        self.encoder.force_keyframe();
    }

    #[must_use]
    pub fn assembler_stats(&self) -> VideoAssemblerStats {
        self.assembler.stats
    }

    pub fn take_keyframe_request(&mut self) -> bool {
        std::mem::take(&mut self.assembler.gap_detected)
    }

    #[must_use]
    pub fn adapt_quality(
        &mut self,
        est_bw_bps: u32,
        max_w: u32,
        max_h: u32,
        max_fps: u32,
    ) -> VideoQualityTier {
        let target = compute_target_bitrate(est_bw_bps, 15, 120_000, 1_500_000);
        let tier = select_video_tier(target, max_w, max_h, max_fps);
        self.encoder.set_bitrate(tier.target_bitrate_bps);
        tier
    }
}

>>>>>>> 3e3cecc1 (feat(core): add XDG Portal screen capture backend for VideoCallPipeline (#197)):crates/alolite-core/src/services/call_media/video.rs
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packetize_and_reassemble_single_and_fragmented_frames() {
        let small = vec![0u8, 0, 0, 1, 0x65, 1, 2, 3];
        let single_pkts = packetize_h264_frame(&small, MAX_VIDEO_CHUNK);
        assert_eq!(single_pkts.len(), 1);
        assert_eq!(single_pkts[0], small);

        let large: Vec<u8> = (0..2_500u32).map(|i| (i % 251) as u8).collect();
        let frags = packetize_h264_frame(&large, MAX_VIDEO_CHUNK);
        assert_eq!(frags.len(), 3);
        assert_eq!(&frags[0][..2], &[0x1c, 0x80]);
        assert_eq!(&frags[1][..2], &[0x1c, 0x00]);
        assert_eq!(&frags[2][..2], &[0x1c, 0x40]);

        let mut asm = VideoAssembler::new(false);
        let mut out = Vec::new();
        for (i, payload) in frags.into_iter().enumerate() {
            let pkt = VideoRtpPacket {
                ts: 90_000,
                pt: VIDEO_KEY_PT,
                marker: i == 2,
                payload,
                seq: (i + 1) as u16,
                roc: 0,
            };
            out.extend(asm.push(&pkt, 100));
        }
        assert_eq!(out.len(), 1);
        assert!(out[0].key);
        assert_eq!(out[0].data, large);
    }

    #[test]
    fn video_assembler_reorders_out_of_order_and_ignores_fec_pt100() {
        let mut asm = VideoAssembler::new(false);

        // FEC PT 100 must be ignored.
        let fec = VideoRtpPacket {
            ts: 1000,
            pt: VIDEO_FEC_PT,
            marker: true,
            payload: vec![1, 2, 3],
            seq: 1,
            roc: 0,
        };
        assert!(asm.push(&fec, 10).is_empty());

        // Delta frame before any key frame is dropped.
        let delta0 = VideoRtpPacket {
            ts: 2000,
            pt: VIDEO_DELTA_PT,
            marker: true,
            payload: vec![0, 0, 0, 1, 0x41, 9],
            seq: 2,
            roc: 0,
        };
        assert!(asm.push(&delta0, 20).is_empty());
        assert_eq!(asm.stats.dropped, 1);

        // Key frame arrives, followed by out-of-order seq 5 then seq 4.
        let key1 = VideoRtpPacket {
            ts: 3000,
            pt: VIDEO_KEY_PT,
            marker: true,
            payload: vec![0, 0, 0, 1, 0x65, 7],
            seq: 3,
            roc: 0,
        };
        let out_key = asm.push(&key1, 30);
        assert_eq!(out_key.len(), 1);
        assert!(out_key[0].key);

        let p5 = VideoRtpPacket {
            ts: 5000,
            pt: VIDEO_DELTA_PT,
            marker: true,
            payload: vec![0, 0, 0, 1, 0x41, 5],
            seq: 5,
            roc: 0,
        };
        assert!(asm.push(&p5, 40).is_empty());

        let p4 = VideoRtpPacket {
            ts: 4000,
            pt: VIDEO_DELTA_PT,
            marker: true,
            payload: vec![0, 0, 0, 1, 0x41, 4],
            seq: 4,
            roc: 0,
        };
        let out_ordered = asm.push(&p4, 50);
        assert_eq!(out_ordered.len(), 2);
        assert_eq!(out_ordered[0].ts, 4000);
        assert_eq!(out_ordered[1].ts, 5000);
        assert!(!asm.gap_detected);
    }

    #[test]
    fn video_assembler_group_strips_svc_nals_and_prepends_cached_sps_pps() {
        let mut asm = VideoAssembler::new(true);
        // Key frame with SPS (7), PPS (8), SVC prefix (14), IDR (5).
        let mut frame1 = Vec::new();
        frame1.extend_from_slice(&[0, 0, 0, 1, 0x67, 0x42, 0x00, 0x1e]); // SPS
        frame1.extend_from_slice(&[0, 0, 0, 1, 0x68, 0xce, 0x3c, 0x80]); // PPS
        frame1.extend_from_slice(&[0, 0, 0, 1, 14, 0x01, 0x02]); // SVC prefix -> stripped
        frame1.extend_from_slice(&[0, 0, 0, 1, 0x65, 0x88, 0x84]); // IDR

        let out1 = asm.push(
            &VideoRtpPacket {
                ts: 1000,
                pt: 96,
                marker: true,
                payload: frame1,
                seq: 1,
                roc: 0,
            },
            10,
        );
        assert_eq!(out1.len(), 1);
        let units1 = nal_units(&out1[0].data);
        assert_eq!(
            units1.iter().map(|u| u[0] & 0x1f).collect::<Vec<_>>(),
            vec![7, 8, 5]
        );

        // Second key frame has only IDR (5); cached SPS/PPS must be prepended.
        let frame2 = vec![0, 0, 0, 1, 0x65, 0x99];
        let out2 = asm.push(
            &VideoRtpPacket {
                ts: 2000,
                pt: 96,
                marker: true,
                payload: frame2,
                seq: 2,
                roc: 0,
            },
            20,
        );
        assert_eq!(out2.len(), 1);
        let units2 = nal_units(&out2[0].data);
        assert_eq!(
            units2.iter().map(|u| u[0] & 0x1f).collect::<Vec<_>>(),
            vec![7, 8, 5]
        );
    }

    #[test]
    fn sps_size_and_avc_codec_string_parse_baseline_640x480() {
        // Baseline 640x480 SPS (40x30 macroblocks, no cropping).
        let annex_b = [
            0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0xc0, 0x1e, 0xf4, 0x05, 0x01, 0xec, 0x80,
        ];
        assert_eq!(avc_codec_string(&annex_b).as_deref(), Some("avc1.42c01e"));
        let units = nal_units(&annex_b);
        assert_eq!(units.len(), 1);
        assert_eq!(sps_size(units[0]), Some((640, 480)));
    }

    #[test]
    fn video_null_backends_packetize_reassemble_and_decode_roundtrip() {
        let mut cam = NullCameraBackend {
            width: 320,
            height: 240,
            frame_index: 0,
        };
        let mut enc = NullVideoEncoder::default();
        let mut dec = NullVideoDecoder {
            width: 320,
            height: 240,
        };
        let mut asm = VideoAssembler::new(false);

        let frame = cam.read_i420_frame().expect("capture").expect("frame");
        let encoded = enc.encode_i420(&frame).expect("encode").expect("encoded");
        let chunks = packetize_h264_frame(&encoded.annex_b, MAX_VIDEO_CHUNK);
        assert_eq!(chunks.len(), 1);

        let pkt = VideoRtpPacket {
            ts: 90_000,
            pt: VIDEO_KEY_PT,
            marker: true,
            payload: chunks.into_iter().next().expect("chunk"),
            seq: 1,
            roc: 0,
        };
        let assembled = asm.push(&pkt, 100);
        assert_eq!(assembled.len(), 1);
        let decoded = dec
            .decode_annex_b(&assembled[0].data)
            .expect("decode")
            .expect("i420");
        assert_eq!(decoded.width, 320);
        assert_eq!(decoded.height, 240);
    }

    #[test]
    fn adaptive_video_ladder_selects_tier_within_bandwidth_and_bounds() {
        let low = compute_target_bitrate(200_000, 15, 120_000, 1_500_000);
        assert_eq!(low, 170_000);
        assert_eq!(select_video_tier(low, 1280, 720, 30).width, 352);

        let mid = compute_target_bitrate(650_000, 15, 120_000, 1_500_000);
        assert_eq!(select_video_tier(mid, 1280, 720, 30).width, 640);

        let high = compute_target_bitrate(1_800_000, 15, 120_000, 1_500_000);
        assert_eq!(high, 1_500_000);
        assert_eq!(select_video_tier(high, 1280, 720, 30).width, 1280);
        // Capped by max_width = 640
        assert_eq!(select_video_tier(high, 640, 480, 30).width, 640);
    }

    #[test]
    fn video_assembler_drops_frame_exceeding_max_parts_oom_guard() {
        let mut asm = VideoAssembler::new(false);
        for i in 0..=MAX_PARTS_PER_FRAME {
            let pkt = VideoRtpPacket {
                ts: 9000,
                pt: VIDEO_KEY_PT,
                marker: i == MAX_PARTS_PER_FRAME,
                payload: vec![0x80, 0x00, 0x00, 0x01, 0x65],
                seq: (i + 1) as u16,
                roc: 0,
            };
            assert!(asm.push(&pkt, 100).is_empty());
        }
        assert!(asm.stats.dropped >= 1);
    }

    #[test]
    fn video_assembler_rejects_invalid_fragment_flags() {
        let mut asm = VideoAssembler::new(false);
        // Prime keyframe first
        let key = VideoRtpPacket {
            ts: 1000,
            pt: VIDEO_KEY_PT,
            marker: true,
            payload: vec![0, 0, 0, 1, 0x65, 0x11],
            seq: 1,
            roc: 0,
        };
        assert_eq!(asm.push(&key, 10).len(), 1);

        // Multi-part frame with invalid flag 0x00 in middle packet (neither 0x80 nor 0x40)
        // when first packet wasn't 0x80.
        let p1 = VideoRtpPacket {
            ts: 2000,
            pt: VIDEO_DELTA_PT,
            marker: false,
            payload: vec![0x80, 0x00, 0x00, 0x00, 0x01, 0x41, 0x22],
            seq: 2,
            roc: 0,
        };
        let p2 = VideoRtpPacket {
            ts: 2000,
            pt: VIDEO_DELTA_PT,
            marker: true,
            payload: vec![0x80, 0x40, 0x33],
            seq: 3,
            roc: 0,
        };
        assert!(asm.push(&p1, 20).is_empty());
        assert!(asm.push(&p2, 20).is_empty());
        assert!(asm.poll_flush(20).is_empty());
    }

    #[test]
    fn video_assembler_infers_roc_on_seq_wraparound() {
        let mut asm = VideoAssembler::new(false);
        let p0 = VideoRtpPacket {
            ts: 1000,
            pt: VIDEO_KEY_PT,
            marker: true,
            payload: vec![0, 0, 0, 1, 0x65, 0x01],
            seq: 65534,
            roc: 0,
        };
        let p1 = VideoRtpPacket {
            ts: 2000,
            pt: VIDEO_DELTA_PT,
            marker: true,
            payload: vec![0, 0, 0, 1, 0x41, 0x02],
            seq: 65535,
            roc: 0,
        };
        let p2 = VideoRtpPacket {
            ts: 3000,
            pt: VIDEO_DELTA_PT,
            marker: true,
            payload: vec![0, 0, 0, 1, 0x41, 0x03],
            seq: 0,
            roc: 0,
        };
        let p3 = VideoRtpPacket {
            ts: 4000,
            pt: VIDEO_DELTA_PT,
            marker: true,
            payload: vec![0, 0, 0, 1, 0x41, 0x04],
            seq: 1,
            roc: 0,
        };
        assert_eq!(asm.push(&p0, 10).len(), 1);
        assert_eq!(asm.push(&p1, 20).len(), 1);
        let out2 = asm.push(&p2, 30);
        let out3 = asm.push(&p3, 40);
        assert_eq!(out2.len(), 1);
        assert_eq!(out2[0].ts, 3000);
        assert_eq!(out3.len(), 1);
        assert_eq!(out3[0].ts, 4000);
        assert!(!asm.gap_detected);
    }

    #[test]
    fn avc_codec_string_and_sps_size_edge_cases() {
        let sps_7 = [0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0x00];
        assert_eq!(avc_codec_string(&sps_7), None);

        // Non-SPS NAL (type 5 IDR) must be rejected by sps_size.
        assert_eq!(sps_size(&[0x65, 0x42, 0xc0, 0x1e]), None);
    }

    #[test]
    fn video_assembler_sps_pps_ordering_and_adapt_quality() {
        let mut asm = VideoAssembler::new(false);
        // First keyframe caches SPS1 + PPS1
        let mut kf1 = Vec::new();
        kf1.extend_from_slice(&[0, 0, 0, 1, 0x67, 0x42, 0x00, 0x1e]);
        kf1.extend_from_slice(&[0, 0, 0, 1, 0x68, 0xce, 0x3c, 0x80]);
        kf1.extend_from_slice(&[0, 0, 0, 1, 0x65, 0x88]);
        let out1 = asm.push(
            &VideoRtpPacket {
                ts: 1000,
                pt: VIDEO_KEY_PT,
                marker: true,
                payload: kf1,
                seq: 1,
                roc: 0,
            },
            10,
        );
        assert_eq!(out1.len(), 1);

        // Second keyframe has only IDR -> cached SPS then PPS prepended in order.
        let out2 = asm.push(
            &VideoRtpPacket {
                ts: 2000,
                pt: VIDEO_KEY_PT,
                marker: true,
                payload: vec![0, 0, 0, 1, 0x65, 0x99],
                seq: 2,
                roc: 0,
            },
            20,
        );
        let units2 = nal_units(&out2[0].data);
        assert_eq!(
            units2.iter().map(|u| u[0] & 0x1f).collect::<Vec<_>>(),
            vec![7, 8, 5]
        );

        let target = compute_target_bitrate(300_000, 15, 120_000, 1_500_000);
        let tier = select_video_tier(target, 1280, 720, 30);
        assert!(tier.target_bitrate_bps >= 120_000 && tier.target_bitrate_bps <= 1_500_000);
    }

    #[test]
    fn bitrate_ladder_scales_through_1080p_and_4k60() {
        assert_eq!(bitrate_for_resolution_fps(640, 480, 30), 2_500_000);
        assert_eq!(bitrate_for_resolution_fps(1280, 720, 30), 4_000_000);
        assert_eq!(bitrate_for_resolution_fps(1920, 1080, 30), 7_000_000);
        assert_eq!(bitrate_for_resolution_fps(1920, 1080, 60), 10_500_000);
        assert_eq!(bitrate_for_resolution_fps(2560, 1440, 30), 10_000_000);
        assert_eq!(bitrate_for_resolution_fps(3840, 2160, 30), 14_000_000);
        assert_eq!(bitrate_for_resolution_fps(3840, 2160, 60), 20_000_000);

        let tier_1080p30 = select_video_tier(7_000_000, 1920, 1080, 30);
        assert_eq!(
            (tier_1080p30.width, tier_1080p30.height, tier_1080p30.fps),
            (1920, 1080, 30)
        );
        let tier_1080p60 = select_video_tier(12_000_000, 1920, 1080, 60);
        assert_eq!(
            (tier_1080p60.width, tier_1080p60.height, tier_1080p60.fps),
            (1920, 1080, 60)
        );
    }

    #[test]
    fn video_frame_converts_between_i420_and_nv12() {
        let i420 = I420Frame::black(4, 4, 42);
        let vf = VideoFrame::from_i420(i420.clone());
        let nv12 = vf.to_nv12_bytes().expect("i420 -> nv12");
        let vf_nv12 = VideoFrame {
            width: 4,
            height: 4,
            format: VideoPixelFormat::Nv12,
            data: nv12,
            timestamp_ms: 42,
        };
        assert_eq!(vf_nv12.into_i420().expect("nv12 -> i420"), i420);
    }
}
