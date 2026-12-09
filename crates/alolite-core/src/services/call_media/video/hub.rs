//! UI-agnostic binary video frame hub separating coalesced YUV mailboxes from
//! bounded H.264 Annex-B passthrough queues (`ADR-0017`, `INV-3`, `INV-9`).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};

use tokio::sync::{mpsc, watch};

use super::constants::VIDEO_HUB_H264_QUEUE_CAP;
use super::types::{
    encode_video_wire_frame, VideoFrame, VideoPixelFormat, VideoWireFormat, VideoWireHeader,
    VideoWireStream,
};

/// Active subscription handle owned by a single desktop IPC forwarder task.
pub struct VideoFrameSubscription {
    pub local_yuv: watch::Receiver<Option<Arc<Vec<u8>>>>,
    pub remote_yuv: watch::Receiver<Option<Arc<Vec<u8>>>>,
    pub remote_h264: mpsc::Receiver<Vec<u8>>,
    pub generation: u64,
}

/// Snapshot of binary video frame hub counters for `call_debug` diagnostics.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VideoHubStats {
    pub yuv_coalesced: u64,
    pub h264_resyncs: u64,
    pub h264_passthrough: bool,
}

/// Pure-Rust binary video frame hub owned by `CallManager` outside its state mutex (`INV-9`).
pub struct VideoFrameHub {
    local_yuv_tx: watch::Sender<Option<Arc<Vec<u8>>>>,
    remote_yuv_tx: watch::Sender<Option<Arc<Vec<u8>>>>,
    // Sync mutex guards subscriber channel swap; publish_remote_h264 only clones the Sender handle and never blocks on I/O.
    h264_tx: StdMutex<Option<mpsc::Sender<Vec<u8>>>>,
    h264_passthrough: AtomicBool,
    awaiting_idr: AtomicBool,
    pli_requested: AtomicBool,
    generation: AtomicU64,
    yuv_coalesced: AtomicU64,
    h264_resyncs: AtomicU64,
}

impl Default for VideoFrameHub {
    fn default() -> Self {
        Self::new()
    }
}

impl VideoFrameHub {
    #[must_use]
    pub fn new() -> Self {
        let (local_yuv_tx, _) = watch::channel(None);
        let (remote_yuv_tx, _) = watch::channel(None);
        Self {
            local_yuv_tx,
            remote_yuv_tx,
            h264_tx: StdMutex::new(None),
            h264_passthrough: AtomicBool::new(false),
            awaiting_idr: AtomicBool::new(true),
            pli_requested: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            yuv_coalesced: AtomicU64::new(0),
            h264_resyncs: AtomicU64::new(0),
        }
    }

    /// Creates a new single-owner subscription, replacing any prior subscriber.
    #[must_use]
    pub fn subscribe(&self, prefer_h264_passthrough: bool) -> VideoFrameSubscription {
        let gen = self
            .generation
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        let (h264_tx, h264_rx) = mpsc::channel(VIDEO_HUB_H264_QUEUE_CAP);
        {
            let mut g = self.h264_tx.lock().unwrap_or_else(|e| e.into_inner());
            *g = Some(h264_tx);
        }
        self.set_h264_passthrough(prefer_h264_passthrough);
        VideoFrameSubscription {
            local_yuv: self.local_yuv_tx.subscribe(),
            remote_yuv: self.remote_yuv_tx.subscribe(),
            remote_h264: h264_rx,
            generation: gen,
        }
    }

    /// Returns whether `generation` is still the active subscriber.
    #[must_use]
    pub fn is_current_generation(&self, generation: u64) -> bool {
        self.generation.load(Ordering::Acquire) == generation
    }

    /// Switches remote delivery between H.264 Annex-B passthrough (WebCodecs) and Rust YUV decode.
    pub fn set_h264_passthrough(&self, enabled: bool) {
        self.h264_passthrough.store(enabled, Ordering::Release);
        self.awaiting_idr.store(true, Ordering::Release);
        if enabled {
            self.pli_requested.store(true, Ordering::Release);
        }
    }

    #[must_use]
    pub fn is_h264_passthrough(&self) -> bool {
        self.h264_passthrough.load(Ordering::Acquire)
    }

    /// Consumes a pending PLI request triggered by late subscribe or H.264 queue overflow.
    #[must_use]
    pub fn take_pli_request(&self) -> bool {
        self.pli_requested.swap(false, Ordering::AcqRel)
    }

    /// Clears cached YUV slots and resets IDR gating on call start/end.
    pub fn reset(&self) {
        self.awaiting_idr.store(true, Ordering::Release);
        self.local_yuv_tx.send_replace(None);
        self.remote_yuv_tx.send_replace(None);
    }

    #[must_use]
    pub fn stats(&self) -> VideoHubStats {
        VideoHubStats {
            yuv_coalesced: self.yuv_coalesced.load(Ordering::Relaxed),
            h264_resyncs: self.h264_resyncs.load(Ordering::Relaxed),
            h264_passthrough: self.is_h264_passthrough(),
        }
    }

    /// Publishes a raw YUV (`I420` or `NV12`) frame into the 1-slot latest-frame mailbox.
    pub fn publish_yuv(&self, is_local: bool, frame: &VideoFrame) -> bool {
        let Ok(width) = u16::try_from(frame.width) else {
            return false;
        };
        let Ok(height) = u16::try_from(frame.height) else {
            return false;
        };
        let format = match frame.format {
            VideoPixelFormat::I420 => VideoWireFormat::I420,
            VideoPixelFormat::Nv12 => VideoWireFormat::Nv12,
        };
        let header = VideoWireHeader {
            stream: if is_local {
                VideoWireStream::Local
            } else {
                VideoWireStream::Remote
            },
            format,
            is_keyframe: true,
            width,
            height,
            timestamp_ms: frame.timestamp_ms as u32,
        };
        let Some(encoded) = encode_video_wire_frame(header, &frame.data) else {
            return false;
        };
        let tx = if is_local {
            &self.local_yuv_tx
        } else {
            &self.remote_yuv_tx
        };
        if tx.receiver_count() > 0 && tx.borrow().is_some() {
            self.yuv_coalesced.fetch_add(1, Ordering::Relaxed);
        }
        tx.send_replace(Some(Arc::new(encoded)));
        true
    }

    /// Publishes an assembled remote H.264 Annex-B access unit for WebCodecs decoding.
    ///
    /// Never emits orphan delta frames after a late subscribe or queue overflow; instead
    /// holds until an IDR arrives and signals a PLI request.
    pub fn publish_remote_h264(
        &self,
        annex_b: &[u8],
        is_keyframe: bool,
        width: u32,
        height: u32,
        timestamp_ms: u32,
    ) -> bool {
        if self.awaiting_idr.load(Ordering::Acquire) && !is_keyframe {
            return false;
        }

        let header = VideoWireHeader {
            stream: VideoWireStream::Remote,
            format: VideoWireFormat::H264AnnexB,
            is_keyframe,
            width: u16::try_from(width).unwrap_or(0),
            height: u16::try_from(height).unwrap_or(0),
            timestamp_ms,
        };
        let Some(encoded) = encode_video_wire_frame(header, annex_b) else {
            return false;
        };

        let tx_opt = {
            let g = self.h264_tx.lock().unwrap_or_else(|e| e.into_inner());
            g.clone()
        };
        let Some(tx) = tx_opt else {
            return false;
        };

        match tx.try_send(encoded) {
            Ok(()) => {
                if is_keyframe {
                    self.awaiting_idr.store(false, Ordering::Release);
                }
                true
            }
            Err(mpsc::error::TrySendError::Full(_)) => {
                self.awaiting_idr.store(true, Ordering::Release);
                self.pli_requested.store(true, Ordering::Release);
                self.h264_resyncs.fetch_add(1, Ordering::Relaxed);
                false
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {
                self.awaiting_idr.store(true, Ordering::Release);
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_header_roundtrips_and_rejects_invalid_payloads() {
        let frame = VideoFrame {
            width: 4,
            height: 2,
            format: VideoPixelFormat::Nv12,
            data: vec![16u8; 12],
            timestamp_ms: 1234,
        };
        let hdr = VideoWireHeader {
            stream: VideoWireStream::Local,
            format: VideoWireFormat::Nv12,
            is_keyframe: true,
            width: 4,
            height: 2,
            timestamp_ms: 1234,
        };
        let encoded = encode_video_wire_frame(hdr, &frame.data).expect("valid wire frame");
        let (decoded, payload) = VideoWireHeader::decode(&encoded).expect("valid decode");
        assert_eq!(decoded, hdr);
        assert_eq!(payload, frame.data.as_slice());

        // Reject truncated payload
        assert!(VideoWireHeader::decode(&encoded[..encoded.len() - 1]).is_none());
        // Reject odd dimensions
        let bad_hdr = VideoWireHeader { width: 3, ..hdr };
        assert!(encode_video_wire_frame(bad_hdr, &frame.data).is_none());
        // Reject oversized YUV dimensions and oversized H.264 payloads
        let oversized_yuv = VideoWireHeader {
            width: (crate::services::call_media::video::constants::MAX_VIDEO_FRAME_DIM + 2) as u16,
            ..hdr
        };
        assert!(encode_video_wire_frame(oversized_yuv, &[0u8; 24]).is_none());
        let h264_hdr = VideoWireHeader {
            stream: VideoWireStream::Remote,
            format: VideoWireFormat::H264AnnexB,
            is_keyframe: true,
            width: 1280,
            height: 720,
            timestamp_ms: 0,
        };
        let oversized_h264 =
            vec![0u8; crate::services::call_media::video::constants::MAX_VIDEO_WIRE_H264_BYTES + 1];
        assert!(encode_video_wire_frame(h264_hdr, &oversized_h264).is_none());
    }

    #[test]
    fn yuv_mailbox_coalesces_rapid_frames_without_unbounded_growth() {
        let hub = VideoFrameHub::new();
        let mut sub = hub.subscribe(false);

        for idx in 0..100u64 {
            let frame = VideoFrame {
                width: 4,
                height: 2,
                format: VideoPixelFormat::I420,
                data: vec![idx as u8; 12],
                timestamp_ms: idx,
            };
            assert!(hub.publish_yuv(true, &frame));
        }

        let latest = sub
            .local_yuv
            .borrow_and_update()
            .clone()
            .expect("latest frame present");
        let (hdr, payload) = VideoWireHeader::decode(&latest).expect("valid frame");
        assert_eq!(hdr.timestamp_ms, 99);
        assert_eq!(payload[0], 99);
        assert!(hub.stats().yuv_coalesced >= 99);
    }

    #[test]
    fn h264_passthrough_gates_on_idr_and_resyncs_on_overflow() {
        let hub = VideoFrameHub::new();
        let mut sub = hub.subscribe(true);
        assert!(hub.take_pli_request());

        let p_nal = [0, 0, 0, 1, 0x41, 0x9a];
        let idr_nal = [0, 0, 0, 1, 0x67, 0x42, 0x00, 0x1f, 0, 0, 0, 1, 0x65, 0x88];

        // Orphan P-frame before first IDR is dropped.
        assert!(!hub.publish_remote_h264(&p_nal, false, 1280, 720, 1));
        // First IDR unlocks the stream.
        assert!(hub.publish_remote_h264(&idr_nal, true, 1280, 720, 2));

        // Fill the bounded queue until overflow.
        let mut overflowed = false;
        for ts in 3..=(VIDEO_HUB_H264_QUEUE_CAP as u32 + 10) {
            if !hub.publish_remote_h264(&p_nal, false, 1280, 720, ts) {
                overflowed = true;
                break;
            }
        }
        assert!(overflowed);
        assert!(hub.take_pli_request());
        assert_eq!(hub.stats().h264_resyncs, 1);

        // Drain queue, then verify P-frame is still blocked until a fresh IDR arrives.
        while sub.remote_h264.try_recv().is_ok() {}
        assert!(!hub.publish_remote_h264(&p_nal, false, 1280, 720, 100));
        assert!(hub.publish_remote_h264(&idr_nal, true, 1280, 720, 101));
    }
}
