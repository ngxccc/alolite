use std::collections::{BTreeMap, HashMap};

use super::constants::{
    MAX_PENDING_FRAMES, REORDER_FRAMES, REORDER_MS, START_CODE, VIDEO_DELTA_PT, VIDEO_FEC_PT,
    VIDEO_KEY_PT,
};
use super::h264::{is_video_fragment, nal_units};
use super::types::{AssembledVideoFrame, VideoAssemblerStats, VideoRtpPacket};

pub(super) const MAX_PARTS_PER_FRAME: usize = 256;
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

    fn fragments_complete(f: &PendingFrame, end_idx: u64) -> Option<u64> {
        let (&first_idx, first_payload) = f.parts.iter().next()?;
        if first_idx == end_idx {
            if is_video_fragment(first_payload) {
                return None;
            }
            return Some(first_idx);
        }
        if !is_video_fragment(first_payload) || first_payload[1] != 0x80 {
            return None;
        }
        let mut prev = first_idx;
        for (&idx, payload) in f.parts.iter().skip(1) {
            if idx != prev + 1 || !is_video_fragment(payload) {
                return None;
            }
            let expected_flag = if idx == end_idx { 0x40 } else { 0x00 };
            if payload[1] != expected_flag {
                return None;
            }
            prev = idx;
        }
        (prev == end_idx).then_some(first_idx)
    }

    fn normalize_group_frame(&mut self, data: Vec<u8>) -> Option<(Vec<u8>, bool)> {
        let units = nal_units(&data);
        let key = units.iter().any(|u| matches!(u[0] & 0x1f, 5 | 7));
        let kept: Vec<&[u8]> = units
            .iter()
            .copied()
            .filter(|u| !matches!(u[0] & 0x1f, 14 | 15 | 20))
            .collect();
        if kept.is_empty() {
            self.stats.dropped += 1;
            return None;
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
        if kept.len() == units.len() && !needs_prefix {
            return Some((data, key));
        }
        let mut rebuilt = Vec::with_capacity(data.len() + 128);
        if needs_prefix && !has_sps {
            if let Some(sps) = self.sps.as_deref() {
                rebuilt.extend_from_slice(&START_CODE);
                rebuilt.extend_from_slice(sps);
            }
        }
        if needs_prefix && has_sps && !has_pps {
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
        Some((rebuilt, key))
    }

    fn normalize_direct_frame(&mut self, mut data: Vec<u8>, key: bool) -> Vec<u8> {
        let units = nal_units(&data);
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
        data
    }

    fn try_complete(&mut self, ts: u32, now_ms: u64) {
        let Some(f) = self.pending.get(&ts) else {
            return;
        };
        let Some(end_idx) = f.end else {
            return;
        };
        let Some(first_idx) = Self::fragments_complete(f, end_idx) else {
            return;
        };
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
        let (data, key) = if self.group {
            let Some(pair) = self.normalize_group_frame(data) else {
                return;
            };
            pair
        } else {
            (self.normalize_direct_frame(data, f.key), f.key)
        };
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
