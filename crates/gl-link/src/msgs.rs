//! Channels (docs/07-gl-link-and-host-tools.md — numeric ids fixed by the spec) and message types
//! (docs/07-gl-link-and-host-tools.md — numeric ids are the provisional assignment, to be
//! recorded in docs/07-gl-link-and-host-tools.md before the first wire release).

/// GL-Link channels (docs/07-gl-link-and-host-tools.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Control = 0,
    Console = 1,
    Log = 2,
    File = 3,
    Trace = 4,
    Debug = 5,
}

impl Channel {
    pub const fn id(self) -> u8 {
        self as u8
    }

    pub fn from_id(id: u8) -> Option<Self> {
        match id {
            0 => Some(Self::Control),
            1 => Some(Self::Console),
            2 => Some(Self::Log),
            3 => Some(Self::File),
            4 => Some(Self::Trace),
            5 => Some(Self::Debug),
            _ => None,
        }
    }
}

/// Message direction (docs/07-gl-link-and-host-tools.md): م→ج = HostToDevice, ج→م = DeviceToHost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    HostToDevice,
    DeviceToHost,
    Both,
}

/// Message types (docs/07-gl-link-and-host-tools.md). Numeric ids below are provisional (see crate
/// docs); channel/direction pairs follow the spec table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum MsgType {
    Hello = 0x01,
    HelloAck = 0x02,
    Ping = 0x03,
    Pong = 0x04,
    LinkParam = 0x05,
    SessionOpen = 0x10,
    SessionState = 0x11,
    SessionClose = 0x12,
    Error = 0x13,
    ConsoleData = 0x20,
    LogEvent = 0x21,
    FileBegin = 0x30,
    FileChunk = 0x31,
    FileEnd = 0x32,
    FileAck = 0x33,
    FileNak = 0x34,
    /// : LZ4-block-compressed chunk (payload: id+offset+raw_len+data).
    FileChunkZ = 0x35,
    /// : device already staged this exact file (id+sha256) — skip.
    FileSkip = 0x36,
    TraceRecord = 0x40,
    DebugPacket = 0x50,
}

impl MsgType {
    pub const fn id(self) -> u8 {
        self as u8
    }

    pub fn from_id(id: u8) -> Option<Self> {
        match id {
            0x01 => Some(Self::Hello),
            0x02 => Some(Self::HelloAck),
            0x03 => Some(Self::Ping),
            0x04 => Some(Self::Pong),
            0x05 => Some(Self::LinkParam),
            0x10 => Some(Self::SessionOpen),
            0x11 => Some(Self::SessionState),
            0x12 => Some(Self::SessionClose),
            0x13 => Some(Self::Error),
            0x20 => Some(Self::ConsoleData),
            0x21 => Some(Self::LogEvent),
            0x30 => Some(Self::FileBegin),
            0x31 => Some(Self::FileChunk),
            0x32 => Some(Self::FileEnd),
            0x33 => Some(Self::FileAck),
            0x34 => Some(Self::FileNak),
            0x35 => Some(Self::FileChunkZ),
            0x36 => Some(Self::FileSkip),
            0x40 => Some(Self::TraceRecord),
            0x50 => Some(Self::DebugPacket),
            _ => None,
        }
    }

    /// The channel this message travels on per docs/07-gl-link-and-host-tools.md.
    pub const fn channel(self) -> Channel {
        match self {
            Self::ConsoleData => Channel::Console,
            Self::LogEvent => Channel::Log,
            Self::FileBegin
            | Self::FileChunk
            | Self::FileChunkZ
            | Self::FileEnd
            | Self::FileAck
            | Self::FileSkip
            | Self::FileNak => Channel::File,
            Self::TraceRecord => Channel::Trace,
            Self::DebugPacket => Channel::Debug,
            _ => Channel::Control,
        }
    }

    /// Direction per docs/07-gl-link-and-host-tools.md (م = host, ج = device).
    pub const fn direction(self) -> Direction {
        match self {
            Self::Hello
            | Self::SessionOpen
            | Self::FileBegin
            | Self::FileChunk
            | Self::FileChunkZ
            | Self::FileEnd => Direction::HostToDevice,
            Self::HelloAck
            | Self::SessionState
            | Self::Error
            | Self::LogEvent
            | Self::FileAck
            | Self::FileSkip
            | Self::FileNak
            | Self::TraceRecord => Direction::DeviceToHost,
            _ => Direction::Both,
        }
    }
}

/// Error codes carried in `ERROR` payloads (docs/07-gl-link-and-host-tools.md). Numeric ids are the
/// provisional assignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    Eproto,
    ECrc,
    ENotSup,
    EBusy,
    ENospc,
    EProfile,
    EGuard,
    EVerify,
    ETimeout,
}

impl ErrorCode {
    pub const fn code(self) -> u8 {
        match self {
            Self::Eproto => 1,
            Self::ECrc => 2,
            Self::ENotSup => 3,
            Self::EBusy => 4,
            Self::ENospc => 5,
            Self::EProfile => 6,
            Self::EGuard => 7,
            Self::EVerify => 8,
            Self::ETimeout => 9,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Eproto => "EPROTO",
            Self::ECrc => "ECRC",
            Self::ENotSup => "ENOTSUP",
            Self::EBusy => "EBUSY",
            Self::ENospc => "ENOSPC",
            Self::EProfile => "EPROFILE",
            Self::EGuard => "EGUARD",
            Self::EVerify => "EVERIFY",
            Self::ETimeout => "ETIMEOUT",
        }
    }

    pub fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Eproto),
            2 => Some(Self::ECrc),
            3 => Some(Self::ENotSup),
            4 => Some(Self::EBusy),
            5 => Some(Self::ENospc),
            6 => Some(Self::EProfile),
            7 => Some(Self::EGuard),
            8 => Some(Self::EVerify),
            9 => Some(Self::ETimeout),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_roundtrip() {
        for id in 0..=5u8 {
            let c = match Channel::from_id(id) {
                Some(c) => c,
                None => panic!("channel {id} missing"),
            };
            assert_eq!(c.id(), id);
        }
        assert_eq!(Channel::from_id(6), None);
    }

    #[test]
    fn message_ids_are_unique_and_map_back() {
        let all = [
            MsgType::Hello,
            MsgType::HelloAck,
            MsgType::Ping,
            MsgType::Pong,
            MsgType::LinkParam,
            MsgType::SessionOpen,
            MsgType::SessionState,
            MsgType::SessionClose,
            MsgType::Error,
            MsgType::ConsoleData,
            MsgType::LogEvent,
            MsgType::FileBegin,
            MsgType::FileChunk,
            MsgType::FileEnd,
            MsgType::FileAck,
            MsgType::FileNak,
            MsgType::TraceRecord,
            MsgType::DebugPacket,
        ];
        for (i, m) in all.iter().enumerate() {
            for other in &all[i + 1..] {
                assert_ne!(m.id(), other.id(), "duplicate id for {m:?} and {other:?}");
            }
            assert_eq!(MsgType::from_id(m.id()), Some(*m));
        }
        assert_eq!(MsgType::from_id(0xEE), None);
    }

    #[test]
    fn error_codes_roundtrip() {
        for code in 1..=9u8 {
            let e = match ErrorCode::from_code(code) {
                Some(e) => e,
                None => panic!("code {code} missing"),
            };
            assert_eq!(e.code(), code);
        }
        assert_eq!(ErrorCode::from_code(0), None);
        assert_eq!(ErrorCode::from_code(10), None);
    }

    #[test]
    fn directions_follow_spec_table() {
        assert_eq!(MsgType::Hello.direction(), Direction::HostToDevice);
        assert_eq!(MsgType::HelloAck.direction(), Direction::DeviceToHost);
        assert_eq!(MsgType::Ping.direction(), Direction::Both);
        assert_eq!(MsgType::ConsoleData.direction(), Direction::Both);
        assert_eq!(MsgType::FileChunk.direction(), Direction::HostToDevice);
        assert_eq!(MsgType::FileAck.direction(), Direction::DeviceToHost);
        assert_eq!(MsgType::LogEvent.direction(), Direction::DeviceToHost);
    }
}
