//! Typed errors for the Ghost Layer (CONTRIBUTING.md).

use core::fmt;

/// Errors returned by [`GhostLayer`](crate::GhostLayer) and the shadow store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GhostError {
    /// Backing device I/O failure (surfaced, never retried into a write path).
    Backing(gl_hal::BlkError),
    /// Shadow region exhausted and the `on_full` policy aborted the write.
    Full,
    /// The configured `on_full` policy needs a capability not built in this
    /// image (LZ4 compression pending docs/10-design-decisions.md vetting, Remote Ghost phase 4).
    PolicyUnsupported,
    /// Invalid configuration (block shift, budget, region size).
    BadConfig,
    /// Buffer not block-aligned or wrong size.
    BadBuffer,
    /// LBA range outside the backing device.
    BadLba,
    /// Shadow header magic/CRC invalid (fail-safe: wipe and warn).
    HeaderCorrupt,
    /// Export sink rejected the stream.
    ExportSink,
    /// Checkpoint/branch id does not exist in this layer chain.
    UnknownCheckpoint,
}

impl fmt::Display for GhostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Backing(e) => core::write!(f, "backing i/o error: {e}"),
            Self::Full => f.write_str("ghost layer full (on_full policy aborted)"),
            Self::PolicyUnsupported => f.write_str("on_full policy unavailable in this build"),
            Self::BadConfig => f.write_str("invalid ghost config"),
            Self::BadBuffer => f.write_str("bad buffer alignment/size"),
            Self::BadLba => f.write_str("lba range outside backing"),
            Self::HeaderCorrupt => f.write_str("shadow header corrupt"),
            Self::ExportSink => f.write_str("export sink failed"),
            Self::UnknownCheckpoint => f.write_str("unknown checkpoint/branch id"),
        }
    }
}

impl From<gl_hal::BlkError> for GhostError {
    fn from(e: gl_hal::BlkError) -> Self {
        Self::Backing(e)
    }
}
