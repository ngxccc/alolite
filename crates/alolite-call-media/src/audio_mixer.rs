//! Multi-peer PCM audio mixer for group voice/video calls (WIP, Refs #366).

/// Mixes multiple mono `i16` PCM frames into `out` using saturating accumulation.
///
/// Streams shorter than `out.len()` are treated as zero-padded.
/// Calling with an empty slice fills `out` with silence (`0`).
pub fn mix_pcm_frames(streams: &[&[i16]], out: &mut [i16]) {
    if streams.is_empty() {
        out.fill(0);
        return;
    }
    for (idx, sample) in out.iter_mut().enumerate() {
        let mut acc: i32 = 0;
        for stream in streams {
            if let Some(&s) = stream.get(idx) {
                acc = acc.saturating_add(i32::from(s));
            }
        }
        *sample = acc.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_streams_outputs_silence() {
        let mut out = [42_i16; 4];
        mix_pcm_frames(&[], &mut out);
        assert_eq!(out, [0, 0, 0, 0]);
    }

    #[test]
    fn mixes_multiple_streams_and_clamps_overflow() {
        let a: &[i16] = &[1000, 30_000, -30_000, 500];
        let b: &[i16] = &[2000, 10_000, -10_000];
        let mut out = [0_i16; 4];
        mix_pcm_frames(&[a, b], &mut out);
        assert_eq!(out, [3000, i16::MAX, i16::MIN, 500]);
    }
}
