//! Typed errors for the HAL traits (CONTRIBUTING.md: typed enum per crate).

use core::fmt;

/// Errors for block device operations (`BlockRead`/`BlockWrite`).
// spec: docs/01-architecture.md (errors surface as I/O failures; never fall back to a write path).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlkError {
    /// Device reported an I/O failure while servicing the request.
    Io,
    /// Requested LBA range is outside the device.
    BadLba,
    /// Buffer is not a multiple of the block size, or too small.
    BadBuffer,
    /// Device is busy and cannot service the request now.
    Busy,
    /// Operation is not supported by this device.
    Unsupported,
}

impl fmt::Display for BlkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io => f.write_str("block i/o error"),
            Self::BadLba => f.write_str("bad lba range"),
            Self::BadBuffer => f.write_str("bad buffer alignment/size"),
            Self::Busy => f.write_str("device busy"),
            Self::Unsupported => f.write_str("unsupported operation"),
        }
    }
}

/// Errors for `ByteLink` transports (UART/USB/TCP carry GL-Link).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkError {
    /// No data available right now (poll again later).
    WouldBlock,
    /// Transport reported an I/O failure.
    Io,
    /// Transport is not configured/closed.
    Closed,
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WouldBlock => f.write_str("no data available"),
            Self::Io => f.write_str("link i/o error"),
            Self::Closed => f.write_str("link closed"),
        }
    }
}

/// Errors for hardware sensors (read-only monitoring, docs/09-security-model.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SensorError {
    /// Sensor not present or not readable now.
    Unavailable,
    /// Reading returned an implausible/invalid value.
    BadValue,
}

impl fmt::Display for SensorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => f.write_str("sensor unavailable"),
            Self::BadValue => f.write_str("sensor bad value"),
        }
    }
}

/// Errors for framebuffer operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FbError {
    /// Flush not supported by this panel (e.g. direct-render memory).
    Unsupported,
    /// Rectangle lies outside the framebuffer.
    OutOfBounds,
    /// Display refresh transport failed.
    Io,
}

impl fmt::Display for FbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("flush unsupported"),
            Self::OutOfBounds => f.write_str("rect out of bounds"),
            Self::Io => f.write_str("display flush i/o error"),
        }
    }
}
