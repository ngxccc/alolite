pub const MSG_CONTROL: u8 = 0x01;

pub const MSG_SERVER_REPLY: u8 = 0x02;

pub const MSG_AUDIO_RTP_UP: u8 = 0x03;

pub const MSG_AUDIO_RTP_DOWN: u8 = 0x04;

pub const MSG_AUDIO_RTCP_UP: u8 = 0x05;

pub const MSG_MEDIA_07_UP: u8 = 0x07;

pub const MSG_VIDEO_RTP_UP: u8 = 0x0d;

pub const MSG_VIDEO_DOWN: u8 = 0x0e;

pub const MSG_VIDEO_RTCP_UP: u8 = 0x0f;

pub const MSG_P2P_EXT: u8 = 0x7f;

pub const CONTROL_HEADER_LEN: usize = 21;

pub const P2P_HEADER_LEN: usize = 9;
