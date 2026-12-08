#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum ZrtpCmd {
    Ping = 2,
    EndCall = 3,
    Echo = 5,
    InitCallCaller = 11,
    InitCallCallee = 12,
    ChangeAddress = 14,
    ReqForward = 32,
    GroupMessage = 33,
    RoomUpdated = 50,
    InitZaviPing = 51,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ReqForwardSubCmd {
    CodecStepDown = 1,
    StopP2p = 2,
    RestartP2p = 3,
    PartnerCamOff = 4,
    PartnerCamOn = 5,
    PartnerCamPaused = 6,
    ChannelPrime = 8,
    LinkHeartbeat = 10,
    VideoQualityConfig = 12,
    VideoQualityRequest = 13,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum P2pKind {
    Bind = 1,
    BindPeer = 2,
    BindAnswer = 3,
    Keepalive = 4,
    Signal = 5,
    Audio = 6,
    AudioRtcp = 7,
    Video = 8,
    VideoRtcp = 9,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum P2pSignalSubCmd {
    Start = 1,
    Stop = 2,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlBody {
    SessId(String),
    EndCall {
        call_id: u32,
    },
    Echo(String),
    InitCall {
        call_id: u32,
        peer_uid: u32,
        sess_id: String,
        extra: Option<String>,
    },
    Empty,
    ForwardPrime([u8; 8]),
    LinkHeartbeat([u32; 6]),
    RoomUpdated(Vec<u32>),
    InitZaviPing {
        field0: u32,
        field1: u32,
        sess_id: String,
        extra: Option<String>,
    },
    Raw(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum P2pBody {
    Bind {
        seq: u16,
        cand_index: u32,
    },
    BindPeer {
        seq: u16,
        cand_index: u32,
        addr: String,
    },
    BindAnswer {
        seq: u16,
        cand_index: u32,
        addr: String,
    },
    /// `sub_cmd`: `1` = ping, `2` = pong.
    Keepalive {
        sub_cmd: u8,
        seq: u32,
        payload: Vec<u8>,
    },
    /// `sub_cmd`: `1` = start, `2` = stop.
    Signal {
        sub_cmd: u8,
        seq: u32,
    },
    Media(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZRTPPacket {
    Control {
        is_reply: bool,
        magic: u8,
        field02: u32,
        seq: u32,
        uid: u32,
        token: u32,
        cmd: u16,
        sub_cmd: u8,
        body: ControlBody,
    },
    P2p {
        magic: u8,
        sender_role: u8,
        call_id: u32,
        kind: P2pKind,
        body: P2pBody,
    },
    RelayMediaUp {
        msg_type: u8,
        server_token: u32,
        payload: Vec<u8>,
    },
    RelayMediaDown {
        msg_type: u8,
        payload: Vec<u8>,
    },
}
