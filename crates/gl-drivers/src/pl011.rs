//! ARM PL011 UART (docs/08 §3): console for QEMU virt and many boards.
//! Register map per ARM PrimeCell UART (PL011) TRM; `inherited: true` means
//! the previous stage configured baud/clock and we only write to DR/FR
//! (INV-2: inherit, don't init).
//!
//! QEMU virt base address comes from the profile (0x09000000 is the common
//! value — UNVERIFIED until measured from QEMU's DTB, P0-09).

use crate::allowlist::Allowlist;
use crate::mmio::{read_u32, write_u32};
use gl_hal::Console;

const DR: u64 = 0x00; // data register
const FR: u64 = 0x18; // flag register
const FR_TXFF: u32 = 1 << 5; // transmit FIFO full
const FR_RXFE: u32 = 1 << 4; // receive FIFO empty

/// PL011 console over an allowlisted MMIO range.
pub struct Pl011Uart {
    base: u64,
    allow: Allowlist,
}

impl Pl011Uart {
    /// Build from the profile console entry. No configuration is performed —
    /// the UART inherits whatever the previous stage left (INV-2).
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
    // spec: 08-hal §2 (Console::write blocks until bytes are handed off)
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            // wait while the transmit FIFO is full (bounded by hardware drain)
            unsafe {
                while read_u32(self.fr(), &self.allow) & FR_TXFF != 0 {
                    core::hint::spin_loop();
                }
                write_u32(self.dr(), b as u32, &self.allow);
            }
        }
    }

    // spec: 08-hal §2 (Console::read is non-blocking: returns what is available)
    fn read(&mut self, buf: &mut [u8]) -> usize {
        let mut n = 0;
        while n < buf.len() {
            let empty = unsafe { read_u32(self.fr(), &self.allow) } & FR_RXFE != 0;
            if empty {
                break;
            }
            let c = unsafe { read_u32(self.dr(), &self.allow) };
            buf[n] = (c & 0xFF) as u8;
            n += 1;
        }
        n
    }
}
