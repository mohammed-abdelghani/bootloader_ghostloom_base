//! GL-Link protocol (docs/07-gl-link-and-host-tools.md): byte-stream transport (UART/USB CDC/TCP) with
//! COBS framing delimited by `0x00`, per-frame CRC32C, channels and message
//! types. Any incompatible wire change requires an ADR + version bump
//! (docs/07-gl-link-and-host-tools.md).
//!
//! Message-type and error-code numeric ids are not fixed in docs/07-gl-link-and-host-tools.md; the
//! values in [`msgs`] are the provisional assignment made by and are
//! documented back into docs/07-gl-link-and-host-tools.md before the first wire release.

#![cfg_attr(not(feature = "std"), no_std)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]
extern crate alloc;

#[cfg(feature = "std")]
extern crate std;

pub mod cobs;
pub mod crc32c;
pub mod device;
pub mod frame;
pub mod handshake;
pub mod lz4;
pub mod msgs;
pub mod payload;
pub mod sha256;
#[cfg(feature = "std")]
pub mod transport;

pub use frame::{
    Decoder, FLAG_ACK_REQ, FLAG_AUTH, FLAG_COMPRESSED, Frame, FrameError, MTU_DEFAULT,
    PROTOCOL_VERSION,
};
pub use handshake::{
    DeviceHandshake, DeviceInfo, HANDSHAKE_TIMEOUT_MS, HandshakeError, HandshakeResult,
    HostHandshake, LINK_WINDOW_DEFAULT, device_link,
};
pub use msgs::{Channel, Direction, ErrorCode, MsgType};
pub use payload::{
    CAP_AUTH, CAP_CONSOLE, CAP_DEBUG, CAP_FILE, CAP_SESSION, CAP_TRACE, Counter, ErrorMsg, Hello,
    HelloAck, LINK_KEEP, LinkParam, MATURITY_EXPERIMENTAL, MATURITY_TESTED, MATURITY_VERIFIED,
    PayloadError,
};

/// Host-side trait re-exports: host tools drive transports through
/// `gl_link::open_link` without taking a direct gl-hal dependency
/// (docs/04-development.md keeps gl-hal out of host crates).
#[cfg(feature = "std")]
pub use gl_hal::{ByteLink, Console, LinkError};

#[cfg(feature = "std")]
pub use transport::{TcpLink, UartLink, open_link};

/// Device-side GL-Link session state machine + image sink (moved from
/// gl-runtime so host/sim tools can drive the same code path — docs/10-design-decisions.md).
pub use device::{
    DeviceSession, ImageSink, NAK_BAD_OFFSET, NAK_BAD_ROLE, NAK_BUSY, NAK_SHA, NAK_TOO_BIG,
    SessionError,
};

/// SHA-256 re-export (moved from gl-core so gl-link stays self-contained;
/// gl-core keeps a compatible re-export).
pub use sha256::{Sha256, sha256, sha256_hex};

/// Wire CRC-32C helper re-export (same algorithm as gl-ghost's shadow header).
pub use crc32c::crc32c;
