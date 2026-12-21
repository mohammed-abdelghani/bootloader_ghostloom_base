//! ARM PL011 UART (docs/02-components.md): console for QEMU virt and many boards.
//! Register map per ARM PrimeCell UART (PL011) TRM; `inherited: true` means
//! the previous stage configured baud/clock and we only write to DR/FR
//! (inherit, don't init).
//!
//! QEMU virt base address comes from the profile (0x09000000 is the common
//! value — UNVERIFIED until measured from QEMU's DTB).

use crate::allowlist::Allowlist;
use crate::mmio::{read_u32, write_u32};
use gl_hal::{ByteLink, Console, LinkError};

const DR: u64 = 0x00; // data register
const FR: u64 = 0x18; // flag register
const FR_TXFF: u32 = 1 << 5; // transmit FIFO full
const FR_RXFE: u32 = 1 << 4; // receive FIFO empty

/// Advisory GL-Link payload MTU default (docs/07-gl-link-and-host-tools.md). The UART itself is a
/// byte stream; this only reports the protocol default to the link layer.
const LINK_MTU: usize = 1024;

/// PL011 console over an allowlisted MMIO range.
pub struct Pl011Uart {
    base: u64,
    allow: Allowlist,
}

impl Pl011Uart {
    /// Build from the profile console entry. No configuration is performed —
    /// the UART inherits whatever the previous stage left.
    pub fn inherited(base: u64, allow: Allowlist) -> Self {
        Self { base, allow }
    }

    #[inline]
    fn dr(&self) -> u64 {
        self.base + DR
    }

    #[inline]
    fn fr(&self) -> u64 {
        self.base + FR
    }
}

impl Console for Pl011Uart {
    // spec: docs/02-components.md (Console::write blocks until bytes are handed off)
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            // wait while the transmit FIFO is full (bounded by hardware drain)
            // SAFETY: DR/FR are PL011 registers inside the device's
            // allowlist; read_u32/write_u32 enforce the touch policy.
            unsafe {
                while read_u32(self.fr(), &self.allow) & FR_TXFF != 0 {
                    core::hint::spin_loop();
                }
                write_u32(self.dr(), b as u32, &self.allow);
            }
        }
    }

    // spec: docs/02-components.md (Console::read is non-blocking: returns what is available)
    fn read(&mut self, buf: &mut [u8]) -> usize {
        let mut n = 0;
        while n < buf.len() {
            // SAFETY: FR is a PL011 register inside the device's allowlist.
            let empty = unsafe { read_u32(self.fr(), &self.allow) } & FR_RXFE != 0;
            if empty {
                break;
            }
            // SAFETY: DR is a PL011 register inside the device's allowlist.
            let c = unsafe { read_u32(self.dr(), &self.allow) };
            buf[n] = (c & 0xFF) as u8;
            n += 1;
        }
        n
    }
}

// spec: docs/02-components.md (ByteLink) + docs/07-gl-link-and-host-tools.md (GL-Link runs over any byte stream)
impl ByteLink for Pl011Uart {
    /// Write while the TX FIFO has room; returns the accepted byte count
    /// (0 when the FIFO is full — the caller retries, bounded waits).
    fn send(&mut self, bytes: &[u8]) -> Result<usize, LinkError> {
        let mut n = 0usize;
        for &b in bytes {
            // SAFETY: FR is a PL011 register inside the device's allowlist.
            let full = unsafe { read_u32(self.fr(), &self.allow) } & FR_TXFF != 0;
            if full {
                break;
            }
            // SAFETY: DR is a PL011 register inside the device's allowlist.
            unsafe { write_u32(self.dr(), b as u32, &self.allow) };
            n += 1;
        }
        Ok(n)
    }

    /// Drain the RX FIFO; `WouldBlock` when nothing is available (docs/07-gl-link-and-host-tools.md
    /// polling model — the link layer resynchronizes on the next `0x00`).
    fn recv(&mut self, buf: &mut [u8]) -> Result<usize, LinkError> {
        let mut n = 0usize;
        while n < buf.len() {
            // SAFETY: FR is a PL011 register inside the device's allowlist.
            let empty = unsafe { read_u32(self.fr(), &self.allow) } & FR_RXFE != 0;
            if empty {
                break;
            }
            // SAFETY: DR is a PL011 register inside the device's allowlist.
            let c = unsafe { read_u32(self.dr(), &self.allow) };
            buf[n] = (c & 0xFF) as u8;
            n += 1;
        }
        if n == 0 {
            Err(LinkError::WouldBlock)
        } else {
            Ok(n)
        }
    }

    fn mtu(&self) -> usize {
        LINK_MTU
    }
}
