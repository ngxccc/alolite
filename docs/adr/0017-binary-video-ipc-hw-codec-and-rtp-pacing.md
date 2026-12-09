---
status: Accepted
date: 2026-12-09
deciders: ngxccc
---

# 17. Binary Video IPC Channel, Hardware MFT Codec, Worker Isolation, and RTP Pacing

## Context

AloLite's initial video call pipeline (`#198`) transported every video frame by converting `I420` to `RGBA` on CPU, Base64-encoding the full frame into a JSON `CoreEventDto::CallVideoFrame` event, storing it in Zustand (`useCallStore`), and calling `window.atob` + `CanvasRenderingContext2D.putImageData` inside React `useEffect`. At 720p30+ (and upcoming 1080p60/4K60 screen sharing), this path saturates IPC serialization, React/Zustand reconciliation, and CPU bandwidth.

Simultaneously, the Rust call media loop ran synchronous H.264 encode/decode directly inside the 20 ms Opus `tokio::select!` task, blasted IDR keyframes back-to-back without network pacing, used OpenH264 `SEncParamBase` single-threaded defaults, and defaulted Windows Media Foundation to software `CMSH264EncoderMFT` with unnecessary `NV12 -> I420 -> NV12` round-trips.

- **Target Modules**: `crates/alolite-core/src/services/call_media/{video,engine,c_openh264.cpp}`, `crates/alolite-core/src/core/{events,ipc,engine/call,engine/dispatch}.rs`, `crates/alolite-desktop/src/{commands,notifications,main}.rs`, `apps/desktop/src/{shared/api/ipc.ts,shared/commands/call.ts,stores,features/call}`

## Decision

1. **Binary Tauri v2 `Channel` exception to ADR-0010 (`subscribe_call_video_stream`)**:
   - Delete `CoreEvent::CallVideoFrame`, `CoreEventDto::CallVideoFrame`, `i420_to_rgba`, and Zustand frame-byte storage in the same wave (no compatibility shims).
   - Introduce a pure-Rust `VideoFrameHub` in `alolite-core` (stored outside the `CallManager::state` mutex to preserve `INV-9`) that exposes latest-frame `tokio::sync::watch` mailboxes for `I420`/`NV12` streams and a bounded `mpsc` queue (`cap = 24`) for remote H.264 Annex-B passthrough.
   - `alolite-desktop` bridges `VideoFrameHub` to the WebView over a single Tauri v2 `Channel<InvokeResponseBody::Raw(Vec<u8>)>` using a 16-byte little-endian header (`magic = "AV"`, `version = 1`, `stream`, `format`, `flags`, `width`, `height`, `timestamp_ms`, `reserved`).
   - `useCallStore` keeps only edge-triggered `hasRemoteVideo` / `hasLocalVideo` booleans; `VideoCallPip` renders frames imperatively onto always-mounted canvases with zero per-frame React re-renders.

2. **WebCodecs H.264 passthrough with GPU WebGL2 YUV shader and runtime fallback (extending ADR-0005 / ADR-0008)**:
   - On subscription, `VideoCallPip` probes `VideoDecoder.isConfigSupported({ codec: "avc1.42001f", optimizeForLatency: true })`. When supported, Rust forwards remote H.264 Annex-B access units directly (dropping overflow until the next IDR and triggering a PLI so orphan P-frames are never emitted).
   - `WebCodecsH264Decoder` extracts `avc1.PPCCLL` from SPS NALUs, gates until IDR, guarantees `VideoFrame.close()` in `finally`, and dispatches `CoreCommand::SetCallVideoPassthrough { enabled: false }` on any runtime decode error so Rust seamlessly falls back to local decode + YUV delivery.
   - `WebGlYuvRenderer` renders `I420` (`3x R8`), `NV12` (`R8 + RG8`), and WebCodecs `VideoFrame` (`RGBA`) on the same WebGL2 context (using `texSubImage2D` for steady-state YUV uploads and `texImage2D` for `VideoFrame`), eliminating CPU color conversion and HTMLCanvas context-type conflicts.

3. **Hardware MFT, native `NV12`, OpenH264 `SEncParamExt`, worker isolation, and `RtpPacer`**:
   - Windows `MfH264Encoder` enumerates hardware MFTs via `MFTEnumEx(MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER)` with `MF_TRANSFORM_ASYNC_UNLOCK` and `IMFMediaEventGenerator`, falling back to synchronous `CMSH264EncoderMFT`, configures `ICodecAPI` (`AVLowLatencyMode`, `AVEncMPVDefaultBPictureCount = 0`, `PeakConstrainedVBR`, dynamic `set_bitrate`), and accepts `NV12` natively.
   - Windows `MfH264Decoder` and `MfCameraCapture` prefer `NV12` with `MF_MT_DEFAULT_STRIDE` stride-aware unpacking.
   - OpenH264 fallback upgrades from `SEncParamBase` to `SEncParamExt` (`RC_BITRATE_MODE`, `1.5x` max bitrate, 120-frame intra period, 2 threads, frame skip enabled).
   - Video encode and decode move off the 20 ms Opus `tokio::select!` task onto dedicated `alolite-video-enc` and `alolite-video-dec` threads registered with `teardown::track_thread()`.
   - Outgoing video RTP packets flow through a non-blocking token-bucket `RtpPacer` (`MAX_CATCH_UP = 100 ms`, `MAX_PACER_FRAGMENTS = 2048`) with a bitrate ladder scaling to 1080p60/4K60 (`1.5x` 60 fps factor, 20 Mbps cap), 5 s periodic IDR cadence, and 500 ms RX PLI cooldown.
   - macOS VideoToolbox FFI is explicitly deferred until a macOS CI runner exists in `.github/workflows/ci.yml`.

## Consequences

- **Positive**: Eliminates Base64/JSON serialization, Zustand churn, and CPU YUV-to-RGBA conversion; protects 20 ms Opus audio from video codec latency spikes; prevents IDR micro-bursts from causing UDP packet loss; enables hardware H.264 encode/decode on Windows and WebCodecs hardware decode in WebView.
- **Trade-offs**: Adds a dedicated binary IPC framing contract (`video-wire.ts` <-> `video/types.rs`) that must stay synchronized via unit tests; requires `SetCallVideoPassthrough` runtime negotiation to handle WebView environments where WebCodecs probes true but fails at decode time.
