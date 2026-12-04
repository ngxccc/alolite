# ZaloCall Architecture, Local IPC, Group SFU & Media Pipeline

Domain: `zalocall-media`
Last verified: 2026-12-04
Status: Reference
Evidence tags: **[O]** Observed directly in static artifact inspection (metadata, strings, linked frameworks, INI schemas), **[I]** Inferred from cross-referencing independent components (not live-captured), **[U]** Unverified at runtime.

> **Clean-Room Compliance Notice (`docs/standards/compliance-and-ip.md`):** This document records only behavioral contracts, local IPC message schemas, configuration keys, state machines, SRTP profiles, codec capabilities, and OS capture boundaries. No disassembly dumps, memory addresses, binary hashes, or proprietary code are included.

---

## 1. Call Deployment Models & Trust Boundaries [O, I]

| Mode                | Media Topology                                             | Observed Behavioral Contract                                       | Evidence |
| :------------------ | :--------------------------------------------------------- | :----------------------------------------------------------------- | :------- |
| 1-1 Call            | Direct P2P or Relay (`rtpServer` / `rtcpAddress`)          | Separate RTP/RTCP endpoints, `p2pAddress`, relay fallback          | [O, I]   |
| Group SFU Simulcast | SFU distribution; multiple quality layers per sender       | Simulcast config, keyframe requests, per-member quality state      | [O, I]   |
| Group SVC           | SFU distribution; spatial/temporal layered software encode | SVC config, OpenH264 SVC encoder path                              | [O, I]   |
| Group MCU           | Server-mixed stream                                        | Mode name present in config keys; runtime selection unverified     | [U]      |
| Screen Share        | Dedicated media stream (`shareScreenId`)                   | At most one active sharer per group call; requires video call mode | [O]      |

### Trust Boundaries

- **Controller App <-> Call Process**: Passes session identity, user profile, call commands, device lists, and state updates over a local encrypted IPC channel.
- **Endpoints <-> Media Relay / SFU**: RTP/RTCP protected with SRTP/SRTCP. For SFU group calls, the SFU forwards/distributes media streams; true E2EE across group media is not established [U].

---

## 2. Process Lifecycle & Local IPC Contract [O, I]

### 2.1 Channel Setup & Framing

- **Channel Identifier**: 3-part `;`-delimited string (two directional pipe/socket names plus connection/session identifier; values with != 3 parts are rejected with `"wrong ipcId"`).
- **Platform Transport**:
  - **Windows**: Named pipes (paired send/receive pipes; `"no send pipe"`, `"no recv pipe"`).
  - **Darwin**: `AF_UNIX` stream sockets (65,535-byte max read chunk, null-terminated framing, `"connect socket sender fail"`).
- **Payload Protection [O]**: Hex-encoded `AES-128-CBC` ciphertext (`32` bytes key+IV material: 16-byte key, 16-byte IV; ciphertext length must be a multiple of 16 bytes), followed by application-level `"ack"` confirmation. Key derivation source, exact padding variant, and replay protection remain unverified [U].

### 2.2 Observed IPC Commands

| Command                                             | Direction          | Primary Fields                                                                                | Purpose                                                                             |
| :-------------------------------------------------- | :----------------- | :-------------------------------------------------------------------------------------------- | :---------------------------------------------------------------------------------- |
| `native-ready`                                      | Call -> Controller | `type: "update"`                                                                              | Signals local IPC channels are open                                                 |
| `init`                                              | Controller -> Call | Base dir, user info, session, advanced options, devices, language, permission flags           | Bootstraps call UI and media config                                                 |
| `makeCall`                                          | Controller -> Call | `partnerId`, `callId`, `callType`, `sessionId`                                                | Initiates outgoing call                                                             |
| `endCall`                                           | Bidirectional      | `callId`, `reason`, `toId`                                                                    | Terminates active call                                                              |
| `listDevice` / `getListDevice` / `updateListDevice` | Bidirectional      | Device descriptors                                                                            | Refreshes and synchronizes camera/mic/speaker lists                                 |
| `checkDevice`                                       | Controller -> Call | Device probe request                                                                          | Validates device availability and permissions                                       |
| `updateCallState` [I]                               | Call -> Controller | `state`: `"free"` or `"incall"`, `callState`                                                  | Synchronizes call lock/activity state (inferred from `sendUpdateCallState` handler) |
| `ringRingCall` [I]                                  | Call -> Controller | Partner info, `callId`                                                                        | Triggers ringing / wake notification (inferred from `sendRingRingCall` handler)     |
| `show` / `hide` / `exit`                            | Bidirectional      | `error`, `extendData`                                                                         | Controls call window visibility and shutdown                                        |
| `updateLang` / `updateLocal` / `advancedOptions`    | Controller -> Call | Locale code, local profile, runtime flags                                                     | Updates UI locale, user metadata, and tuning flags                                  |
| Screen share signals                                | Bidirectional      | `shareScreenId`, `hostCall`, `callId`, `status`, `userId`, `audioState`, `videoState`, `data` | Toggles and synchronizes screen sharing                                             |
| Group signals                                       | Bidirectional      | `hostCall`, `groupId`, `partnerInfo`, `failedId`, `noise`, `interval`                         | Synchronizes room membership and host moderation                                    |

---

## 3. Configuration Schema (`zalocall_config.ini`) [O]

Loaded via Qt INI settings from `<base_dir>/zalocall_config.ini`.

| Category                   | Representative Keys                                                                                                                                                                                                                                                                                                                    | Purpose                                                             |
| :------------------------- | :------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | :------------------------------------------------------------------ |
| Network & Server Selection | `supportIPv4`, `preferIPv6`, `supportTCP`, `tcpServers`, `forceTCP`, `fallbackServers`, `selectedServerNum`, `maxSwitchServer`, `timeWaitSelectServer`, `timeWaitInitServer`, `thresholdSwitch`, `thresholdBadSwitch`, `selectServer2Side`, `zone`, `cacheType`                                                                        | Address family, TCP fallback, server ranking, failover thresholds   |
| Socket & Roaming           | `retryNwEnable`, `retryNwQueue`, `retryNwTimeMs`, `socketReset`, `socketResetTimer`, `socketPendingBuffer`, `socketMaxPendingTime`, `autoCheckRoaming`, `use1Socket`, `setSocketDF`, `enableDSCP`                                                                                                                                      | Network handover recovery, DF bit, DSCP QoS marking                 |
| Video                      | `minBitrate`, `maxBitrate`, `startupBitrate`, `minMbBr`, `maxMbBr`, `maxWidth`, `maxHeight`, `codecMaxFps`, `profileH264`, `levelH264`, `x264Preset`, `x264Tune`, `x265Preset`, `x265Tune`, `hwVideoEncoder`, `rateControl`, `h264Decoder`, `vieHevcEncEnable`, `vieHevcDecoder`                                                       | Bitrate bounds, resolution/FPS caps, HW vs SW codec selection       |
| Audio                      | `audioSampleRate`, `audioChannel`, `audioBitrate`, `opusComplex`, `audioEngine`, `audioEchoCancellation`, `aecForMobile`, `aecOptimize`, `audioNoiseSuppression`, `audioHighPassFilter`, `audioGainControl`, `agcMode`, `agcMaxLevel`, `agcGain`, `agcTargetLevel`, `audioVoiceDetection`, `audioNSLevel`, `audioVDLevel`, `micSource` | Sample rate, Opus complexity, AEC/AGC/NS/HPF/VAD tuning             |
| Screen Share               | `minShrScreenBr`, `maxShrScreenBr`, `minMbShrScreenBr`, `maxMbShrScreenBr`, `minShrScreenRes`, `maxShrScreenRes`, `shrScreenFps`                                                                                                                                                                                                       | Dedicated bitrate, resolution, and FPS bounds for screen share      |
| Recovery & Security        | `keyFrameIntervalMs`, `videoNack`, `audioNack`, `videoFec`, `rembPacket`, `timebaseEncoding`, `frameDropper`, `maxPacketSize`, `maxRetryInitZRTP`, `timeSecTryNewZRTP`                                                                                                                                                                 | Keyframe cadence, NACK/FEC/REMB toggles, ZRTP init retries          |
| Group & Diagnostics        | `maxUsers`, `gridMaxUser`, `gridMaxUserMedium`, `gridMaxUserHigh`, `joinTime`, `hostCall`, `groupId`, `appLog`, `recordPacket`, `logQualityChange`, `durationCheckNoReportSec`, `poorSignalTime`, `poorSignalPeriod`, `lossPkgRatePoor`, `lossPkgRateNormal`                                                                           | Group grid limits, telemetry thresholds, packet capture diagnostics |

---

## 4. Call State Machines [O, I]

### 4.1 1-1 Call States

```text
Free -> Dialing -> Ringring -> Checking -> ZRTP success -> Connecting -> InCall -> Ending -> End -> Free
  \-> Incoming -> Checking -> ZRTP success -> Connecting -> InCall
```

- **Termination Reasons**: Local hangup, remote hangup, reject/busy, ring timeout, unrecoverable network loss / server failover exhaustion, missing/failed audio/video device, or group host termination/kick.

### 4.2 Group Call States & Member Statuses

- **Room States**: `Idle` -> `Requesting` -> `Joining` [I] -> `InCall` -> `Leaving` [I] -> `Ended` (`Joining`/`Leaving` observed as UI labels rather than `ZaloCall` binary literals).
- **Member Statuses**: `Connecting`, `Ringing`, `Busy`, `Reject`, `NotPickup`, `NotRingRing`, `LeaveCall`, `InCall`, `Disconnected`.
- **Group Invariants**:
  - Only the host (`hostCall` owner) may kick members or end the room for everyone [O, I].
  - At most one member may share screen at a time (`shareScreenId` conflict rejects subsequent requests) [O].
  - Room capacity (`maxUsers`) and client version compatibility are enforced on join [O].

---

## 5. Server Selection, SRTP Profiles & RTCP Feedback [O, I]

### 5.1 Server Ranking Model

Candidate pool $S = S_{\text{primary}} \cup S_{\text{fallback}}$ is filtered to $F$ by allowed IP family, transport (UDP/TCP), and selection timeout $T_{\text{select}}$, then ranked qualitatively by `(zone_match desc, RTT asc, loss asc, load asc, history_failure asc)`. Failover triggers when `rank(current) - rank(best) > thresholdSwitch` or consecutive errors exceed `thresholdBadSwitch`, capped at `maxSwitchServer`.

### 5.2 SRTP Profiles & RTCP Feedback

- **SRTP/SRTCP Profiles**: `AES_CM_128_HMAC_SHA1_80`, `AES_CM_128_HMAC_SHA1_32`, `AES_CM_128_NULL_AUTH` (plus diagnostic packet-record bypass mode).
- **RTCP / Congestion Signals**: `NACK`, `PLI`/`FIR` (keyframe request), `REMB`, `Transport-wide CC`, `TMMBR`/`TMMBN`, `RED`/`ULPFEC`, and `Abs-send-time` RTP header extension.

---

## 6. Codecs & Adaptive Quality Control [O, I]

### 6.1 Audio & Video Codecs

- **Audio**: `Opus` (primary), `G.711 PCMU/PCMA` (fallback); `G.722`, `iLBC`, `iSAC` present in bundled WebRTC library (session usage unverified [U]). Processing includes AEC, AGC, NS, HPF, VAD, and mute detection.
- **Video**: `H.264/AVC` (primary: OpenH264 / x264 software; VideoToolbox on macOS, D3D11VA decode on Windows), `H.265/HEVC` (optional: x265 / VideoToolbox / D3D11VA). OpenH264 is explicitly used for group SVC/simulcast and screen-content mode.

### 6.2 Adaptive Bitrate & Resolution Ladder

$$B_{\text{target}} = \operatorname{clamp}\!\left(B_{\text{est}} \cdot (1 - h),\; B_{\min},\; B_{\max}\right)$$

The encoder selects the highest ladder tier $(w_i, h_i, f_i, b_i)$ satisfying $b_i \le B_{\text{alloc}}$, $w_i \le W_{\max}$, $h_i \le H_{\max}$, and $f_i \le F_{\max}$. Common observed camera formats include `352x288`, `640x480`, and `1280x720`.

### 6.3 Telemetry Metrics

- **Network**: `rtt`, `remoteRtt`, `audioRtt`, `videoRtt`, `inputBw`, `outputBw`, `sendBwEstimate`, `remoteBwEstimate`, `congestionRatio`, `audioPacketLoss`, `remoteAudioLoss`, `remoteVideoLoss`, `remoteVideoJitter`, `totalAudioNack`, `totalVideoNack`.
- **Video**: `captureWidth/Height`, `encodeWidth/Height`, `videoWidth/Height`, `captureFps`, `encodeFps`, `videoFps`, `videoEncodeTime`, `videoDecodeTime`, `decodeQueueSize`, `renderQueueSize`, `vidKeyFrameEncode/Decode`, `vidHwEnc/Dec`, `videoNoSignal`, `sendVideoBitrate`.

---

## 7. Platform Capture & OS Integration Matrix [O]

| Capability     | Windows                                            | macOS (Darwin)                                                   | Linux (`alolite-core` target)                                |
| :------------- | :------------------------------------------------- | :--------------------------------------------------------------- | :----------------------------------------------------------- |
| Local IPC      | Named pipe                                         | `AF_UNIX` stream socket                                          | In-process `CoreEngine` / local socket                       |
| Camera Capture | DirectShow                                         | AVFoundation                                                     | V4L2 (`/dev/video*`) / PipeWire                              |
| Screen Capture | DXGI Desktop Duplication (primary), GDI, Magnifier | `CGDisplayStream` (`IOSurface`), `CGWindowList`                  | XDG Desktop Portal (Wayland), X11                            |
| Audio I/O      | WASAPI / Core Audio (MMCSS), WinMM fallback        | CoreAudio, AudioUnit                                             | PulseAudio / PipeWire (`libpulse-simple`)                    |
| Hardware Video | D3D11VA decode; SW encode (x264/OpenH264/x265)     | VideoToolbox H.264/H.265 encode & decode                         | OpenH264 SW / VA-API (planned)                               |
| OS Permissions | Windows device privacy; Session 0 lacks DXGI       | TCC: mic, camera, screen recording; hardened runtime, no sandbox | Portal prompts for screen share; `/dev/video*` & audio group |

---

## 8. Open Questions [U]

- Exact default numeric values for `zalocall_config.ini` bitrate/timer thresholds and server-ranking weights.
- Exact key derivation source, padding mode, and replay protection for the local `AES-128-CBC` IPC channel.
- Whether `MCU` group mode or `VP8`/`VP9`/`AV1` codecs are ever negotiated in production sessions.
- Runtime role of `QtNetwork`/`QtWebSockets` linked by Darwin `ZaloCall` (`libzocr_vision.dylib` is bundled in `ZaloHelper.app/Contents/Frameworks/` for screenshot/OCR alongside the `zocr` native addon and is not linked by `ZaloCall`).
