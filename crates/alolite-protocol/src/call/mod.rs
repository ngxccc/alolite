//! Pure ZRTC 1-1 audio call protocol (`INV-5`: zero `rusqlite`/audio-device imports).
//! Enforces `INV-7` (single active `CallSession`) and `INV-8` (`srtpMode: 1` + redacted `Debug`).

pub mod group;
pub mod p2p;
pub mod session;
pub mod signaling;
pub mod srtp;
pub mod zrtp;

pub use p2p::{
    format_p2p_addr, parse_p2p_addr, P2pController, P2pOutbound, P2pRxOutcome, P2pState,
};
pub use session::{CallDirection, CallEffect, CallEndReason, CallEvent, CallSession, CallState};
pub use signaling::{
    CallSignalCode, CallSignalWireData, ExtendData, RelayServerAddr, SrtpKeyMaterial,
};
pub use srtp::{
    extract_rtp_payload, RocTracker, SrtpContext, SRTP_AUTH_TAG_LEN, SRTP_MASTER_KEY_LEN,
    SRTP_MASTER_SALT_LEN,
};
pub use zrtp::{P2pKind, P2pSignalSubCmd, ReqForwardSubCmd, ZRTPPacket, ZrtpCmd};
