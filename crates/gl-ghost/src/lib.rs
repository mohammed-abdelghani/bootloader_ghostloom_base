//! GhostLoom Ghost Layer (docs/05): copy-on-write RAM layer chain in front of
//! a read-only backing device.
//!
//! Type-level safety (INV-1): [`GhostLayer`] is generic over `B:
//! gl_hal::BlockRead` only, so no expression inside `gl-ghost` can write to
//! the backing. `BlockWrite` exists only behind `gl-hal`'s `write` feature and
//! is usable only by `gl-promote` (scripts/check-write-paths.sh).
//!
//! Semantics follow docs/05 §5 (read-your-writes, RMW for partial writes,
//! flush never touches backing, discard/zero never touch backing), §6 (layer
//! chain, checkpoints, rollback, branches) and §8 (on_full policies).
//! Compression (LZ4, ADR-0008) and Remote Ghost spill are phase-3/4 features;
//! their `on_full` policies return [`GhostError::PolicyUnsupported`] until the
//! dependencies are vetted (docs/13 §7).

#![no_std]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]
extern crate alloc;

pub mod chaos;
pub mod crc32c;
pub mod error;
pub mod header;
pub mod layer;
pub mod trace;

pub use chaos::{ChaosConfig, FaultyBlockRead};
pub use error::GhostError;
pub use header::{
    FLAG_COMPRESSED, FLAG_DIRTY_SHUTDOWN, FLAG_WARM_SURVIVE, HEADER_SIZE, MAGIC, ShadowHeader,
};
pub use layer::{
    Branch, BranchId, CheckpointId, ExportSink, GhostConfig, GhostLayer, GhostStats, OnFull,
    PageState,
};
pub use trace::{
    Trace, TraceOp, TraceRecord, TraceSink, TracedGhostLayer, VecSink, err_code, replay,
};
