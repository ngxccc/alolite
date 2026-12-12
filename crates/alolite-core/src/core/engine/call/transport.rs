use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex as StdMutex};

use anyhow::{bail, Result};

use alolite_protocol::call::signaling::{
    answer_call, cancel_call, end_call as send_end_call_http, hold_request, hold_response,
    log_end_call, request_call, send_answer_ack, send_conf, send_request, send_ring_ring,
    unhold_request, unhold_response, CallSignalCode, CallSignalWireData, ExtendData,
};
use alolite_protocol::session::Session;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Outbound VoIP signaling port injected into [`super::CallManager`] (`INV-9`).
pub trait CallSignalingTransport: Send + Sync {
    fn local_uid_u32(&self) -> BoxFuture<'_, u32>;

    fn request_call<'a>(&'a self, peer_id: &'a str) -> BoxFuture<'a, Result<CallSignalWireData>>;

    fn request_call_with_type<'a>(
        &'a self,
        peer_id: &'a str,
        call_type: u8,
    ) -> BoxFuture<'a, Result<CallSignalWireData>> {
        let _ = call_type;
        self.request_call(peer_id)
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "mirrors Zalo 11300/12006 signaling wire frame fields"
    )]
    fn send_signal<'a>(
        &'a self,
        sig: CallSignalCode,
        peer_id: &'a str,
        call_id: u32,
        sess_id: &'a str,
        is_muted: bool,
        is_camera_enabled: bool,
        is_ending: bool,
        ext: ExtendData,
    ) -> BoxFuture<'a, Result<()>>;

    fn reject_busy<'a>(
        &'a self,
        peer_id: &'a str,
        call_id: u32,
        sess_id: &'a str,
    ) -> BoxFuture<'a, Result<()>>;

    fn log_end_call<'a>(
        &'a self,
        peer_id: &'a str,
        call_id: u32,
        sess_id: &'a str,
        duration_secs: u64,
    ) -> BoxFuture<'a, Result<()>>;

    fn ack_hold<'a>(
        &'a self,
        hold: bool,
        peer_id: &'a str,
        call_id: u32,
        sess_id: &'a str,
    ) -> BoxFuture<'a, Result<()>>;
}

pub struct SessionCallSignalingTransport {
    session: Arc<StdMutex<Session>>,
}

impl SessionCallSignalingTransport {
    pub fn new(session: Arc<StdMutex<Session>>) -> Self {
        Self { session }
    }

    fn snapshot(&self) -> Session {
        self.session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl CallSignalingTransport for SessionCallSignalingTransport {
    fn local_uid_u32(&self) -> BoxFuture<'_, u32> {
        Box::pin(async move {
            let s = self.snapshot();
            s.login
                .as_ref()
                .and_then(|l| l.uin.parse::<u64>().ok())
                .unwrap_or(0) as u32
        })
    }

    fn request_call<'a>(&'a self, peer_id: &'a str) -> BoxFuture<'a, Result<CallSignalWireData>> {
        self.request_call_with_type(peer_id, 0)
    }

    fn request_call_with_type<'a>(
        &'a self,
        peer_id: &'a str,
        call_type: u8,
    ) -> BoxFuture<'a, Result<CallSignalWireData>> {
        Box::pin(async move {
            let s = self.snapshot();
            request_call(&s, peer_id, call_type, &ExtendData::default()).await
        })
    }

    fn send_signal<'a>(
        &'a self,
        sig: CallSignalCode,
        peer_id: &'a str,
        call_id: u32,
        sess_id: &'a str,
        is_muted: bool,
        is_camera_enabled: bool,
        is_ending: bool,
        ext: ExtendData,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let s = self.snapshot();
            if !s.has_live_credentials() {
                return Ok(());
            }
            match sig {
                CallSignalCode::Request => {
                    send_request(&s, peer_id, call_id, sess_id, &ext).await?;
                }
                CallSignalCode::RingRing => {
                    send_ring_ring(&s, peer_id, call_id, sess_id, 0).await?;
                }
                CallSignalCode::Answer => {
                    let status = if is_ending { 1 } else { 0 };
                    answer_call(&s, peer_id, call_id, sess_id, status, &ext).await?;
                }
                CallSignalCode::AnswerAck => {
                    send_answer_ack(&s, peer_id, call_id, sess_id).await?;
                }
                CallSignalCode::Cancel => {
                    cancel_call(&s, peer_id, call_id, sess_id).await?;
                }
                CallSignalCode::EndCall => {
                    send_end_call_http(&s, peer_id, call_id, sess_id, 0).await?;
                }
                CallSignalCode::HoldReq => {
                    hold_request(&s, peer_id, call_id, sess_id).await?;
                }
                CallSignalCode::UnholdReq => {
                    unhold_request(&s, peer_id, call_id, sess_id).await?;
                }
                CallSignalCode::Conf => {
                    // In Zalo's 12006 `/api/voicecall/conf` contract, `isOnMic: 1` means mic is muted
                    // on the peer's UI and `0` clears the mute indicator.
                    send_conf(&s, peer_id, call_id, is_camera_enabled, is_muted, None).await?;
                }
                _ => {}
            }
            Ok(())
        })
    }

    fn reject_busy<'a>(
        &'a self,
        peer_id: &'a str,
        call_id: u32,
        sess_id: &'a str,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let s = self.snapshot();
            if !s.has_live_credentials() {
                return Ok(());
            }
            answer_call(&s, peer_id, call_id, sess_id, 1, &ExtendData::default()).await?;
            Ok(())
        })
    }

    fn log_end_call<'a>(
        &'a self,
        peer_id: &'a str,
        call_id: u32,
        sess_id: &'a str,
        duration_secs: u64,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let s = self.snapshot();
            if !s.has_live_credentials() {
                return Ok(());
            }
            log_end_call(&s, peer_id, call_id, sess_id, duration_secs, 0).await?;
            Ok(())
        })
    }

    fn ack_hold<'a>(
        &'a self,
        hold: bool,
        peer_id: &'a str,
        call_id: u32,
        sess_id: &'a str,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let s = self.snapshot();
            if !s.has_live_credentials() {
                return Ok(());
            }
            if hold {
                hold_response(&s, peer_id, call_id, sess_id, 0).await?;
            } else {
                unhold_response(&s, peer_id, call_id, sess_id, 0).await?;
            }
            Ok(())
        })
    }
}

pub(super) struct NoopCallSignalingTransport;

impl CallSignalingTransport for NoopCallSignalingTransport {
    fn local_uid_u32(&self) -> BoxFuture<'_, u32> {
        Box::pin(async { 0 })
    }

    fn request_call<'a>(&'a self, _peer_id: &'a str) -> BoxFuture<'a, Result<CallSignalWireData>> {
        Box::pin(async { bail!("no signaling transport configured") })
    }

    fn send_signal<'a>(
        &'a self,
        _sig: CallSignalCode,
        _peer_id: &'a str,
        _call_id: u32,
        _sess_id: &'a str,
        _is_muted: bool,
        _is_camera_enabled: bool,
        _is_ending: bool,
        _ext: ExtendData,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn reject_busy<'a>(
        &'a self,
        _peer_id: &'a str,
        _call_id: u32,
        _sess_id: &'a str,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn log_end_call<'a>(
        &'a self,
        _peer_id: &'a str,
        _call_id: u32,
        _sess_id: &'a str,
        _duration_secs: u64,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn ack_hold<'a>(
        &'a self,
        _hold: bool,
        _peer_id: &'a str,
        _call_id: u32,
        _sess_id: &'a str,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}
