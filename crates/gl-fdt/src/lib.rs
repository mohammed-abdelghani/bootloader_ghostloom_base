//! Flattened Device Tree (DTB) reading and editing.
//!
//! GhostLoom edits the previous stage's DTB before handoff (docs/01-architecture.md):
//! `/chosen` bootargs and initrd, `reserved-memory` for the Ghost region,
//! disabling storage nodes for G1 (docs/09-security-model.md), and the `ghostloom,session`
//! node. All numeric cells in FDT are big-endian; the structure block tokens
//! follow DT spec v17. Editing is done by parse → mutate → re-serialize.

#![no_std]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]
extern crate alloc;

pub mod edit;
pub mod error;
pub mod parse;
pub mod ser;

pub use edit::DeviceTree;
pub use error::FdtError;
pub use parse::Node;
