//! GL-Link protocol (docs/10): byte-stream transport (UART/USB CDC/TCP) with
//! COBS framing delimited by `0x00`, per-frame CRC32C, channels and message
//! types. Any incompatible wire change requires an ADR + version bump
//! (docs/10 §1/§7).
//!
//! Message-type and error-code numeric ids are not fixed in docs/10; the
//! values in [`msgs`] are the provisional assignment made by P0-05 and are
//! documented back into docs/10 §3 (INV-10) before the first wire release.

#![no_std]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]
extern crate alloc;

pub mod cobs;
pub mod crc32c;
pub mod frame;
pub mod msgs;

pub use frame::{
    Decoder, FLAG_ACK_REQ, FLAG_AUTH, FLAG_COMPRESSED, Frame, FrameError, MTU_DEFAULT,
    PROTOCOL_VERSION,
};
pub use msgs::{Channel, Direction, ErrorCode, MsgType};

/// Wire CRC-32C helper re-export (same algorithm as gl-ghost's shadow header).
pub use crc32c::crc32c;
