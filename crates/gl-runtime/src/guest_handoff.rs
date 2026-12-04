//! S8 guest handoff on QEMU (docs/01-architecture.md +, `board-qemu` only).
//!
//! Runs after a normal `SESSION_CLOSE`: re-runs S5 preflight + S7 DTB prep
//! with the *session* inputs (host cmdline, derived session id, link-staged
//! initrd), writes the prepared DTB to `image_addrs.dtb`, prints `S7.handoff`
//! and jumps to the kernel Image entry (`kernel_addr + text_offset`, x0 = DTB).
//!
//! Differences vs `boot::try_guest_boot` (the pre-session pass): the
//! cmdline/session id come from `SESSION_OPEN`, the initrd length is known
//! only for link-staged files (`RamSink::finished` — the QEMU `loader`
//! device path records no size), and success never returns.

use alloc::string::String;
use core::fmt::Write as _;
use core::ptr::copy_nonoverlapping;
use gl_link::payload::{self, SessionOpen};

use crate::{boot, handoff};

fn emit(console: &mut dyn gl_hal::Console, args: core::fmt::Arguments<'_>) {
    let mut s = String::new();
    let _ = s.write_fmt(args);
    s.push_str("\r\n");
    console.write(s.as_bytes());
}

/// Attempt the S8 handoff. On success this never returns (the kernel owns
/// the machine); on any refusal it prints the reason and returns so the
/// caller can park safely.
// spec: docs/01-architecture.md (guest handoff), (S6.images_loaded → S7.handoff → S8)
pub fn guest_handoff(
    console: &mut dyn gl_hal::Console,
    open: &SessionOpen,
    finished: &[(u8, u64, u64)],
    pre_jump: &mut dyn FnMut(),
) {
    // First thing: the S8 handoff marker GL-Link frame. Everything after
    // it is raw UART (prep prints, S7 lines, guest console) — the host
    // switches to passthrough on the marker, so no byte can desync the
    // frame decoder (measured: prep's raw prints between frames used to
    // corrupt the stream and eat the marker itself).
    pre_jump();
    let cmdline_raw = core::str::from_utf8(&open.cmdline).unwrap_or("");
    let cmdline = if cmdline_raw.is_empty() {
        crate::ctx().facts.guest_cmdline
    } else {
        cmdline_raw
    };

    let Some((kernel, image)) = boot::kernel_at(crate::ctx().profile.memory.image_addrs.kernel)
    else {
        emit(
            console,
            format_args!("S8: no guest kernel staged — safe halt"),
        );
        return;
    };
    let Some((_daddr, dtb)) = boot::dtb_source() else {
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

    // M1 Materialized (docs/01-architecture.md): the session asked for selected backing
    // sections copied into guest-visible RAM. Each block round-trips the
    // ghost mailbox at EL2 (the engine state is shadow-resident), then the
    // window is announced reserved-memory/no-map via `ghost_region`.
    // Fail-open: no armed Ghost Layer → warn and boot normally.
    // aarch64-only: the ghost mailbox lives in the GRM/stage-2 path.
    #[cfg(target_arch = "aarch64")]
    let ghost_region = if open.exposure == payload::EXP_M1 {
        match crate::ghost::materialize(
            crate::ctx().facts.ghost.mat_base,
            crate::ctx().facts.ghost.mat_lba,
            crate::ctx().facts.ghost.mat_blocks,
        ) {
            Ok(()) => {
                emit(
                    console,
                    format_args!(
                        "S7.m1 materialized {} blocks @ {:#x}",
                        crate::ctx().facts.ghost.mat_blocks,
                        crate::ctx().facts.ghost.mat_base
                    ),
                );
                Some((
                    crate::ctx().facts.ghost.mat_base,
                    crate::ctx().facts.ghost.mat_size,
                ))
            }
            Err(e) => {
                emit(console, format_args!("S7.m1 skipped: {e}"));
                None
            }
        }
    } else {
        None
    };
    #[cfg(not(target_arch = "aarch64"))]
    let ghost_region: Option<(u64, u64)> = None;

    let Some(plan) = boot::prep(
        console,
        kernel,
        dtb,
        initrd,
        cmdline,
        open.session_id,
        ghost_region,
    ) else {
        return;
    };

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
    // EL1→EL1 branches; EL2→EL1 drops via eret; anything else refuses.
    if let Err(e) = handoff::jump_to_guest(
        plan.kernel_addr + image.text_offset,
        plan.dtb_addr,
        plan.enter_el,
    ) {
        emit(console, format_args!("S8: {e}"));
    }
}
