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
