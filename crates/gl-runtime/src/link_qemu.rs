//! GL-Link device session on QEMU (docs/10 §3.1, docs/04 S3–S5, `board-qemu`).
//!
//! Runs after `boot_qemu::try_guest_boot`: opens the profile UART as a
//! `ByteLink`, drives [`link_session::DeviceSession`] until `SESSION_CLOSE`
//! or a transport error, then returns so the caller can park before handoff
//! (the S8 guest jump is a separate step).
//!
//! [`RamSink`] stages uploaded images directly at the profile `image_addrs`
//! — the same slots the QEMU `loader` devices use — bounded by per-role caps
//! (software staging limits, not hardware facts).

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write as _;
use core::ptr::copy_nonoverlapping;
use gl_core::BootPlan;
use gl_hal::Console;
use gl_link::payload;

use crate::link_session::{DeviceSession, ImageSink};

/// Staging caps per role (software bounds inside the 1 GiB RAM region).
const KERNEL_CAP: u64 = 64 * 1024 * 1024;
const DTB_CAP: u64 = gl_loader::DTB_MAX as u64;
const INITRD_CAP: u64 = 256 * 1024 * 1024;

/// role → (guest address, cap). Kernel/DTB/initrd only; other roles NAK.
fn slot(role: u8) -> Option<(u64, u64)> {
    match role {
        payload::ROLE_KERNEL => Some((board_qemu::IMAGE_KERNEL_ADDR, KERNEL_CAP)),
        payload::ROLE_DTB => Some((board_qemu::IMAGE_DTB_ADDR, DTB_CAP)),
        payload::ROLE_INITRD => Some((board_qemu::IMAGE_INITRD_ADDR, INITRD_CAP)),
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
        // SAFETY: `base` is a board-declared RAM slot and `size <= cap` was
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
        // SAFETY: `base` is a board-declared RAM address inside the first RAM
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
    // Deterministic identity derived from the board name — real profile
    // hashing lands with the .glp session inputs (P1).
    let id_hash = gl_core::sha256(b"gl-device:qemu-virt-aarch64");
    let prof_hash = gl_core::sha256(b"gl-profile:qemu-virt-aarch64");
    let mut device_id = [0u8; 16];
    device_id.copy_from_slice(&id_hash[..16]);
    gl_link::handshake::DeviceInfo {
        device_id,
        profile_hash: prof_hash,
        maturity: payload::MATURITY_TESTED,
        caps: payload::CAP_CONSOLE | payload::CAP_FILE | payload::CAP_SESSION,
    }
}

/// Run the GL-Link session until close/error, then — on a normal close —
/// attempt the S8 guest handoff (docs/04 §4). Returns only when no handoff
/// happened (transport error, abort close, or a refused preflight).
// spec: 10-link §3.1 (device side) + 04-boot §6 (S3 session → S8 handoff)
pub fn run_link_session(console: &mut dyn Console, _plan: Option<&BootPlan>) {
    let base = crate::arch::early_console_base();
    if base == 0 {
        return;
    }
    let allow = gl_drivers::Allowlist::single(gl_drivers::AllowedRange { base, size: 0x1000 });
    let mut uart = gl_drivers::Pl011Uart::inherited(base, allow);
    let info = device_info();
    let mut session = DeviceSession::new(info, RamSink::new());
    // Poll forever: the session ends on SESSION_CLOSE or a transport error.
    loop {
        if session.is_done() {
            // The SESSION_CLOSE reply was only queued on the Done transition
            // — one more poll flushes it before the UART becomes the guest's.
            let _ = session.poll(&mut uart, console);
            break;
        }
        match session.poll(&mut uart, console) {
            Ok(()) => {}
            Err(e) => {
                let mut s = String::new();
                let _ = write!(s, "S3.link session ended: {e}");
                s.push_str("\r\n");
                console.write(s.as_bytes());
                break;
            }
        }
    }
    // Telemetry export (docs/09 §2, docs/11 §5): while the UART is still
    // ours, stream the Black Box ring as LOG_EVENT frames — this is the
    // device side of the `.ghost` package (F-093). Records carry their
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
        let _ = session.poll(&mut uart, console);
    }
    // S8: ANY session end hands off when the host opened a session — abort,
    // error and transport loss included. Only sha256-verified FILE_END
    // images sit in the slots (RamSink::finished), and guest_handoff refuses
    // cleanly when no valid kernel is staged, so a dead link cannot boot a
    // half-written image; it just parks (fail-open, INV-11).
    if let Some(open) = session.session.clone() {
        let finished = session.sink().finished().to_vec();
        // S8 handoff marker (docs/10): guest_handoff invokes this right
        // before the S7 prints + guest jump — the host switches to raw
        // guest-UART mode on this LOG_EVENT, so nothing the guest prints
        // can be eaten by the frame decoder. Flushed with a NullConsole:
        // the link is already closed, no ConsoleData can arrive.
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
            let _ = session.poll(&mut uart, &mut null);
        };
        crate::handoff_qemu::guest_handoff(console, &open, &finished, &mut pre_jump);
    }
}
