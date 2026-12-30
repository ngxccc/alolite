# Group Voice/Video Call (WIP)

Refs #366, #292

This document tracks the incremental scaffolding for group voice/video calls in AloLite.

## Implemented in Draft PR #458

- `crates/alolite-protocol/src/call/group.rs`:
  - `GroupCallState` enum (`Idle`, `OutgoingRinging`, `IncomingRinging`, `Joined`, `Ending`).
  - Payload builders for all registered `/api/voicecall/group/*` endpoints in `registry/http_table.rs`:
    - `requestcall`, `request` (`12434`), `adduser` (`12435`), `answer` (`12436`), `cancel` (`12437`), `endcall` (`12438`), `ringring` (`12439`)
    - `join` (`12043`), `sharescreen` (`12044`), `state` (`12445`), `finish` (`12446`), `notify` (`12447`)
    - `ping` (`12097`), `broadcast` (`12098`)
  - Unit tests covering expected fields, `GroupCallState` serde roundtrip, and audio/video edge cases.
- `apps/desktop/src/features/call/components/group-call-grid.tsx`:
  - Reusable `GroupCallGrid` tile component sharing `UserAvatar` and styling with 1-1 calls.

## SFU `srtpNoSeq` Wire Profile (verified from `zalo-for-linux`)

- RTP header (`seq`, `ssrc`) remains visible in plaintext.
- SRTP packet index is always **`0`** (`roc = 0, seq = 0` when deriving the AES-CM IV).
- No authentication tag is appended; payload bytes `rtp[header_len..]` are decrypted directly with AES-CM.

## Remaining Work

- Async HTTP wrappers using `Session` (`get_voicecall`).
- WS/poll signaling parsing and routing into a dedicated group call state machine.
- Multi-peer audio mixing and SFU `srtpNoSeq` media handling (#366).
- Group screen-share signaling integration (#292) once capture backend (#262) lands.
- Desktop UI wiring inside `ActiveCallBar` / `IncomingCallModal` (reusing existing 1-1 controls).
