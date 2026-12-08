# VoIP Signaling, ZRTC UDP Transport & Audio/Video Playout

Domain: `calls-zrtc`
Last verified: 2026-11-26
Status: Ground-Truth Verified
Evidence tags: **[O]** Observed in live VoIP captures and binary wire framing analysis, **[V]** Cross-verified against `crates/alolite-core/src/protocol/call/` and `crates/alolite-core/src/services/call_media/`.

> **Clean-Room Compliance Notice (`docs/standards/compliance-and-ip.md`):** This document describes only VoIP HTTP signaling schemas, UDP datagram layouts, state transitions, SRTP derivation, and audio/video framing. No disassembly dumps, symbol addresses, or proprietary code are included.

---

## 1. HTTP VoIP Signaling (`voice_call`) [O, V]

Implemented in `crates/alolite-core/src/protocol/call/signaling.rs`.

|     Signal ID |       `commandId` | Path                                    | Purpose                                                                             |
| ------------: | ----------------: | :-------------------------------------- | :---------------------------------------------------------------------------------- |
|         `401` |           `11300` | `/api/voicecall/requestcall`            | Allocate VoIP session (`{ calleeId, callId, codec, type }`); does **not** ring peer |
|         `416` |           `11301` | `/api/voicecall/request`                | Dispatch active ZRTC invite after relay probe succeeds (rings callee)               |
|         `407` |           `11302` | `/api/voicecall/ringring`               | Callee ringing notification                                                         |
|         `402` |           `11303` | `/api/voicecall/answer`                 | Call answered                                                                       |
|         `408` |           `11304` | `/api/voicecall/answerack`              | Answer confirmation (non-fatal if absent)                                           |
|         `405` |           `11305` | `/api/voicecall/cancel`                 | Cancel dialing                                                                      |
|         `409` |           `11306` | `/api/voicecall/endcall`                | Terminate active call                                                               |
| `411` / `412` | `11307` / `11308` | `/api/voicecall/{holdreq,holdresp}`     | Hold request / response                                                             |
| `413` / `414` | `11309` / `11310` | `/api/voicecall/{unholdreq,unholdresp}` | Unhold request / response                                                           |
|         `406` |           `11311` | `/api/voicecall/logendcall`             | Call teardown stats/log                                                             |
|             — |           `12006` | `/api/voicecall/conf`                   | Audio/camera state toggle (`{ calleeId, callId, isOnCam, isOnMic, data }`)          |
|             — |           `12056` | `/api/voicecall/requestaudio2video`     | Registered command without dispatcher case in observed client                       |

### Critical Signaling & SRTP Contracts

- **32-bit VoIP Media UIDs (`fromId` / `toId`)**: `11300` (`401`) returns server-assigned 9-digit 32-bit `fromId` (caller) and `toId` (callee) along with `id` (`callId`), `sessId` (154-byte ticket), `zrtc_config`, `servers`, `rtpIP`, and `rtcpIP`.
  - UDP `INIT_CALL` (`cmd = 11` / `12`) **must** pass these 32-bit VoIP UIDs; passing truncated 18–19 digit account UINs triggers relay error **`res = -106`**.
  - On incoming calls, the callee swaps the pair so `local_uid = uidTo` and `peer_uid = uidFrom`.
- **SRTP Master Key Derivation**: When `srtpKey` is omitted in `11300`/`11301`, the 30-byte SRTP keying material comes from `sessId`: `sessId[0..16]` = 16-byte AES-128-ICM master key, `sessId[16..30]` = 14-byte master salt. Media SSRC = `local_media_uid`.
- **`extendData` Keys**: `callType`, `video.codec` (`[{ name, payload, frmPtime, dynamicFptime }]`), `newZrtc`, `packetMode` (default `2`), `gccMode`, `gccAudio`, `gccEarlyCall`, `gccSVLR`, `srtpMode`, `srtcp`, `sP2P`, `maxFT` (`60` ms), `platform`, `fecTP`, `supportHevcDecode`, `tpType`, `spTcp`, `serverAddr`, `select2side`, `extraInfo`, `serverResult`.

---

## 2. ZRTC Outer Wire Framing (`crates/alolite-core/src/protocol/call/zrtp/mod.rs`) [O, V]

### 2.1 Media Datagrams (`msgType` Byte 0)

- **Client -> Relay Uplink**:
  - `0x03` = Audio RTP, `0x05` = Audio RTCP, `0x07` = Secondary/Control, `0x0D` = Video RTP, `0x0F` = Video RTCP.
  - Sending RTCP with `0x0D` instead of `0x05`/`0x0F` causes the relay to forward RTCP packets as corrupted video RTP frames.
  - Layout: `[u8 msgType][u32 LE serverToken][SRTP / RTCP payload]`.
- **Relay -> Client Downlink**:
  - `0x04` = `AUDIO_RTP_DOWN`, `0x0E` = `VIDEO_DOWN`.
  - Layout: `[u8 msgType][SRTP payload]` (no `serverToken` prefix).

### 2.2 Control & Server Reply Header (`msgType = 0x01` / `0x02`, 21 Bytes)

```text
Offset  Type    Field     Notes
0x00    u8      msgType   0x01 (CONTROL) or 0x02 (SERVER_REPLY)
0x01    u8      magic     0x7e (Init/End/Group) or 0x01 (Ping/ChangeAddr/ReqFwd)
0x02    u32 LE  reserved  0x00000000
0x06    u32 LE  seq       Sequence counter
0x0a    u32 LE  uid       Local 9-digit VoIP Media UID
0x0e    u32 LE  token     Assigned relay serverToken (0 during Init)
0x12    u16 LE  cmd       Control command ID
0x14    u8      subCmd    Sub-command ID
0x15..  var     payload   Command-specific body
```

|       `cmd` | Name                              | `magic` | `subCmd`                                                  | Body (`0x15..`)                                                                                                                                                               |
| ----------: | :-------------------------------- | :------ | :-------------------------------------------------------- | :---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
|         `2` | `PING`                            | `0x01`  | `0x01`                                                    | `u16 LE len` + UTF-8 `sessId`                                                                                                                                                 |
|         `3` | `END_CALL`                        | `0x7e`  | `0x00`                                                    | `u32 LE callId`                                                                                                                                                               |
|         `5` | `ECHO`                            | `0x7e`  | `0x01`                                                    | `u16 LE len` + decimal timestamp string                                                                                                                                       |
| `11` / `12` | `INIT_CALL_{CALLER,CALLEE}`       | `0x7e`  | `0x02` / `0x04` _(or `sub_cmd \| 4 = 6` for `rtcp_sock`)_ | Request: `u32 LE callId + u32 LE peerUid + u16str sessId [+ u16str extra]`. Reply: `i32 LE res` (`0` ok, `-106` bad tuple) + `u32 callId` + `u32 token` + `u16str "ip\|port"` |
|        `14` | `CHANGE_ADDRESS`                  | `0x01`  | `0x01`                                                    | `u16 LE len` + UTF-8 `sessId`                                                                                                                                                 |
|        `32` | `REQ_FORWARD`                     | `0x01`  | `1..13`                                                   | Relayed peer control (`subCmd 1..6` bare 21 B; `8`: 8 B; `10`: 24 B link heartbeat; `12`/`13`: group SFU quality)                                                             |
|        `33` | `GROUP_MESSAGE`                   | `0x01`  | `14` / `15`                                               | Empty body (`MultiSync` / `RefClock`)                                                                                                                                         |
| `50` / `51` | `ROOM_UPDATED` / `INIT_ZAVI_PING` | `0x7e`  | `0` / `1`                                                 | Group call member updates & SFU ping                                                                                                                                          |

> **Single-Port Relay Binding Rule**: When `rtpIP == rtcpIP`, initialize `rtcp_sock` with `sub_cmd | 4 = 6` and suppress duplicate `cmd = 2` pings from `rtcp_sock`, while still draining incoming RTP datagrams routed to `rtcp_sock` into the shared jitter/video pipeline.

---

## 3. Direct Peer-to-Peer (`msgType = 0x7f`) & Network Handover [O, V]

Implemented in `crates/alolite-core/src/protocol/call/p2p/mod.rs`.

- **9-Byte P2P Header**: `[u8 0x7f][u8 magic][u8 senderRole (0=caller, 1=callee)][u32 LE callId][u16 LE kind]`.
- **`kind` Table (`1..9`)**: `1 = BIND` (`15 B`), `2 = BIND_PEER` (`"ip|port" + 0xff`), `3 = BIND_ANSWER`, `4 = KEEPALIVE` (`subCmd 1=ping, 2=pong`), `5 = SIGNAL` (`subCmd 1=start, 2=stop`), `6 = AUDIO` (`9 + SRTP`), `7 = AUDIO_RTCP`, `8 = VIDEO` (`9 + SRTP`), `9 = VIDEO_RTCP`.
- **Network Handover Invariant**: When a P2P binding activates, peers move outbound audio to `0x7f kind=6` while video stays on Relay. On local IPv4 route change (`1 Hz` UDP probe to `8.8.8.8:53`), the client MUST execute the handover sequence below or the remote peer continues sending audio to the dead NAT pinhole while video recovers:

```mermaid
sequenceDiagram
    participant C as Client
    participant R as Relay (:4200)
    participant P as Remote Peer

    Note over C: 1 Hz route probe detects local IP change
    C->>P: 3x P2P.SIGNAL (0x7f, kind=5, subCmd=2, seq=0..2)
    C->>R: 3x REQ_FORWARD (cmd=32, subCmd=2, seq=0..2)
    R->>P: Relays REQ_FORWARD (cmd=32, subCmd=2) -> peer calls stopP2P, reverts audio to Relay
    C->>R: CHANGE_ADDRESS (cmd=14, subCmd=1, sessId)
    R-->>C: SERVER_REPLY (msgType=2, cmd=14)
    P->>R: AUDIO_RTP (0x03) -> Relay forwards AUDIO_RTP_DOWN (0x04)
```

- **Relay Audio Fallback Streak**: If `25` consecutive audio packets arrive via Relay (`500 ms`) while P2P state is active (`>= 5000 ms` after P2P start), automatically transition P2P off without notify (`stopP2P(false)`).

---

## 4. Audio Playout, NetEq & H.264 Video Framing [O, V]

### 4.1 Audio Playout & SRTP Recovery (`crates/alolite-core/src/services/call_media/`) [V]

- **Multi-Frame Opus Packets (`20/40/60 ms`)**: Negotiated `maxFT: 60` (`960` samples @ `16 kHz` mono). Decode into a `1920`-sample buffer (`120 ms` max), emit `320`-sample (`20 ms`) ticks, and buffer excess PCM in a `carry_pcm` FIFO drained before popping the next sequence number.
- **Overflow Pruning & `next_idx`**: When dropping `oldest_key` above max depth, advance `next_idx` past `oldest_key` to avoid stalled lookup loops and repeated Opus PLC bursts.
- **In-Band FEC (`decode_fec = 1`)**: On a single missing sequence `cur_idx` when `cur_idx + 1` is buffered, decode packet `cur_idx + 1` with `decode_fec = 1` for `cur_idx` before normal decode on the next tick.
- **Hardware Sample-Clock Pacing (`libpulse-simple`)**: Configure `tlength = 1920` (`60 ms = 3 x 640 B`) with `maxlength = prebuf = minreq = fragsize = u32::MAX` so `pa_simple_write` blocks on the hardware sample clock instead of software sleep timers (which drift ~11% on PipeWire/Bluetooth quantum wakeups).
- **SRTP `RocTracker` Handover Recovery**: On HMAC-SHA1 tag mismatch after backward sequence jumps across network switches, test candidate ROCs `[0, roc + 1, roc - 1]` and update `RocTracker` once authenticated.

### 4.2 H.264 Video Wire Observations [O]

- **Payload Types**: Keyframes (`SPS/PPS/IDR`) unconditionally use **`PT 98`**, whereas delta (`P`) frames use **`PT 97`** (H.265 uses `121`/`122`, SVC uses `126`/`125`).
- **Zalo Fragmentation Framing (`!= RFC 6184`)**: Single packets carry whole Annex-B access units (`00 00 00 01 ...`); multi-packet frames (`~1200 B` max payload) prefix chunks with `0x1C <flags>` (`0x80` = first, `0x00` = middle, `0x40` = last; marker bit on last fragment).
- **RTP Header Extension**: One-byte extension `BE DE 00 01 | 51 XX XX 00` (ID `5` = Transport-Wide CC sequence number).
- **FFmpeg Pipe Low-Latency Tuning**: Avoid `-fflags nobuffer` (which stalls decoding short keyframe bursts) and prepend H.264 AUD (`00 00 00 01 09 F0`) before each access unit synced on `SPS/IDR`.

---

## 5. Open Questions [U]

- Complete TWCC RTCP (`PT 205 fmt 15`) feedback cadence and audio-to-video upgrade handshake payloads (`12006` `data` vs `12056`) remain unverified on live video calls.
