//! MMU measurement payload (docs/10-design-decisions.md) — the shared
//! implementation lives in `boards/_shared/mmu-bench.rs` and is included
//! below with this board's `DEVICE_DESC` bound as `board` (include! cannot
//! carry `#![...]` crate attributes, so the shim holds them).

#![no_std]
#![no_main]

extern crate alloc;

use qemu_virt_aarch64_board as board;

include!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../boards/_shared/mmu-bench.rs"
));
