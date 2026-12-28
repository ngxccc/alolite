use std::collections::{BTreeMap, VecDeque};

use anyhow::Result;

use super::opus_codec::OpusDecoderBackend;
use super::{FRAME_SAMPLES, MAX_OPUS_FRAME_SAMPLES};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NetEqConfig {
    pub max_depth: usize,
    pub min_delay_packets: usize,
}

impl Default for NetEqConfig {
    fn default() -> Self {
        Self {
            max_depth: 10,
            min_delay_packets: 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopOutcome {
    Buffering,
    Carry,
    Decoded { samples: usize },
    FecRecovered,
    Plc,
}

/// Sustained high-water ticks before shedding one excess packet per tick (~100 ms at 20 ms/tick).
const SHED_HOLD_TICKS: usize = 5;

pub struct NetEq<D: OpusDecoderBackend> {
    decoder: D,
    config: NetEqConfig,
    queue: BTreeMap<u64, Vec<u8>>,
    carry_pcm: VecDeque<i16>,
    scratch_pcm: [i16; MAX_OPUS_FRAME_SAMPLES],
    next_idx: Option<u64>,
    last_rx_idx: Option<u64>,
    primed: bool,
    consecutive_plc: usize,
    excess_depth_ticks: usize,
    shed_packets: u64,
}

impl<D: OpusDecoderBackend> NetEq<D> {
    pub fn new(decoder: D, config: NetEqConfig) -> Self {
        Self {
            decoder,
            config: NetEqConfig {
                max_depth: config.max_depth.max(1),
                min_delay_packets: config.min_delay_packets.max(1),
            },
            queue: BTreeMap::new(),
            carry_pcm: VecDeque::with_capacity(MAX_OPUS_FRAME_SAMPLES),
            scratch_pcm: [0; MAX_OPUS_FRAME_SAMPLES],
            next_idx: None,
            last_rx_idx: None,
            primed: false,
            consecutive_plc: 0,
            excess_depth_ticks: 0,
            shed_packets: 0,
        }
    }

    pub fn shed_packets(&self) -> u64 {
        self.shed_packets
    }

    pub fn queued_packets(&self) -> usize {
        self.queue.len()
    }

    pub fn carry_samples(&self) -> usize {
        self.carry_pcm.len()
    }

    pub fn next_idx(&self) -> Option<u64> {
        self.next_idx
    }

    pub fn reset(&mut self) {
        self.queue.clear();
        self.carry_pcm.clear();
        self.next_idx = None;
        self.last_rx_idx = None;
        self.primed = false;
        self.consecutive_plc = 0;
        self.excess_depth_ticks = 0;
        self.shed_packets = 0;
    }

    pub fn push(&mut self, seq: u16, payload: Vec<u8>) {
        #[cfg(feature = "tracy")]
        let _tracy_span = tracing::info_span!("neteq.push").entered();
        let idx = self.unwrap_seq(seq);
        if self.next_idx.is_some_and(|next| idx < next) {
            return;
        }
        self.queue.insert(idx, payload);

        // EDGE-2: Prune oldest packets on overflow and advance `next_idx` so playout
        // does not target a pruned key and spiral into PLC starvation.
        while self.queue.len() > self.config.max_depth {
            if let Some((oldest_key, _)) = self.queue.pop_first() {
                if let Some(&new_oldest) = self.queue.keys().next() {
                    if self.next_idx.is_some_and(|next| next <= oldest_key) {
                        self.next_idx = Some(new_oldest);
                    }
                }
            }
        }
    }

    pub fn pop_frame(&mut self, out: &mut [i16; FRAME_SAMPLES]) -> Result<PopOutcome> {
        #[cfg(feature = "tracy")]
        let _tracy_span = tracing::info_span!("neteq.pop_frame").entered();
        // EDGE-1: Drain excess samples from prior 40/60 ms packets before popping `next_idx`.
        if self.carry_pcm.len() >= FRAME_SAMPLES {
            for sample in out.iter_mut() {
                *sample = self.carry_pcm.pop_front().unwrap_or(0);
            }
            self.consecutive_plc = 0;
            return Ok(PopOutcome::Carry);
        }

        if !self.primed {
            if self.queue.len() < self.config.min_delay_packets {
                out.fill(0);
                return Ok(PopOutcome::Buffering);
            }
            self.primed = true;
            if let Some(&oldest) = self.queue.keys().next() {
                if self.next_idx.is_none_or(|next| next < oldest) {
                    self.next_idx = Some(oldest);
                }
            }
        }

        // Delay shedding: if sustained backlog stays above high-water mark after a network burst,
        // shed one oldest packet per tick to smoothly converge back to low-latency playout.
        let shed_target = self.config.min_delay_packets.max(2);
        let shed_high_water = (shed_target + 3).min(self.config.max_depth);
        if self.config.max_depth > shed_target + 2 && self.queue.len() >= shed_high_water {
            self.excess_depth_ticks = self.excess_depth_ticks.saturating_add(1);
            if self.excess_depth_ticks >= SHED_HOLD_TICKS && self.queue.len() > shed_target {
                if let Some((oldest_key, _)) = self.queue.pop_first() {
                    self.shed_packets = self.shed_packets.saturating_add(1);
                    if let Some(&new_oldest) = self.queue.keys().next() {
                        if self.next_idx.is_some_and(|next| next <= oldest_key) {
                            self.next_idx = Some(new_oldest);
                        }
                    }
                }
            }
        } else {
            self.excess_depth_ticks = 0;
        }

        let Some(cur_idx) = self.next_idx else {
            out.fill(0);
            return Ok(PopOutcome::Buffering);
        };

        if let Some(packet) = self.queue.remove(&cur_idx) {
            let decoded = self.decoder.decode(&packet, &mut self.scratch_pcm, false)?;
            if decoded >= FRAME_SAMPLES {
                out.copy_from_slice(&self.scratch_pcm[..FRAME_SAMPLES]);
                self.carry_pcm
                    .extend(&self.scratch_pcm[FRAME_SAMPLES..decoded]);
            } else {
                out[..decoded].copy_from_slice(&self.scratch_pcm[..decoded]);
                out[decoded..].fill(0);
            }
            self.next_idx = Some(cur_idx + 1);
            self.consecutive_plc = 0;
            return Ok(PopOutcome::Decoded { samples: decoded });
        }

        // EDGE-3: Single-packet hole with `cur_idx + 1` present -> decode in-band FEC
        // with `frame_size = 320` while keeping `cur_idx + 1` queued for the next tick.
        if let Some(next_packet) = self.queue.get(&(cur_idx + 1)) {
            let decoded =
                self.decoder
                    .decode(next_packet, &mut self.scratch_pcm[..FRAME_SAMPLES], true)?;
            let copy_len = decoded.min(FRAME_SAMPLES);
            out[..copy_len].copy_from_slice(&self.scratch_pcm[..copy_len]);
            if copy_len < FRAME_SAMPLES {
                out[copy_len..].fill(0);
            }
            self.next_idx = Some(cur_idx + 1);
            self.consecutive_plc = 0;
            return Ok(PopOutcome::FecRecovered);
        }

        let plc_len = self
            .decoder
            .decode_plc(&mut self.scratch_pcm[..FRAME_SAMPLES], FRAME_SAMPLES)?;
        let copy_len = plc_len.min(FRAME_SAMPLES);
        out[..copy_len].copy_from_slice(&self.scratch_pcm[..copy_len]);
        if copy_len < FRAME_SAMPLES {
            out[copy_len..].fill(0);
        }
        self.next_idx = Some(cur_idx + 1);
        self.consecutive_plc += 1;

        // Avoid infinite PLC loops after prolonged silence/starvation; re-arm pre-buffering.
        if self.consecutive_plc >= 5 && self.queue.is_empty() {
            self.primed = false;
            self.next_idx = None;
        }
        Ok(PopOutcome::Plc)
    }

    fn unwrap_seq(&mut self, seq: u16) -> u64 {
        let Some(last_idx) = self.last_rx_idx else {
            // Start at epoch 1 (`65536`) so small negative out-of-order deltas never underflow `0`.
            let initial = (1u64 << 16) + u64::from(seq);
            self.last_rx_idx = Some(initial);
            self.next_idx = Some(initial);
            return initial;
        };

        let last_seq = (last_idx & 0xFFFF) as u16;
        let delta = seq.wrapping_sub(last_seq) as i16;
        let idx = last_idx.saturating_add_signed(i64::from(delta));
        if idx > last_idx {
            self.last_rx_idx = Some(idx);
        }
        idx
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct DecodeCall {
        payload: Vec<u8>,
        buf_len: usize,
        decode_fec: bool,
    }

    struct FakeOpusDecoder {
        calls: Vec<DecodeCall>,
        plc_calls: usize,
    }

    impl FakeOpusDecoder {
        fn new() -> Self {
            Self {
                calls: Vec::new(),
                plc_calls: 0,
            }
        }
    }

    impl OpusDecoderBackend for FakeOpusDecoder {
        fn decode(&mut self, packet: &[u8], pcm: &mut [i16], decode_fec: bool) -> Result<usize> {
            self.calls.push(DecodeCall {
                payload: packet.to_vec(),
                buf_len: pcm.len(),
                decode_fec,
            });
            if decode_fec {
                let fill = i16::from(packet[0]) + 100;
                pcm[..FRAME_SAMPLES].fill(fill);
                return Ok(FRAME_SAMPLES);
            }
            let tag = i16::from(packet[0]);
            let frames = usize::from(packet.get(1).copied().unwrap_or(1));
            let total = frames * FRAME_SAMPLES;
            assert!(
                pcm.len() >= total,
                "decoder must receive 1920-sample scratch buffer"
            );
            for (i, sample) in pcm[..total].iter_mut().enumerate() {
                *sample = tag * 10 + (i / FRAME_SAMPLES) as i16;
            }
            Ok(total)
        }

        fn decode_plc(&mut self, pcm: &mut [i16], frame_samples: usize) -> Result<usize> {
            self.plc_calls += 1;
            pcm[..frame_samples].fill(-1);
            Ok(frame_samples)
        }
    }

    #[test]
    fn neteq_decodes_60ms_packet_and_drains_carry_pcm_without_advancing_next_idx() {
        let mut neteq = NetEq::new(
            FakeOpusDecoder::new(),
            NetEqConfig {
                max_depth: 10,
                min_delay_packets: 1,
            },
        );
        neteq.push(10, vec![7, 3]);
        neteq.push(11, vec![8, 1]);

        let mut out = [0i16; FRAME_SAMPLES];
        let o1 = neteq.pop_frame(&mut out).expect("tick 1");
        assert_eq!(o1, PopOutcome::Decoded { samples: 960 });
        assert!(out.iter().all(|&s| s == 70));
        assert_eq!(neteq.carry_samples(), 640);
        let idx_after_decode = neteq.next_idx();

        let o2 = neteq.pop_frame(&mut out).expect("tick 2");
        assert_eq!(o2, PopOutcome::Carry);
        assert!(out.iter().all(|&s| s == 71));
        assert_eq!(neteq.next_idx(), idx_after_decode);

        let o3 = neteq.pop_frame(&mut out).expect("tick 3");
        assert_eq!(o3, PopOutcome::Carry);
        assert!(out.iter().all(|&s| s == 72));
        assert_eq!(neteq.carry_samples(), 0);
        assert_eq!(neteq.next_idx(), idx_after_decode);

        let o4 = neteq.pop_frame(&mut out).expect("tick 4");
        assert_eq!(o4, PopOutcome::Decoded { samples: 320 });
        assert!(out.iter().all(|&s| s == 80));
    }

    #[test]
    fn neteq_decodes_40ms_packet_via_carry_pcm() {
        let mut neteq = NetEq::new(
            FakeOpusDecoder::new(),
            NetEqConfig {
                max_depth: 10,
                min_delay_packets: 1,
            },
        );
        neteq.push(1, vec![5, 2]);
        let mut out = [0i16; FRAME_SAMPLES];

        assert_eq!(
            neteq.pop_frame(&mut out).expect("tick 1"),
            PopOutcome::Decoded { samples: 640 }
        );
        assert!(out.iter().all(|&s| s == 50));
        assert_eq!(neteq.carry_samples(), 320);

        assert_eq!(
            neteq.pop_frame(&mut out).expect("tick 2"),
            PopOutcome::Carry
        );
        assert!(out.iter().all(|&s| s == 51));
        assert_eq!(neteq.carry_samples(), 0);
    }

    #[test]
    fn neteq_overflow_pruning_advances_next_idx_to_new_oldest_key() {
        let mut neteq = NetEq::new(
            FakeOpusDecoder::new(),
            NetEqConfig {
                max_depth: 3,
                min_delay_packets: 1,
            },
        );
        for seq in 1..=5u16 {
            neteq.push(seq, vec![seq as u8, 1]);
        }
        assert_eq!(neteq.queued_packets(), 3);
        assert_eq!(neteq.next_idx(), Some((1u64 << 16) + 3));

        let mut out = [0i16; FRAME_SAMPLES];
        let o = neteq.pop_frame(&mut out).expect("pop oldest surviving");
        assert_eq!(o, PopOutcome::Decoded { samples: 320 });
        assert!(out.iter().all(|&s| s == 30));
    }

    #[test]
    fn neteq_single_packet_hole_invokes_decode_fec_then_decodes_next_normally() {
        let mut neteq = NetEq::new(
            FakeOpusDecoder::new(),
            NetEqConfig {
                max_depth: 10,
                min_delay_packets: 2,
            },
        );
        neteq.push(10, vec![1, 1]);
        neteq.push(12, vec![3, 1]);

        let mut out = [0i16; FRAME_SAMPLES];
        assert_eq!(
            neteq.pop_frame(&mut out).expect("seq 10"),
            PopOutcome::Decoded { samples: 320 }
        );
        assert!(out.iter().all(|&s| s == 10));

        assert_eq!(
            neteq.pop_frame(&mut out).expect("seq 11 FEC"),
            PopOutcome::FecRecovered
        );
        assert!(out.iter().all(|&s| s == 103));
        assert!(neteq.decoder.calls.last().unwrap().decode_fec);
        assert_eq!(neteq.decoder.calls.last().unwrap().buf_len, FRAME_SAMPLES);

        assert_eq!(
            neteq.pop_frame(&mut out).expect("seq 12 normal"),
            PopOutcome::Decoded { samples: 320 }
        );
        assert!(out.iter().all(|&s| s == 30));
        assert!(!neteq.decoder.calls.last().unwrap().decode_fec);
    }

    #[test]
    fn neteq_handles_u16_wraparound_and_plc_starvation_reset() {
        let mut neteq = NetEq::new(
            FakeOpusDecoder::new(),
            NetEqConfig {
                max_depth: 10,
                min_delay_packets: 2,
            },
        );
        neteq.push(65534, vec![1, 1]);
        let mut out = [0i16; FRAME_SAMPLES];
        assert_eq!(
            neteq.pop_frame(&mut out).expect("pre-buffering"),
            PopOutcome::Buffering
        );

        neteq.push(65535, vec![2, 1]);
        neteq.push(0, vec![3, 1]);
        neteq.push(1, vec![4, 1]);

        for expected_tag in [10i16, 20, 30, 40] {
            assert_eq!(
                neteq.pop_frame(&mut out).expect("pop"),
                PopOutcome::Decoded { samples: 320 }
            );
            assert!(out.iter().all(|&s| s == expected_tag));
        }

        for _ in 0..5 {
            assert_eq!(neteq.pop_frame(&mut out).expect("plc"), PopOutcome::Plc);
        }
        assert_eq!(
            neteq.pop_frame(&mut out).expect("re-buffering"),
            PopOutcome::Buffering
        );
    }

    #[cfg(alolite_call_native)]
    #[test]
    fn neteq_with_libopus_handles_60ms_carry_and_single_packet_fec() {
        use super::super::opus_codec::{LibOpusDecoder, LibOpusEncoder, OpusEncoderBackend};

        let mut enc = LibOpusEncoder::new(24_000).expect("encoder");
        let dec = LibOpusDecoder::new().expect("decoder");
        let mut neteq = NetEq::new(
            dec,
            NetEqConfig {
                max_depth: 10,
                min_delay_packets: 2,
            },
        );

        let tone = |len: usize| -> Vec<i16> {
            (0..len)
                .map(|i| ((i as f32 * 0.2).sin() * 6_000.0) as i16)
                .collect()
        };

        let mut pkt0 = vec![0u8; 1500];
        let n0 = enc.encode(&tone(960), &mut pkt0).expect("encode 60ms");
        pkt0.truncate(n0);

        let mut pkt1 = vec![0u8; 1500];
        let n1 = enc.encode(&tone(320), &mut pkt1).expect("encode 20ms");
        pkt1.truncate(n1);

        let mut pkt2 = vec![0u8; 1500];
        let n2 = enc.encode(&tone(320), &mut pkt2).expect("encode 20ms");
        pkt2.truncate(n2);

        neteq.push(0, pkt0);
        neteq.push(2, pkt2);

        let mut out = [0i16; FRAME_SAMPLES];
        assert_eq!(
            neteq.pop_frame(&mut out).expect("seq 0"),
            PopOutcome::Decoded { samples: 960 }
        );
        assert_eq!(
            neteq.pop_frame(&mut out).expect("carry 1"),
            PopOutcome::Carry
        );
        assert_eq!(
            neteq.pop_frame(&mut out).expect("carry 2"),
            PopOutcome::Carry
        );
        assert_eq!(
            neteq.pop_frame(&mut out).expect("seq 1 FEC"),
            PopOutcome::FecRecovered
        );
        assert_eq!(
            neteq.pop_frame(&mut out).expect("seq 2"),
            PopOutcome::Decoded { samples: 320 }
        );
    }

    #[test]
    fn sustained_burst_triggers_gradual_delay_shedding_without_starving_playout() {
        let mut neteq = NetEq::new(FakeOpusDecoder::new(), NetEqConfig::default());
        let mut out = [0i16; FRAME_SAMPLES];

        // Simulate a burst of 7 packets (140 ms backlog >= high-water 5).
        for seq in 1u16..=7 {
            neteq.push(seq, vec![seq as u8, 1]);
        }

        // Feed steady 1-in / 1-out for 10 ticks so backlog stays high until shedding kicks in.
        for next_seq in 8u16..18 {
            let outcome = neteq.pop_frame(&mut out).unwrap();
            assert!(matches!(outcome, PopOutcome::Decoded { .. }));
            neteq.push(next_seq, vec![next_seq as u8, 1]);
        }

        assert!(
            neteq.shed_packets() > 0,
            "expected sustained backlog to shed excess packets"
        );
        assert!(
            neteq.queued_packets() <= 5,
            "expected queue depth to converge down after shedding, got {}",
            neteq.queued_packets()
        );
    }

    #[test]
    fn normal_jitter_below_high_water_never_sheds_packets() {
        let mut neteq = NetEq::new(FakeOpusDecoder::new(), NetEqConfig::default());
        let mut out = [0i16; FRAME_SAMPLES];

        for seq in 1u16..=3 {
            neteq.push(seq, vec![seq as u8, 1]);
        }
        for seq in 4u16..=15 {
            let outcome = neteq.pop_frame(&mut out).unwrap();
            assert!(matches!(outcome, PopOutcome::Decoded { .. }));
            neteq.push(seq, vec![seq as u8, 1]);
        }

        assert_eq!(neteq.shed_packets(), 0);
    }
}
