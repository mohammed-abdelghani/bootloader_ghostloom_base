//! NS16550A UART (docs/08 §3): console/link for PC-style and many embedded
//! parts (RISC-V `virt`, several ARM boards). Register map is the industry
//! 16550 standard — not a device fact. `inherited` mode performs no
//! configuration (INV-2): it assumes 8N1 and a working baud divisor left by
//! the previous stage, and only touches RBR/THR/LSR.
//!
//! QEMU `virt` (riscv64) base 0x10000000 is UNVERIFIED until measured against
//! the generated DTB / first boot banner (P-bring-up).

use crate::allowlist::Allowlist;
use crate::mmio::{read_u8, write_u8};
use gl_hal::{ByteLink, Console, LinkError};

const RBR_THR_DLL: u64 = 0x00; // DLAB=0: RX data / TX hold
const LSR: u64 = 0x05;

const LSR_DR: u8 = 1 << 0; // receiver data ready
const LSR_THRE: u8 = 1 << 5; // transmit holding register empty

/// Advisory GL-Link payload MTU default (docs/10 §1) — same as PL011.
const LINK_MTU: usize = 1024;

/// NS16550A console over an allowlisted MMIO range.
pub struct Ns16550Uart {
    base: u64,
    allow: Allowlist,
}

impl Ns16550Uart {
    /// Build from the profile console entry. No configuration is performed —
    /// the UART inherits whatever the previous stage left (INV-2).
    pub fn inherited(base: u64, allow: Allowlist) -> Self {
        Self { base, allow }
    }

    #[inline]
    fn rbr_thr(&self) -> u64 {
        self.base + RBR_THR_DLL
    }

    #[inline]
    fn lsr(&self) -> u64 {
        self.base + LSR
    }
}

impl Console for Ns16550Uart {
    // spec: 08-hal §2 (Console::write blocks until bytes are handed off)
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            // Wait while the transmit holding register is busy.
            unsafe {
                while read_u8(self.lsr(), &self.allow) & LSR_THRE == 0 {
                    core::hint::spin_loop();
                }
                write_u8(self.rbr_thr(), b, &self.allow);
            }
        }
    }

    // spec: 08-hal §2 (Console::read is non-blocking: returns what is available)
    fn read(&mut self, buf: &mut [u8]) -> usize {
        let mut n = 0;
        while n < buf.len() {
            let ready = unsafe { read_u8(self.lsr(), &self.allow) } & LSR_DR != 0;
            if !ready {
                break;
            }
            let c = unsafe { read_u8(self.rbr_thr(), &self.allow) };
            buf[n] = c;
            n += 1;
        }
        n
    }
}

// spec: 08-hal §2 (ByteLink) + 10-link §1 (GL-Link runs over any byte stream)
impl ByteLink for Ns16550Uart {
    /// Write while THRE is set; returns the accepted byte count.
    fn send(&mut self, bytes: &[u8]) -> Result<usize, LinkError> {
        let mut n = 0usize;
        for &b in bytes {
            let empty = unsafe { read_u8(self.lsr(), &self.allow) } & LSR_THRE != 0;
            if !empty {
                break;
            }
            unsafe { write_u8(self.rbr_thr(), b, &self.allow) };
            n += 1;
        }
        Ok(n)
    }

    /// Drain available RX bytes; `WouldBlock` when the FIFO is empty.
    fn recv(&mut self, buf: &mut [u8]) -> Result<usize, LinkError> {
        let mut n = 0usize;
        while n < buf.len() {
            let ready = unsafe { read_u8(self.lsr(), &self.allow) } & LSR_DR != 0;
            if !ready {
                break;
            }
            let c = unsafe { read_u8(self.rbr_thr(), &self.allow) };
            buf[n] = c;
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
