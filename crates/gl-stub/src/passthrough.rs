//! Pass-through placement (docs/02-components.md …): validate where the embedded
//! original kernel will be copied before any byte moves. The decision is pure
//! and host-tested; the firmware copies/jumps only for a validated plan.

use crate::layout::PLACEMENT_ALIGN;

/// A validated copy plan (2 MiB-aligned base + `text_offset`, disjoint
/// from the running stub image).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PassThroughPlan {
    /// Absolute placement address of the kernel image start (= 2 MiB-aligned
    /// base + the header's `text_offset`).
    pub target: u64,
    /// Kernel blob size in bytes.
    pub size: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacementError {
    /// Target/size not baked (structural slots are zero).
    NotBaked,
    /// `target` is not `2 MiB-aligned base + text_offset`.
    Unaligned,
    /// Copy range overlaps the running stub image.
    OverlapsImage,
    /// `target + size` overflows the address space.
    Overflow,
}

/// Validate the baked placement (docs/01-architecture.md rule, docs/02-components.md).
///
/// - `text_offset` / `image_size` come from the stub's own Image header
///   (bytes 0x08/0x10 — the same header the stock bootloader accepted).
/// - `image_base` is the runtime address of the stub image start and
///   `image_size` its total loaded length; the copy must not touch it
///   (the stub is still executing from there).
// spec: docs/02-components.md + docs/01-architecture.md
pub fn plan(
    text_offset: u64,
    image_base: u64,
    image_size: u64,
    target: u64,
    size: u64,
) -> Result<PassThroughPlan, PlacementError> {
    if target == 0 || size == 0 {
        return Err(PlacementError::NotBaked);
    }
    // : the kernel image start must sit at (2 MiB-aligned base) + text_offset.
    let aligned = target
        .checked_sub(text_offset)
        .is_some_and(|b| b % PLACEMENT_ALIGN == 0);
    if !aligned {
        return Err(PlacementError::Unaligned);
    }
    let end = match target.checked_add(size) {
        Some(e) => e,
        None => return Err(PlacementError::Overflow),
    };
    // Disjoint from the running image: [image_base, image_base+image_size)
    // vs [base, end). The kernel must be placed strictly elsewhere.
    let img_end = match image_base.checked_add(image_size) {
        Some(e) => e,
        None => return Err(PlacementError::Overflow),
    };
    if target < img_end && image_base < end {
        return Err(PlacementError::OverlapsImage);
    }
    Ok(PassThroughPlan { target, size })
}

#[cfg(test)]
mod tests {
    use super::{PassThroughPlan, PlacementError};
    use crate::layout::PLACEMENT_ALIGN as A2M;

    // qemu-virt values used by the test: stub loaded at 0x40080000
    // (RAM base + text_offset), kernel target from the board profile
    // image_addrs.kernel = 0x48000000 (both UNVERIFIED until the QEMU run).
    const IMG_BASE: u64 = 0x4008_0000;
    const IMG_SIZE: u64 = 64 * 1024;
    const TARGET: u64 = 0x4800_0000;

    #[test]
    fn accepts_the_documented_qemu_placement() {
        // text_offset = 0 for the test guest → target must be 2 MiB aligned.
        assert_eq!(
            super::plan(0, IMG_BASE, IMG_SIZE, TARGET, 0x1000),
            Ok(PassThroughPlan {
                target: TARGET,
                size: 0x1000
            })
        );
        // text_offset = 0x80000 (Linux convention): target must be base+0x80000.
        let t = A2M + 0x8_0000;
        assert_eq!(
            super::plan(0x8_0000, IMG_BASE, IMG_SIZE, t, 0x1000),
            Ok(PassThroughPlan {
                target: t,
                size: 0x1000
            })
        );
    }

    #[test]
    fn rejects_unbaked_or_unaligned_slots() {
        // spec: docs/02-components.md (placement rule)
        assert_eq!(
            super::plan(0, IMG_BASE, IMG_SIZE, 0, 0x1000),
            Err(PlacementError::NotBaked)
        );
        assert_eq!(
            super::plan(0, IMG_BASE, IMG_SIZE, TARGET, 0),
            Err(PlacementError::NotBaked)
        );
        assert_eq!(
            super::plan(0, IMG_BASE, IMG_SIZE, TARGET + 4, 0x1000),
            Err(PlacementError::Unaligned)
        );
        assert_eq!(
            super::plan(0x8_0000, IMG_BASE, IMG_SIZE, TARGET, 0x1000),
            Err(PlacementError::Unaligned)
        );
    }

    #[test]
    fn rejects_overlap_with_the_running_image() {
        // The stub executes from its own image — copying over it would corrupt
        // the pass-through itself. IMG_BASE = 0x40000000 + 0x80000,
        // so target == image base is aligned *with* text_offset 0x80000.
        assert_eq!(
            super::plan(0x8_0000, IMG_BASE, IMG_SIZE, IMG_BASE, 0x1000),
            Err(PlacementError::OverlapsImage)
        );
        // An aligned 2 MiB base whose range swallows the image also overlaps.
        assert_eq!(
            super::plan(0, IMG_BASE, IMG_SIZE, 0x4000_0000, 0x10_0000),
            Err(PlacementError::OverlapsImage)
        );
        // kernel range ending exactly at the image base is fine
        let below = 0x4000_0000; // 2 MiB aligned, ends below IMG_BASE
        assert!(below % A2M == 0);
        assert!(super::plan(0, IMG_BASE, IMG_SIZE, below, 0x1000).is_ok());
    }

    #[test]
    fn rejects_overflow() {
        // aligned target whose end overflows the address space
        let max_aligned = !(A2M - 1);
        assert_eq!(
            super::plan(0, IMG_BASE, IMG_SIZE, max_aligned, A2M),
            Err(PlacementError::Overflow)
        );
    }
}
