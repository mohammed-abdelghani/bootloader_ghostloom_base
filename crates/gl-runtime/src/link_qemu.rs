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
    /// role → (base, bytes_received) for open files.
    open: Vec<(u32, u8, u64, u64)>,
}

impl RamSink {
    pub fn new() -> Self {
        Self { open: Vec::new() }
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
        self.open.push((id, role, base, 0));
        Ok(())
    }

    fn write(&mut self, id: u32, offset: u64, data: &[u8]) -> Result<u64, (u8, &'static str)> {
        let Some(entry) = self.open.iter_mut().find(|(i, _, _, _)| *i == id) else {
            return Err((crate::link_session::NAK_BAD_OFFSET, "unknown file id"));
        };
        let (_, _, base, received) = entry;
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
        if let Some(pos) = self.open.iter().position(|(i, _, _, _)| *i == id) {
            self.open.remove(pos);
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

/// Run the GL-Link session until close/error, then return.
// spec: 10-link §3.1 (device side) + 04-boot §6 (S3 link session)
pub fn run_link_session(console: &mut dyn Console, _plan: Option<&BootPlan>) {
    let base = crate::arch::early_console_base();
    if base == 0 {
        return;
    }
    let allow = gl_drivers::Allowlist::single(gl_drivers::AllowedRange { base, size: 0x1000 });
    let mut uart = gl_drivers::Pl011Uart::inherited(base, allow);
    let mut session = DeviceSession::new(device_info(), RamSink::new());
    // Poll forever: the session ends on SESSION_CLOSE or a transport error.
    loop {
        if session.is_done() {
            return;
        }
        match session.poll(&mut uart, console) {
            Ok(()) => {}
            Err(e) => {
                let mut s = String::new();
                let _ = write!(s, "S3.link session ended: {e}");
                s.push_str("\r\n");
                console.write(s.as_bytes());
                return;
            }
        }
    }
}
