//! GL-Link device session (docs/07-gl-link-and-host-tools.md, docs/01-architecture.md S3–S5) — device-agnostic
//! (docs/10-design-decisions.md).
//!
//! Runs after [`crate::boot::try_guest_boot`]: opens the profile console as
//! a `ByteLink` (UART today; USB/net slots in `link.order` arrive with their
//! transports), drives [`link_session::DeviceSession`] until
//! `SESSION_CLOSE` or a transport error, then returns so the caller can park
//! before handoff.
//!
//! [`RamSink`] stages uploaded images directly at the profile `image_addrs`
//! — the same slots the loader devices use — bounded by per-role caps
//! (software staging limits, not hardware facts).

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write as _;
use core::ptr::copy_nonoverlapping;
use gl_core::BootPlan;
use gl_hal::{ByteLink, Console};
use gl_link::payload;

use crate::link_session::{DeviceSession, ImageSink};

/// Staging caps per role (software bounds inside the RAM regions).
const KERNEL_CAP: u64 = 64 * 1024 * 1024;
const DTB_CAP: u64 = gl_loader::DTB_MAX;
const INITRD_CAP: u64 = 256 * 1024 * 1024;

/// role → (guest address, cap). Kernel/DTB/initrd only; other roles NAK.
fn slot(role: u8) -> Option<(u64, u64)> {
    let addrs = crate::ctx().profile.memory.image_addrs;
    match role {
        payload::ROLE_KERNEL => Some((addrs.kernel, KERNEL_CAP)),
        payload::ROLE_DTB => Some((addrs.dtb, DTB_CAP)),
        payload::ROLE_INITRD => Some((addrs.initrd, INITRD_CAP)),
        _ => None,
    }
}

/// Image sink writing straight into guest RAM at `image_addrs`.
pub struct RamSink {
    /// (id, role, base, bytes_received, expected_size) for open files.
    open: Vec<(u32, u8, u64, u64, u64)>,
    /// (role, base, size) for files whose FILE_END verified — the S8 input.
    done: Vec<(u8, u64, u64)>,
}

impl Default for RamSink {
    fn default() -> Self {
        Self::new()
    }
}

impl RamSink {
    pub fn new() -> Self {
        Self {
            open: Vec::new(),
            done: Vec::new(),
        }
    }

    /// Link-staged files that passed sha256, as (role, base, size).
    pub fn finished(&self) -> &[(u8, u64, u64)] {
        &self.done
    }
}

impl ImageSink for RamSink {
    fn begin(&mut self, id: u32, role: u8, size: u64) -> Result<(), (u8, &'static str)> {
        let Some((base, cap)) = slot(role) else {
            return Err((crate::link_session::NAK_BAD_ROLE, "unsupported role"));
        };
        if size > cap {
            return Err((crate::link_session::NAK_TOO_BIG, "image exceeds slot"));
        }
        // Zero the slot up front: if the link dies mid-upload the header is
        // gone, so kernel_at/dtb_source refuse the partial image instead of
        // booting a truncated one (sha256 only covers FILE_END'd files).
        // SAFETY: `base` is a profile-declared RAM slot and `size <= cap` was
        // checked above; single core, pre-handoff (AP-7).
        unsafe {
            core::ptr::write_bytes(base as *mut u8, 0, size as usize);
        }
        self.open.push((id, role, base, 0, size));
        Ok(())
    }

    fn write(&mut self, id: u32, offset: u64, data: &[u8]) -> Result<u64, (u8, &'static str)> {
        let Some(entry) = self.open.iter_mut().find(|(i, _, _, _, _)| *i == id) else {
            return Err((crate::link_session::NAK_BAD_OFFSET, "unknown file id"));
        };
        let (_, _, base, received, _) = entry;
        if offset != *received {
            return Err((crate::link_session::NAK_BAD_OFFSET, "offset gap"));
        }
        // SAFETY: `base` is a profile-declared RAM address inside a RAM
        // region and `begin` capped `size`; offset+len ≤ size ≤ cap keeps the
        // copy inside the slot. Single core, pre-handoff (AP-7).
        unsafe {
            copy_nonoverlapping(data.as_ptr(), (*base + offset) as *mut u8, data.len());
        }
        *received += data.len() as u64;
        Ok(offset + data.len() as u64)
    }

    fn end(&mut self, id: u32) -> Result<(), (u8, &'static str)> {
        if let Some(pos) = self.open.iter().position(|(i, _, _, _, _)| *i == id) {
            let (_, role, base, _, size) = self.open.remove(pos);
            self.done.push((role, base, size));
            Ok(())
        } else {
            Err((crate::link_session::NAK_BAD_OFFSET, "unknown file id"))
        }
    }
}

fn device_info() -> gl_link::handshake::DeviceInfo {
    // Real identity (docs/10-design-decisions.md): the.glp bytes embedded in this firmware are
    // the device description — hash them once for both ids.
    let digest = gl_core::sha256(crate::ctx().profile_glb);
    let mut device_id = [0u8; 16];
    device_id.copy_from_slice(&digest[..16]);
    gl_link::handshake::DeviceInfo {
        device_id,
        profile_hash: digest,
        maturity: payload::MATURITY_TESTED,
        caps: payload::CAP_CONSOLE | payload::CAP_FILE | payload::CAP_SESSION,
    }
}

/// Pick the link transport from `profile.link.order`: UART console today.
/// Returns `None` when the device declares no usable medium — the caller
/// logs and parks (a USB-only device gets its transport with the usb-link
/// work; graceful degradation, never a wrong guess).
fn open_link(console: &mut dyn Console) -> Option<alloc::boxed::Box<dyn ByteLink>> {
    let ctx = crate::ctx();
    for medium in &ctx.profile.link.order {
        // UsbCdc/Net transports land with the usb-link/net work — skip
        // them in order rather than failing the whole session.
        if matches!(medium, gl_profile::LinkMedium::Uart)
            && let Some(uart) = crate::arch::link_uart()
        {
            return Some(alloc::boxed::Box::new(uart));
        }
    }
    let mut s = String::new();
    let _ = write!(
        s,
        "S3.link: no usable transport in link.order — parking\r\n"
    );
    console.write(s.as_bytes());
    None
}

/// Run the GL-Link session until close/error, then — on a normal close —
/// attempt the S8 guest handoff (docs/01-architecture.md) where the arch supports it.
/// Returns only when no handoff happened (transport error, abort close, a
/// refused preflight, or no handoff implementation on this arch).
// spec: docs/07-gl-link-and-host-tools.md (device side) + docs/01-architecture.md (S3 session → S8 handoff)
pub fn run_link_session(console: &mut dyn Console, _plan: Option<&BootPlan>) {
    let Some(mut uart) = open_link(console) else {
        return;
    };
    let info = device_info();
    let mut session = DeviceSession::new(info, RamSink::new());
    // G0 Pre/Post Verify (docs/01-architecture.md): armed by the session's verify_scope,
    // consumed at session end — CLEAN/TAMPERED states on the wire.
    let mut verify = crate::verify::SessionVerify::new();
    let mut verify_pre = false;
    // Poll forever: the session ends on SESSION_CLOSE or a transport error.
    loop {
        if session.is_done() {
            // The SESSION_CLOSE reply was only queued on the Done transition
            // — one more poll flushes it before the UART becomes the guest's.
            let _ = session.poll(&mut *uart, console);
            break;
        }
        match session.poll(&mut *uart, console) {
            Ok(()) => {}
            Err(e) => {
                let mut s = String::new();
                let _ = write!(s, "S3.link session ended: {e}");
                s.push_str("\r\n");
                console.write(s.as_bytes());
                break;
            }
        }
        // Debug channel (docs/07-gl-link-and-host-tools.md ch.5): device-side policy hooks —
        // DEBUG_OP_PANIC drives the real panic path (Black Box + safe
        // halt) for conformance C-11.
        for pkt in session.debug_rx.drain(..) {
            if pkt.first() == Some(&payload::DEBUG_OP_PANIC) {
                panic!("gl-link: debug panic inject (conformance C-11)");
            }
        }
        // SESSION_OPEN landed → run Pre-Verify once (blocking MMIO reads;
        // inbound frames wait in the UART FIFO, polled after).
        if !verify_pre && session.session.is_some() {
            verify_pre = true;
            verify.pre_verify(&mut session, console);
        }
    }
    // Post-Verify while the link is still ours: CLEAN/TAMPERED frames queue
    // behind the BB export below and flush on the same poll.
    verify.post_verify(&mut session, console);
    // Telemetry export (docs/02-components.md, docs/07-gl-link-and-host-tools.md): while the UART is still
    // ours, stream the Black Box ring as LOG_EVENT frames — this is the
    // device side of the `.ghost` package. Records carry their
    // original timestamps; the host writes them to events.log.
    if let Some(bb) = crate::blackbox() {
        let recs = bb.read_all();
        for r in &recs {
            // gl-diag levels are Debug=0..Error=3; GL-Link LOG_* are
            // TRACE=0, DEBUG=1..ERROR=4 — shift by one.
            let level = (r.level.as_u8() + 1).min(payload::LOG_ERROR);
            let _ = session.push_log(r.ts_us, r.stage.as_u8(), level, r.text.as_bytes());
        }
        // Flush the queued LOG_EVENTs before the UART becomes the guest's.
        let _ = session.poll(&mut *uart, console);
    }
    // S8: ANY session end hands off when the host opened a session — abort,
    // error and transport loss included. Only sha256-verified FILE_END
    // images sit in the slots (RamSink::finished), and guest_handoff refuses
    // cleanly when no valid kernel is staged, so a dead link cannot boot a
    // half-written image; it just parks (fail-open).
    if let Some(open) = session.session.clone() {
        let finished = session.sink().finished().to_vec();
        // S8 handoff marker (docs/07-gl-link-and-host-tools.md): guest_handoff invokes this right
        // before the S7 prints + guest jump — the host switches to raw
        // guest-UART mode on this LOG_EVENT, so nothing the guest prints
        // can be eaten by the frame decoder. Flushed with a NullConsole:
        // the link is already closed, no ConsoleData can arrive.
        #[cfg(any(target_arch = "aarch64", target_arch = "riscv64"))]
        {
            let mut uart = uart;
            let mut session = session;
            let mut pre_jump = || {
                let _ = session.push_log(
                    0,
                    gl_diag::Stage::S8Guest.as_u8(),
                    payload::LOG_INFO,
                    b"S8.handoff",
                );
                let mut null = crate::arch::NullConsole;
                let _ = session.poll(&mut *uart, &mut null);
            };
            crate::guest_handoff::guest_handoff(console, &open, &finished, &mut pre_jump);
        }
        #[cfg(not(any(target_arch = "aarch64", target_arch = "riscv64")))]
        {
            let _ = (&uart, &session, &open, &finished);
            let mut s = String::new();
            let _ = write!(
                s,
                "S8.handoff: no guest-jump implementation for this arch — parking\r\n"
            );
            console.write(s.as_bytes());
        }
    }
}
