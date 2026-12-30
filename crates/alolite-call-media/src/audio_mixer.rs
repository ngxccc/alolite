//! Multi-peer PCM audio mixer for group voice/video calls (WIP, Refs #366).

use std::collections::{HashMap, VecDeque};

/// Maximum queued frames retained per peer SSRC to absorb bursty network jitter
/// without introducing unbounded playback latency.
const MAX_QUEUED_FRAMES_PER_PEER: usize = 4;

/// Per-SSRC jitter-buffered mixer that combines active group-call peers into one output frame.
#[derive(Debug, Default)]
pub struct PeerAudioMixer {
    queues: HashMap<u32, VecDeque<Vec<i16>>>,
}

impl PeerAudioMixer {
    /// Creates an empty mixer with no active peer frames.
    pub fn new() -> Self {
        Self::default()
    }

    /// Enqueues a decoded mono `i16` PCM frame for a remote `ssrc`,
    /// evicting the oldest queued frame if the peer exceeds [`MAX_QUEUED_FRAMES_PER_PEER`].
    pub fn push_peer_frame(&mut self, ssrc: u32, pcm: Vec<i16>) {
        let queue = self.queues.entry(ssrc).or_default();
        if queue.len() >= MAX_QUEUED_FRAMES_PER_PEER {
            queue.pop_front();
        }
        queue.push_back(pcm);
    }

    /// Removes a peer when they leave the group call.
    pub fn remove_peer(&mut self, ssrc: u32) {
        self.queues.remove(&ssrc);
    }

    /// Pops one frame per active peer, mixes them into `out`, and drops empty peer queues.
    pub fn drain_mixed(&mut self, out: &mut [i16]) {
        if self.queues.is_empty() {
            out.fill(0);
            return;
        }
        let mut popped: Vec<Vec<i16>> = Vec::with_capacity(self.queues.len());
        self.queues.retain(|_, queue| {
            if let Some(frame) = queue.pop_front() {
                popped.push(frame);
            }
            !queue.is_empty()
        });
        let streams: Vec<&[i16]> = popped.iter().map(Vec::as_slice).collect();
        mix_pcm_frames(&streams, out);
    }
}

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

    #[test]
    fn peer_audio_mixer_buffers_jitter_and_drains_in_order() {
        let mut mixer = PeerAudioMixer::new();
        mixer.push_peer_frame(1, vec![1000, 2000]);
        mixer.push_peer_frame(1, vec![300, 400]);
        mixer.push_peer_frame(2, vec![500, -500]);

        let mut out = [0_i16; 2];
        mixer.drain_mixed(&mut out);
        assert_eq!(out, [1500, 1500]);

        mixer.drain_mixed(&mut out);
        assert_eq!(out, [300, 400]);

        mixer.drain_mixed(&mut out);
        assert_eq!(out, [0, 0]);
    }
}
