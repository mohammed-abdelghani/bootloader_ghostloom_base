//! QEMU boot-path prep (docs/04 §6 S5–S7, `board-qemu` only).
//!
//! Guest images sit in RAM at the profile `image_addrs` once the QEMU
//! `loader` devices have run (`cargo xtask qemu --kernel/--dtb/--initrd`).
//! This module runs gl-core's preflight + guest-DTB preparation on them and
//! prints the resulting [`gl_core::BootPlan`], then parks before handoff.
//!
//! Until the GL-Link session (S3–S5) exists, the session id is zero and the
//! initrd range is empty — both are session inputs delivered over the link,
//! not board facts. `image_size == 0` in the kernel header reserves one page
//! for the disjointness check, the same convention as `gl_loader::place_kernel`.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write as _;
use gl_core::{BootInputs, BootPlan, prepare_boot_ram};
use gl_profile::{DtbRules, El, ImageAddrs, Memory, RamRegion};

const KERNEL_HEADER_LEN: usize = 0x40;
/// Upper bound for the kernel span slice when `image_size` is known; the
/// slice is never copied, it only feeds the preflight disjointness check.
const KERNEL_SPAN_MAX: usize = 64 * 1024 * 1024;
/// FDT header is 40 bytes; `totalsize` (u32 BE at offset 4) sizes the blob.
const FDT_MAGIC: [u8; 4] = [0xd0, 0x0d, 0xfe, 0xed];
const FDT_HEADER_LEN: usize = 8;

fn emit(console: &mut dyn gl_hal::Console, args: core::fmt::Arguments<'_>) {
    let mut s = String::new();
    let _ = s.write_fmt(args);
    s.push_str("\r\n");
    console.write(s.as_bytes());
}

fn has_fdt(addr: u64) -> bool {
    // SAFETY: `addr` is a board-declared RAM/loader address inside the first
    // RAM region; the first 4 bytes are always mapped.
    let b = unsafe { crate::arch::slice_at(addr, 4) };
    b == FDT_MAGIC
}

/// Exact DTB size from the FDT `totalsize` field, clamped to the loader's
/// 2 MiB placement limit. Falls back to the limit when the field is bogus —
/// `DeviceTree::parse` then reports the real error.
fn dtb_len(addr: u64) -> usize {
    // SAFETY: `addr` passed `has_fdt`, so at least the 8-byte header is mapped.
    let h = unsafe { crate::arch::slice_at(addr, FDT_HEADER_LEN) };
    let size = u32::from_be_bytes(<[u8; 4]>::try_from(&h[4..8]).unwrap_or([0; 4])) as usize;
    if (40..=gl_loader::DTB_MAX as usize).contains(&size) {
        size
    } else {
        gl_loader::DTB_MAX as usize
    }
}

fn image_addrs() -> ImageAddrs {
    ImageAddrs {
        kernel: board_qemu::IMAGE_KERNEL_ADDR,
        dtb: board_qemu::IMAGE_DTB_ADDR,
        initrd: board_qemu::IMAGE_INITRD_ADDR,
    }
}

fn memory() -> Memory {
    Memory {
        ram: alloc::vec![RamRegion {
            base: board_qemu::RAM_BASE,
            size: board_qemu::RAM_SIZE,
        }],
        forbidden_ranges: Vec::new(),
        image_addrs: image_addrs(),
    }
}

/// G1 `dtb_rules` mirrored from profile.yaml `guard.dtb_rules` via the board
/// package (the firmware has no YAML parser before the session is up).
fn dtb_rules() -> DtbRules {
    DtbRules {
        disable_nodes: board_qemu::G1_DISABLE_NODES
            .iter()
            .map(|s| String::from(*s))
            .collect(),
        remove_aliases: Vec::new(),
        add_reserved: Vec::new(),
    }
}

fn print_plan(console: &mut dyn gl_hal::Console, plan: &BootPlan) {
    emit(console, format_args!("S5.preflight ok"));
    emit(
        console,
        format_args!("S7.dtb_ready len={}", plan.prepared_dtb.len()),
    );
    emit(
        console,
        format_args!(
            "BOOT-PLAN kernel={:#x} dtb={:#x} initrd={:#x}..{:#x} el={:?} cmdline={}",
            plan.kernel_addr,
            plan.dtb_addr,
            plan.initrd_start,
            plan.initrd_end,
            plan.enter_el,
            plan.cmdline,
        ),
    );
}

pub(crate) fn kernel_at(kaddr: u64) -> Option<(&'static [u8], gl_loader::ImageHeader)> {
    // SAFETY: `kaddr` is a board-declared RAM address inside the first RAM
    // region; the 64-byte Image header is always mapped.
    let header = unsafe { crate::arch::slice_at(kaddr, KERNEL_HEADER_LEN) };
    let image = gl_loader::parse_image(header).ok()?;
    let klen = if image.image_size > 0 {
        (image.image_size as usize).min(KERNEL_SPAN_MAX)
    } else {
        // image_size == 0: load-time unknown → reserve one page (place_kernel
        // convention); the fixed profile addresses keep the check honest.
        0x1000
    };
    // SAFETY: `kaddr` is inside the first RAM region and `klen` is bounded by
    // KERNEL_SPAN_MAX, far below the 1 GiB region end.
    let kernel = unsafe { crate::arch::slice_at(kaddr, klen) };
    Some((kernel, image))
}

/// Guest DTB source: an explicit --dtb / link-uploaded image at IMAGE_DTB_ADDR
/// wins; otherwise QEMU's generated DTB at MEASURED_DTB_ADDR is the machine
/// description. Returns (address, bytes).
pub(crate) fn dtb_source() -> Option<(u64, &'static [u8])> {
    let daddr = if has_fdt(board_qemu::IMAGE_DTB_ADDR) {
        board_qemu::IMAGE_DTB_ADDR
    } else if has_fdt(board_qemu::MEASURED_DTB_ADDR) {
        board_qemu::MEASURED_DTB_ADDR
    } else {
        return None;
    };
    let dlen = dtb_len(daddr);
    // SAFETY: `daddr` passed `has_fdt`; `dlen` is the FDT totalsize clamped to
    // DTB_MAX, inside the first RAM region.
    let dtb = unsafe { crate::arch::slice_at(daddr, dlen) };
    Some((daddr, dtb))
}

/// S5 preflight + S7 DTB prep on already-placed image slices; prints the plan.
pub(crate) fn prep(
    console: &mut dyn gl_hal::Console,
    kernel: &[u8],
    dtb: &[u8],
    initrd: &[u8],
    cmdline: &str,
    session_id: [u8; 16],
    ghost_region: Option<(u64, u64)>,
) -> Option<BootPlan> {
    let inputs = BootInputs {
        kernel,
        dtb,
        initrd,
        cmdline,
        session_id,
        ghost_region,
    };
    match prepare_boot_ram(&memory(), &dtb_rules(), El::El1, &inputs) {
        Ok(plan) => {
            print_plan(console, &plan);
            Some(plan)
        }
        Err(e) => {
            emit(console, format_args!("S5.preflight FAILED: {e}"));
            None
        }
    }
}

/// Run S5 preflight + S7 DTB prep when guest images are present; otherwise
/// report and let the caller park (fail-open, INV-11). Returns the plan so
/// the GL-Link session can stage uploaded images against it.
// spec: 04-boot §6 (S5.preflight_ok → S7.dtb_ready) + 07-profile §4
pub fn try_guest_boot(console: &mut dyn gl_hal::Console) -> Option<BootPlan> {
    let Some((kernel, _image)) = kernel_at(board_qemu::IMAGE_KERNEL_ADDR) else {
        emit(
            console,
            format_args!("S5: no guest kernel at image_addrs.kernel — safe halt"),
        );
        return None;
    };
    let Some((_daddr, dtb)) = dtb_source() else {
        emit(console, format_args!("S5: no guest DTB — safe halt"));
        return None;
    };
    prep(
        console,
        kernel,
        dtb,
        &[],
        board_qemu::GUEST_CMDLINE,
        [0; 16],
        None,
    )
}
