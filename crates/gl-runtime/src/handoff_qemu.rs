//! S8 guest handoff on QEMU (docs/04 §4 + §6, `board-qemu` only).
//!
//! Runs after a normal `SESSION_CLOSE`: re-runs S5 preflight + S7 DTB prep
//! with the *session* inputs (host cmdline, derived session id, link-staged
//! initrd), writes the prepared DTB to `image_addrs.dtb`, prints `S7.handoff`
//! and jumps to the kernel Image entry (`kernel_addr + text_offset`, x0 = DTB).
//!
//! Differences vs `boot_qemu::try_guest_boot` (the pre-session pass): the
//! cmdline/session id come from `SESSION_OPEN`, the initrd length is known
//! only for link-staged files (`RamSink::finished` — the QEMU `loader`
//! device path records no size), and success never returns.

use alloc::string::String;
use core::fmt::Write as _;
use core::ptr::copy_nonoverlapping;
use gl_link::payload::{self, SessionOpen};

use crate::{boot_qemu, handoff};

fn emit(console: &mut dyn gl_hal::Console, args: core::fmt::Arguments<'_>) {
    let mut s = String::new();
    let _ = s.write_fmt(args);
    s.push_str("\r\n");
    console.write(s.as_bytes());
}

/// Provisional session id: sha256("gl-session" ‖ device_id ‖ cmdline)[..16].
/// docs/05 §4 passes the id to the guest via the `ghostloom,session` DTB node;
/// the wire has no explicit id field yet (provisional, INV-10).
fn session_id(device_id: &[u8; 16], cmdline: &str) -> [u8; 16] {
    let mut h = gl_core::Sha256::new();
    h.update(b"gl-session\0");
    h.update(device_id);
    h.update(cmdline.as_bytes());
    let d = h.finalize();
    let mut id = [0u8; 16];
    id.copy_from_slice(&d[..16]);
    id
}

/// Attempt the S8 handoff. On success this never returns (the kernel owns
/// the machine); on any refusal it prints the reason and returns so the
/// caller can park safely.
// spec: 04-boot §4 (guest handoff) + §6 (S6.images_loaded → S7.handoff → S8)
pub fn guest_handoff(
    console: &mut dyn gl_hal::Console,
    device_id: &[u8; 16],
    open: &SessionOpen,
    finished: &[(u8, u64, u64)],
) {
    let cmdline_raw = core::str::from_utf8(&open.cmdline).unwrap_or("");
    let cmdline = if cmdline_raw.is_empty() {
        board_qemu::GUEST_CMDLINE
    } else {
        cmdline_raw
    };

    let Some((kernel, image)) = boot_qemu::kernel_at(board_qemu::IMAGE_KERNEL_ADDR) else {
        emit(
            console,
            format_args!("S8: no guest kernel staged — safe halt"),
        );
        return;
    };
    let Some((_daddr, dtb)) = boot_qemu::dtb_source() else {
        emit(console, format_args!("S8: no guest DTB — safe halt"));
        return;
    };
    // initrd only when the link staged it (size is known from FILE_BEGIN);
    // the loader-device path carries no length, same as the S5 pass.
    let initrd = finished
        .iter()
        .find(|(r, _, _)| *r == payload::ROLE_INITRD)
        .map(|(_, base, size)| {
            // SAFETY: `base`/`size` are the RamSink slot + verified FILE_BEGIN
            // length inside the first RAM region.
            unsafe { crate::arch::slice_at(*base, *size as usize) }
        })
        .unwrap_or(&[]);

    let sid = session_id(device_id, cmdline);
    let Some(plan) = boot_qemu::prep(console, kernel, dtb, initrd, cmdline, sid) else {
        return;
    };
    if plan.enter_el != gl_profile::El::El1 {
        emit(
            console,
            format_args!("S8: enter_el {:?} unsupported on this path", plan.enter_el),
        );
        return;
    }

    // Stage the prepared DTB (chosen/initrd/reserved/session + G1 rules).
    // `dtb`/`kernel` borrows ended with `prep`; `plan.dtb_addr` is the
    // image_addrs.dtb slot inside the first RAM region and check_dtb bounded
    // the length.
    // SAFETY: single core, pre-handoff (AP-7); destination is RAM per above.
    unsafe {
        copy_nonoverlapping(
            plan.prepared_dtb.as_ptr(),
            plan.dtb_addr as *mut u8,
            plan.prepared_dtb.len(),
        );
    }
    emit(
        console,
        format_args!("S7.dtb_patched len={}", plan.prepared_dtb.len()),
    );
    emit(
        console,
        format_args!(
            "S7.handoff entry={:#x} dtb={:#x} el={:?}",
            plan.kernel_addr + image.text_offset,
            plan.dtb_addr,
            plan.enter_el,
        ),
    );
    handoff::jump_to_kernel(plan.kernel_addr + image.text_offset, plan.dtb_addr);
}
