//! Non-blocking token-bucket RTP pacer for video packet bursts.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use super::constants::{MAX_PACER_CATCH_UP_MS, MAX_PACER_FRAGMENTS};

#[derive(Debug, Clone)]
struct QueuedPacket<T> {
    packet: T,
    wire_bytes: usize,
}

/// Non-blocking token-bucket pacer that spreads fragmented video RTP packets at the
/// configured target bitrate so keyframe bursts do not overflow NAT/relay buffers.
#[derive(Debug)]
pub struct RtpPacer<T> {
    queue: VecDeque<QueuedPacket<T>>,
    target_bitrate_bps: u32,
    tokens_bytes: f64,
    last_refill: Instant,
    max_catch_up: Duration,
    max_queue_packets: usize,
    paced_packets: u64,
    dropped_packets: u64,
}

impl<T> RtpPacer<T> {
    #[must_use]
    pub fn new(target_bitrate_bps: u32, now: Instant) -> Self {
        let bitrate = target_bitrate_bps.max(100_000);
        let max_catch_up = Duration::from_millis(MAX_PACER_CATCH_UP_MS);
        let initial_tokens = Self::max_tokens_for(bitrate, max_catch_up);
        Self {
            queue: VecDeque::new(),
            target_bitrate_bps: bitrate,
            tokens_bytes: initial_tokens,
            last_refill: now,
            max_catch_up,
            max_queue_packets: MAX_PACER_FRAGMENTS,
            paced_packets: 0,
            dropped_packets: 0,
        }
    }

    fn bytes_per_sec(bitrate_bps: u32) -> f64 {
        f64::from(bitrate_bps.max(100_000)) / 8.0
    }

    fn max_tokens_for(bitrate_bps: u32, max_catch_up: Duration) -> f64 {
        (Self::bytes_per_sec(bitrate_bps) * max_catch_up.as_secs_f64()).max(1_500.0)
    }

    pub fn set_bitrate_bps(&mut self, bitrate_bps: u32) {
        self.target_bitrate_bps = bitrate_bps.max(100_000);
        let cap = Self::max_tokens_for(self.target_bitrate_bps, self.max_catch_up);
        if self.tokens_bytes > cap {
            self.tokens_bytes = cap;
        }
    }

    #[must_use]
    pub fn target_bitrate_bps(&self) -> u32 {
        self.target_bitrate_bps
    }

    #[must_use]
    pub fn queued_len(&self) -> usize {
        self.queue.len()
    }

    #[must_use]
    pub fn paced_packets(&self) -> u64 {
        self.paced_packets
    }

    #[must_use]
    pub fn dropped_packets(&self) -> u64 {
        self.dropped_packets
    }

    /// Enqueues fragmented packets for a single encoded frame, enforcing `MAX_PACER_FRAGMENTS`.
    pub fn enqueue_frame<I>(&mut self, packets: I, now: Instant)
    where
        I: IntoIterator<Item = (T, usize)>,
    {
        self.refill(now);
        let mut added = 0usize;
        for (packet, wire_bytes) in packets {
            if added >= MAX_PACER_FRAGMENTS {
                self.dropped_packets = self.dropped_packets.saturating_add(1);
                continue;
            }
            while self.queue.len() >= self.max_queue_packets {
                self.queue.pop_front();
                self.dropped_packets = self.dropped_packets.saturating_add(1);
            }
            self.queue.push_back(QueuedPacket {
                packet,
                wire_bytes: wire_bytes.max(1),
            });
            added += 1;
        }
    }

    /// Drains all packets currently permitted by the token bucket at `now`.
    pub fn poll_ready(&mut self, now: Instant) -> Vec<T> {
        self.refill(now);
        let mut ready = Vec::new();
        while let Some(front) = self.queue.front() {
            let cost = front.wire_bytes as f64;
            if self.tokens_bytes >= cost {
                self.tokens_bytes -= cost;
                if let Some(item) = self.queue.pop_front() {
                    ready.push(item.packet);
                    self.paced_packets = self.paced_packets.saturating_add(1);
                }
            } else {
                break;
            }
        }
        ready
    }

    /// Returns the next `Instant` when the head packet will have enough tokens to transmit.
    #[must_use]
    pub fn next_wake_at(&self, now: Instant) -> Option<Instant> {
        let front = self.queue.front()?;
        let elapsed = now.saturating_duration_since(self.last_refill);
        let rate = Self::bytes_per_sec(self.target_bitrate_bps);
        let cap = Self::max_tokens_for(self.target_bitrate_bps, self.max_catch_up);
        let projected = (self.tokens_bytes + elapsed.as_secs_f64() * rate).min(cap);
        let deficit = (front.wire_bytes as f64) - projected;
        if deficit <= 0.0 {
            return Some(now);
        }
        let wait_secs = (deficit / rate).max(0.0005);
        Some(now + Duration::from_secs_f64(wait_secs))
    }

    pub fn clear(&mut self) {
        self.queue.clear();
    }

    fn refill(&mut self, now: Instant) {
        if now <= self.last_refill {
            return;
        }
        let elapsed = now.duration_since(self.last_refill).min(self.max_catch_up);
        self.last_refill = now;
        let rate = Self::bytes_per_sec(self.target_bitrate_bps);
        let cap = Self::max_tokens_for(self.target_bitrate_bps, self.max_catch_up);
        self.tokens_bytes = (self.tokens_bytes + elapsed.as_secs_f64() * rate).min(cap);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spreads_100kb_idr_burst_at_target_bitrate() {
        let start = Instant::now();
        // 4 Mbps = 500 KB/s; 100 ms catch-up cap = 50 KB initial burst.
        let mut pacer = RtpPacer::new(4_000_000, start);
        let packets: Vec<(usize, usize)> = (0..100).map(|idx| (idx, 1_000)).collect();
        pacer.enqueue_frame(packets, start);

        let first_batch = pacer.poll_ready(start);
        assert_eq!(first_batch.len(), 50);
        assert_eq!(pacer.queued_len(), 50);

        let after_50ms = start + Duration::from_millis(50);
        let second_batch = pacer.poll_ready(after_50ms);
        assert_eq!(second_batch.len(), 25);
        assert_eq!(pacer.queued_len(), 25);

        let after_100ms = start + Duration::from_millis(100);
        let third_batch = pacer.poll_ready(after_100ms);
        assert_eq!(third_batch.len(), 25);
        assert_eq!(pacer.queued_len(), 0);
        assert_eq!(pacer.paced_packets(), 100);
        assert_eq!(pacer.dropped_packets(), 0);
    }

    #[test]
    fn clamps_catch_up_window_after_idle_period() {
        let start = Instant::now();
        let mut pacer = RtpPacer::new(1_000_000, start);
        // Idle for 10 seconds must still cap tokens at 100 ms (12.5 KB).
        let later = start + Duration::from_secs(10);
        let packets: Vec<(usize, usize)> = (0..30).map(|idx| (idx, 1_000)).collect();
        pacer.enqueue_frame(packets, later);

        let batch = pacer.poll_ready(later);
        assert_eq!(batch.len(), 12);
        assert!(pacer.next_wake_at(later).is_some());
    }

    #[test]
    fn enforces_max_fragments_cap_without_unbounded_growth() {
        let start = Instant::now();
        let mut pacer = RtpPacer::new(4_000_000, start);
        let packets: Vec<(usize, usize)> = (0..MAX_PACER_FRAGMENTS + 25)
            .map(|idx| (idx, 1_000))
            .collect();
        pacer.enqueue_frame(packets, start);
        assert_eq!(pacer.queued_len(), MAX_PACER_FRAGMENTS);
        assert_eq!(pacer.dropped_packets(), 25);
    }
}
