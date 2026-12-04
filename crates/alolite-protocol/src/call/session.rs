use anyhow::{bail, Result};

use super::signaling::CallSignalCode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CallState {
    Idle,
    OutgoingRinging,
    IncomingRinging,
    Connecting,
    Active,
    Ending,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CallDirection {
    Outgoing,
    Incoming,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CallEndReason {
    Normal,
    Cancelled,
    Rejected,
    Busy,
    RingTimeout,
    MediaTimeout,
    PeerEnded,
    HandledElsewhere,
    NetworkError,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallEvent {
    StartOutgoing {
        call_id: u32,
        sess_id: String,
        peer_id: String,
        srtp_mode: u8,
    },
    IncomingInvite {
        call_id: u32,
        sess_id: String,
        peer_id: String,
        srtp_mode: u8,
    },
    PeerRingRing {
        call_id: u32,
    },
    PeerAnswered {
        call_id: u32,
        accepted: bool,
    },
    AcceptIncoming {
        call_id: u32,
    },
    RejectIncoming {
        call_id: u32,
    },
    MediaReady {
        call_id: u32,
    },
    LocalCancel,
    LocalEnd,
    PeerCancelled {
        call_id: u32,
    },
    PeerEnded {
        call_id: u32,
    },
    RingTimeout,
    MediaWatchdogTimeout,
    SetMuted {
        muted: bool,
    },
    SetHeld {
        held: bool,
    },
    SetCameraEnabled {
        enabled: bool,
    },
    SetScreenShareEnabled {
        enabled: bool,
    },
    TeardownComplete,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallEffect {
    StateChanged(CallState),
    SendSignal(CallSignalCode),
    RejectBusy {
        call_id: u32,
        sess_id: String,
        peer_id: String,
    },
    StartZrtpAndMedia,
    StopZrtpAndMedia {
        send_end_call_pkt: bool,
    },
    MuteChanged(bool),
    HoldChanged(bool),
    CameraChanged(bool),
    ScreenShareChanged(bool),
    CallFinished {
        call_id: u32,
        reason: CallEndReason,
    },
}

/// Pure single-call 1-1 ZRTC state machine (`INV-7`).
#[derive(Debug, Clone)]
pub struct CallSession {
    state: CallState,
    call_id: Option<u32>,
    sess_id: Option<String>,
    peer_id: Option<String>,
    direction: Option<CallDirection>,
    srtp_mode: u8,
    is_muted: bool,
    is_held: bool,
    is_video: bool,
    camera_enabled: bool,
    screen_sharing: bool,
    zrtp_ready: bool,
    end_reason: Option<CallEndReason>,
}

impl Default for CallSession {
    fn default() -> Self {
        Self::new()
    }
}

impl CallSession {
    pub fn new() -> Self {
        Self {
            state: CallState::Idle,
            call_id: None,
            sess_id: None,
            peer_id: None,
            direction: None,
            srtp_mode: 1,
            is_muted: false,
            is_held: false,
            is_video: false,
            camera_enabled: false,
            screen_sharing: false,
            zrtp_ready: false,
            end_reason: None,
        }
    }

    pub const fn state(&self) -> CallState {
        self.state
    }

    pub const fn call_id(&self) -> Option<u32> {
        self.call_id
    }

    pub fn sess_id(&self) -> Option<&str> {
        self.sess_id.as_deref()
    }

    pub fn peer_id(&self) -> Option<&str> {
        self.peer_id.as_deref()
    }

    pub const fn direction(&self) -> Option<CallDirection> {
        self.direction
    }

    /// Negotiated `srtpMode` (`1` by default per `INV-8`).
    pub const fn srtp_mode(&self) -> u8 {
        self.srtp_mode
    }

    pub const fn is_muted(&self) -> bool {
        self.is_muted
    }

    pub const fn is_held(&self) -> bool {
        self.is_held
    }

    pub const fn is_video(&self) -> bool {
        self.is_video
    }

    pub const fn is_camera_enabled(&self) -> bool {
        self.camera_enabled
    }

    pub fn set_video(&mut self, is_video: bool) {
        self.is_video = is_video;
    }

    pub fn set_camera_enabled(&mut self, enabled: bool) {
        self.camera_enabled = enabled;
    }

    pub const fn is_screen_sharing(&self) -> bool {
        self.screen_sharing
    }

    pub fn apply(&mut self, event: CallEvent) -> Result<Vec<CallEffect>> {
        match event {
            CallEvent::StartOutgoing {
                call_id,
                sess_id,
                peer_id,
                srtp_mode,
            } => {
                if self.state != CallState::Idle {
                    bail!("cannot start outgoing call while in state {:?}", self.state);
                }
                self.state = CallState::OutgoingRinging;
                self.call_id = Some(call_id);
                self.sess_id = Some(sess_id);
                self.peer_id = Some(peer_id);
                self.direction = Some(CallDirection::Outgoing);
                self.srtp_mode = srtp_mode;
                self.is_muted = false;
                self.is_held = false;
                self.zrtp_ready = false;
                self.end_reason = None;
                Ok(vec![
                    CallEffect::StateChanged(CallState::OutgoingRinging),
                    CallEffect::StartZrtpAndMedia,
                ])
            }

            CallEvent::IncomingInvite {
                call_id,
                sess_id,
                peer_id,
                srtp_mode,
            } => {
                if self.state != CallState::Idle {
                    if self.call_id == Some(call_id) {
                        return Ok(Vec::new());
                    }
                    return Ok(vec![CallEffect::RejectBusy {
                        call_id,
                        sess_id,
                        peer_id,
                    }]);
                }
                self.state = CallState::IncomingRinging;
                self.call_id = Some(call_id);
                self.sess_id = Some(sess_id);
                self.peer_id = Some(peer_id);
                self.direction = Some(CallDirection::Incoming);
                self.srtp_mode = srtp_mode;
                self.is_muted = false;
                self.is_held = false;
                self.end_reason = None;
                Ok(vec![
                    CallEffect::StateChanged(CallState::IncomingRinging),
                    CallEffect::SendSignal(CallSignalCode::RingRing),
                ])
            }

            CallEvent::PeerRingRing { call_id } => {
                if self.call_id != Some(call_id) {
                    return Ok(Vec::new());
                }
                Ok(Vec::new())
            }

            CallEvent::PeerAnswered { call_id, accepted } => {
                if self.call_id != Some(call_id) {
                    return Ok(Vec::new());
                }
                if self.state == CallState::IncomingRinging {
                    // Multi-device: another device answered or declined; clear local UI/ringing
                    // silently without sending Cancel/Reject/EndCall/LogEndCall (`signals: false`).
                    return self.begin_ending(CallEndReason::HandledElsewhere, false, None);
                }
                if self.state != CallState::OutgoingRinging {
                    return Ok(Vec::new());
                }
                if accepted {
                    if self.zrtp_ready {
                        self.state = CallState::Active;
                        Ok(vec![
                            CallEffect::StateChanged(CallState::Connecting),
                            CallEffect::SendSignal(CallSignalCode::AnswerAck),
                            CallEffect::StateChanged(CallState::Active),
                        ])
                    } else {
                        self.state = CallState::Connecting;
                        Ok(vec![
                            CallEffect::StateChanged(CallState::Connecting),
                            CallEffect::SendSignal(CallSignalCode::AnswerAck),
                        ])
                    }
                } else {
                    self.begin_ending(CallEndReason::Rejected, false, None)
                }
            }

            CallEvent::AcceptIncoming { call_id } => {
                if self.call_id != Some(call_id) || self.state != CallState::IncomingRinging {
                    bail!("no matching incoming ringing call {call_id}");
                }
                self.state = CallState::Connecting;
                Ok(vec![
                    CallEffect::StateChanged(CallState::Connecting),
                    CallEffect::StartZrtpAndMedia,
                    CallEffect::SendSignal(CallSignalCode::Answer),
                ])
            }

            CallEvent::RejectIncoming { call_id } => {
                if self.call_id != Some(call_id) || self.state != CallState::IncomingRinging {
                    return Ok(Vec::new());
                }
                self.begin_ending(CallEndReason::Rejected, false, Some(CallSignalCode::Answer))
            }

            CallEvent::MediaReady { call_id } => {
                if self.call_id != Some(call_id) {
                    return Ok(Vec::new());
                }
                match self.state {
                    CallState::OutgoingRinging
                        if self.direction == Some(CallDirection::Outgoing) =>
                    {
                        self.zrtp_ready = true;
                        // Emit 11301 request (416) once ZRTP/Echo is ready so the server
                        // pushes the incoming ring invite to the callee's device.
                        Ok(vec![CallEffect::SendSignal(CallSignalCode::Request)])
                    }
                    CallState::Connecting => {
                        self.zrtp_ready = true;
                        self.state = CallState::Active;
                        Ok(vec![CallEffect::StateChanged(CallState::Active)])
                    }
                    _ => Ok(Vec::new()),
                }
            }

            CallEvent::LocalCancel => {
                if self.state != CallState::OutgoingRinging {
                    return Ok(Vec::new());
                }
                self.begin_ending(CallEndReason::Cancelled, true, Some(CallSignalCode::Cancel))
            }

            CallEvent::LocalEnd => match self.state {
                CallState::Idle | CallState::Ending => Ok(Vec::new()),
                CallState::OutgoingRinging => {
                    self.begin_ending(CallEndReason::Cancelled, true, Some(CallSignalCode::Cancel))
                }
                CallState::IncomingRinging => {
                    self.begin_ending(CallEndReason::Rejected, false, Some(CallSignalCode::Answer))
                }
                CallState::Connecting | CallState::Active => {
                    self.begin_ending(CallEndReason::Normal, true, Some(CallSignalCode::EndCall))
                }
            },

            CallEvent::PeerCancelled { call_id } => {
                if self.call_id != Some(call_id)
                    || matches!(self.state, CallState::Idle | CallState::Ending)
                {
                    return Ok(Vec::new());
                }
                self.begin_ending(CallEndReason::Cancelled, false, None)
            }

            CallEvent::PeerEnded { call_id } => {
                if self.call_id != Some(call_id)
                    || matches!(self.state, CallState::Idle | CallState::Ending)
                {
                    return Ok(Vec::new());
                }
                self.begin_ending(CallEndReason::PeerEnded, true, None)
            }

            CallEvent::RingTimeout => {
                if !matches!(
                    self.state,
                    CallState::OutgoingRinging | CallState::IncomingRinging
                ) {
                    return Ok(Vec::new());
                }
                let sig =
                    (self.state == CallState::OutgoingRinging).then_some(CallSignalCode::Cancel);
                self.begin_ending(CallEndReason::RingTimeout, true, sig)
            }

            CallEvent::MediaWatchdogTimeout => {
                if !matches!(self.state, CallState::Connecting | CallState::Active) {
                    return Ok(Vec::new());
                }
                self.begin_ending(
                    CallEndReason::MediaTimeout,
                    true,
                    Some(CallSignalCode::EndCall),
                )
            }

            CallEvent::SetMuted { muted } => {
                if !matches!(self.state, CallState::Connecting | CallState::Active) {
                    return Ok(Vec::new());
                }
                self.is_muted = muted;
                Ok(vec![
                    CallEffect::MuteChanged(muted),
                    CallEffect::SendSignal(CallSignalCode::Conf),
                ])
            }

            CallEvent::SetHeld { held } => {
                if self.state != CallState::Active {
                    return Ok(Vec::new());
                }
                self.is_held = held;
                let sig = if held {
                    CallSignalCode::HoldReq
                } else {
                    CallSignalCode::UnholdReq
                };
                Ok(vec![
                    CallEffect::HoldChanged(held),
                    CallEffect::SendSignal(sig),
                ])
            }

            CallEvent::SetCameraEnabled { enabled } => {
                if !matches!(self.state, CallState::Connecting | CallState::Active) {
                    return Ok(Vec::new());
                }
                self.camera_enabled = enabled;
                if enabled {
                    self.is_video = true;
                }
                Ok(vec![
                    CallEffect::CameraChanged(enabled),
                    CallEffect::SendSignal(CallSignalCode::Conf),
                ])
            }

            CallEvent::SetScreenShareEnabled { enabled } => {
                if !matches!(self.state, CallState::Connecting | CallState::Active) {
                    return Ok(Vec::new());
                }
                self.screen_sharing = enabled;
                if enabled {
                    self.is_video = true;
                }
                Ok(vec![
                    CallEffect::ScreenShareChanged(enabled),
                    CallEffect::SendSignal(CallSignalCode::Conf),
                ])
            }

            CallEvent::TeardownComplete => {
                if self.state != CallState::Ending {
                    return Ok(Vec::new());
                }
                let call_id = self.call_id.unwrap_or(0);
                let reason = self.end_reason.unwrap_or(CallEndReason::Normal);
                self.reset_to_idle();
                let mut effects = Vec::with_capacity(3);
                if reason != CallEndReason::HandledElsewhere {
                    effects.push(CallEffect::SendSignal(CallSignalCode::LogEndCall));
                }
                effects.push(CallEffect::CallFinished { call_id, reason });
                effects.push(CallEffect::StateChanged(CallState::Idle));
                Ok(effects)
            }
        }
    }

    fn begin_ending(
        &mut self,
        reason: CallEndReason,
        send_end_call_pkt: bool,
        signal: Option<CallSignalCode>,
    ) -> Result<Vec<CallEffect>> {
        self.state = CallState::Ending;
        self.end_reason = Some(reason);
        let mut effects = vec![CallEffect::StateChanged(CallState::Ending)];
        if let Some(sig) = signal {
            effects.push(CallEffect::SendSignal(sig));
        }
        effects.push(CallEffect::StopZrtpAndMedia { send_end_call_pkt });
        Ok(effects)
    }

    fn reset_to_idle(&mut self) {
        self.state = CallState::Idle;
        self.call_id = None;
        self.sess_id = None;
        self.peer_id = None;
        self.direction = None;
        self.srtp_mode = 1;
        self.is_muted = false;
        self.is_held = false;
        self.is_video = false;
        self.camera_enabled = false;
        self.screen_sharing = false;
        self.zrtp_ready = false;
        self.end_reason = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outgoing_call_lifecycle_reaches_active_and_returns_to_idle() {
        let mut s = CallSession::new();
        assert_eq!(s.state(), CallState::Idle);

        let eff = s
            .apply(CallEvent::StartOutgoing {
                call_id: 100,
                sess_id: "sess-100".to_string(),
                peer_id: "user-2".to_string(),
                srtp_mode: 1,
            })
            .unwrap();
        assert_eq!(s.state(), CallState::OutgoingRinging);
        assert!(eff.contains(&CallEffect::StartZrtpAndMedia));

        let eff = s.apply(CallEvent::MediaReady { call_id: 100 }).unwrap();
        assert_eq!(s.state(), CallState::OutgoingRinging);
        assert_eq!(eff, vec![CallEffect::SendSignal(CallSignalCode::Request)]);

        let eff = s
            .apply(CallEvent::PeerAnswered {
                call_id: 100,
                accepted: true,
            })
            .unwrap();
        assert_eq!(s.state(), CallState::Active);
        assert_eq!(
            eff,
            vec![
                CallEffect::StateChanged(CallState::Connecting),
                CallEffect::SendSignal(CallSignalCode::AnswerAck),
                CallEffect::StateChanged(CallState::Active),
            ]
        );

        let eff = s.apply(CallEvent::LocalEnd).unwrap();
        assert_eq!(s.state(), CallState::Ending);
        assert!(eff.contains(&CallEffect::SendSignal(CallSignalCode::EndCall)));
        assert!(eff.contains(&CallEffect::StopZrtpAndMedia {
            send_end_call_pkt: true
        }));

        let eff = s.apply(CallEvent::TeardownComplete).unwrap();
        assert_eq!(s.state(), CallState::Idle);
        assert!(eff.contains(&CallEffect::SendSignal(CallSignalCode::LogEndCall)));
        assert!(eff.contains(&CallEffect::CallFinished {
            call_id: 100,
            reason: CallEndReason::Normal
        }));
    }

    #[test]
    fn incoming_call_lifecycle_and_single_call_invariant() {
        let mut s = CallSession::new();
        let eff = s
            .apply(CallEvent::IncomingInvite {
                call_id: 200,
                sess_id: "sess-200".to_string(),
                peer_id: "user-1".to_string(),
                srtp_mode: 1,
            })
            .unwrap();
        assert_eq!(s.state(), CallState::IncomingRinging);
        assert!(!eff.contains(&CallEffect::SendSignal(CallSignalCode::Request)));
        assert!(eff.contains(&CallEffect::SendSignal(CallSignalCode::RingRing)));

        let dup = s
            .apply(CallEvent::IncomingInvite {
                call_id: 200,
                sess_id: "sess-200".to_string(),
                peer_id: "user-1".to_string(),
                srtp_mode: 1,
            })
            .unwrap();
        assert!(dup.is_empty());

        let busy = s
            .apply(CallEvent::IncomingInvite {
                call_id: 201,
                sess_id: "sess-201".to_string(),
                peer_id: "user-3".to_string(),
                srtp_mode: 1,
            })
            .unwrap();
        assert_eq!(
            busy,
            vec![CallEffect::RejectBusy {
                call_id: 201,
                sess_id: "sess-201".to_string(),
                peer_id: "user-3".to_string(),
            }]
        );
        assert_eq!(s.call_id(), Some(200));

        s.apply(CallEvent::AcceptIncoming { call_id: 200 }).unwrap();
        assert_eq!(s.state(), CallState::Connecting);
        s.apply(CallEvent::MediaReady { call_id: 200 }).unwrap();
        assert_eq!(s.state(), CallState::Active);

        let first_end = s.apply(CallEvent::LocalEnd).unwrap();
        assert!(!first_end.is_empty());
        let second_end = s.apply(CallEvent::PeerEnded { call_id: 200 }).unwrap();
        assert!(second_end.is_empty());
        assert_eq!(s.state(), CallState::Ending);
    }

    #[test]
    fn incoming_call_answered_on_another_device_ends_silently_without_signals() {
        let mut s = CallSession::new();
        s.apply(CallEvent::IncomingInvite {
            call_id: 300,
            sess_id: "sess-300".to_string(),
            peer_id: "user-1".to_string(),
            srtp_mode: 1,
        })
        .unwrap();
        assert_eq!(s.state(), CallState::IncomingRinging);

        let end_effs = s
            .apply(CallEvent::PeerAnswered {
                call_id: 300,
                accepted: true,
            })
            .unwrap();
        assert_eq!(
            end_effs,
            vec![
                CallEffect::StateChanged(CallState::Ending),
                CallEffect::StopZrtpAndMedia {
                    send_end_call_pkt: false
                },
            ]
        );
        assert_eq!(s.state(), CallState::Ending);

        let idle_effs = s.apply(CallEvent::TeardownComplete).unwrap();
        assert_eq!(
            idle_effs,
            vec![
                CallEffect::CallFinished {
                    call_id: 300,
                    reason: CallEndReason::HandledElsewhere,
                },
                CallEffect::StateChanged(CallState::Idle),
            ]
        );
        assert_eq!(s.state(), CallState::Idle);
    }
}

#[cfg(test)]
mod video_lifecycle_tests {
    use super::*;

    #[test]
    fn video_camera_lifecycle_transitions_and_resets_with_single_call_guard() {
        let mut s = CallSession::new();
        assert!(!s.is_video());
        assert!(!s.is_camera_enabled());

        // Camera toggle while Idle is a no-op.
        let idle_eff = s
            .apply(CallEvent::SetCameraEnabled { enabled: true })
            .expect("idle camera toggle");
        assert!(idle_eff.is_empty());

        s.apply(CallEvent::StartOutgoing {
            call_id: 701,
            sess_id: "sess_v1".into(),
            peer_id: "peer_a".into(),
            srtp_mode: 1,
        })
        .expect("start outgoing");
        s.apply(CallEvent::PeerAnswered {
            call_id: 701,
            accepted: true,
        })
        .expect("peer answered");
        assert_eq!(s.state(), CallState::Connecting);

        let cam_on = s
            .apply(CallEvent::SetCameraEnabled { enabled: true })
            .expect("enable camera");
        assert_eq!(
            cam_on,
            vec![
                CallEffect::CameraChanged(true),
                CallEffect::SendSignal(CallSignalCode::Conf),
            ]
        );
        assert!(s.is_video());
        assert!(s.is_camera_enabled());

        // INV-7: single active call guard still rejects second outgoing call.
        assert!(s
            .apply(CallEvent::StartOutgoing {
                call_id: 702,
                sess_id: "sess_v2".into(),
                peer_id: "peer_b".into(),
                srtp_mode: 1,
            })
            .is_err());

        // INV-7: concurrent incoming invite must emit RejectBusy.
        let busy = s
            .apply(CallEvent::IncomingInvite {
                call_id: 703,
                sess_id: "sess_v3".into(),
                peer_id: "peer_c".into(),
                srtp_mode: 1,
            })
            .expect("busy incoming");
        assert!(matches!(busy.as_slice(), [CallEffect::RejectBusy { .. }]));

        s.apply(CallEvent::MediaReady { call_id: 701 })
            .expect("media ready");
        assert_eq!(s.state(), CallState::Active);

        s.apply(CallEvent::SetCameraEnabled { enabled: false })
            .expect("disable camera");
        assert!(!s.is_camera_enabled());
        assert!(s.is_video());

        s.apply(CallEvent::LocalEnd).expect("local end");
        s.apply(CallEvent::TeardownComplete).expect("teardown");
        assert_eq!(s.state(), CallState::Idle);
        assert!(!s.is_video());
        assert!(!s.is_camera_enabled());
    }

    #[test]
    fn screen_share_lifecycle_transitions_and_single_call_guard() {
        let mut s = CallSession::new();
        assert!(!s.is_screen_sharing());

        // Ignored while Idle.
        let idle = s
            .apply(CallEvent::SetScreenShareEnabled { enabled: true })
            .expect("idle screen share");
        assert!(idle.is_empty());

        s.apply(CallEvent::StartOutgoing {
            call_id: 801,
            sess_id: "sess_s1".into(),
            peer_id: "peer_a".into(),
            srtp_mode: 1,
        })
        .expect("start outgoing");
        s.apply(CallEvent::PeerAnswered {
            call_id: 801,
            accepted: true,
        })
        .expect("peer answered");
        s.apply(CallEvent::MediaReady { call_id: 801 })
            .expect("media ready");

        let start_eff = s
            .apply(CallEvent::SetScreenShareEnabled { enabled: true })
            .expect("start screen share");
        assert_eq!(
            start_eff,
            vec![
                CallEffect::ScreenShareChanged(true),
                CallEffect::SendSignal(CallSignalCode::Conf),
            ]
        );
        assert!(s.is_screen_sharing());
        assert!(s.is_video());

        // INV-7: concurrent incoming invite must be rejected as busy while sharing screen.
        let busy = s
            .apply(CallEvent::IncomingInvite {
                call_id: 802,
                sess_id: "sess_s2".into(),
                peer_id: "peer_b".into(),
                srtp_mode: 1,
            })
            .expect("busy incoming");
        assert!(matches!(busy.as_slice(), [CallEffect::RejectBusy { .. }]));

        let stop_eff = s
            .apply(CallEvent::SetScreenShareEnabled { enabled: false })
            .expect("stop screen share");
        assert_eq!(
            stop_eff,
            vec![
                CallEffect::ScreenShareChanged(false),
                CallEffect::SendSignal(CallSignalCode::Conf),
            ]
        );
        assert!(!s.is_screen_sharing());

        s.apply(CallEvent::LocalEnd).expect("local end");
        s.apply(CallEvent::TeardownComplete).expect("teardown");
        assert!(!s.is_screen_sharing());
        assert!(!s.is_video());
    }
}
