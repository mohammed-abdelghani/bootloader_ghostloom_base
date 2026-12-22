//! NS16550A UART (docs/02-components.md): console/link for PC-style and many embedded
//! parts (RISC-V `virt`, several ARM boards). Register map is the industry
//! 16550 standard — not a device fact. `inherited` mode performs no
//! configuration: it assumes 8N1 and a working baud divisor left by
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

/// Advisory GL-Link payload MTU default (docs/07-gl-link-and-host-tools.md) — same as PL011.
const LINK_MTU: usize = 1024;

/// NS16550A console over an allowlisted MMIO range.
pub struct Ns16550Uart {
    base: u64,
    allow: Allowlist,
}

impl Ns16550Uart {
    /// Build from the profile console entry. No configuration is performed —
    /// the UART inherits whatever the previous stage left.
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
    // spec: docs/02-components.md (Console::write blocks until bytes are handed off)
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            // Wait while the transmit holding register is busy.
            // SAFETY: LSR/THR are NS16550 registers inside the device's
            // allowlist; read_u8/write_u8 enforce the touch policy.
            unsafe {
                while read_u8(self.lsr(), &self.allow) & LSR_THRE == 0 {
                    core::hint::spin_loop();
                }
                write_u8(self.rbr_thr(), b, &self.allow);
            }
        }
    }

    // spec: docs/02-components.md (Console::read is non-blocking: returns what is available)
    fn read(&mut self, buf: &mut [u8]) -> usize {
        let mut n = 0;
        while n < buf.len() {
            // SAFETY: LSR is an NS16550 register inside the device's allowlist.
            let ready = unsafe { read_u8(self.lsr(), &self.allow) } & LSR_DR != 0;
            if !ready {
                break;
            }
            // SAFETY: RBR is an NS16550 register inside the device's allowlist.
            let c = unsafe { read_u8(self.rbr_thr(), &self.allow) };
            buf[n] = c;
            n += 1;
        }
        n
    }
}

// spec: docs/02-components.md (ByteLink) + docs/07-gl-link-and-host-tools.md (GL-Link runs over any byte stream)
impl ByteLink for Ns16550Uart {
    /// Write while THRE is set; returns the accepted byte count.
    fn send(&mut self, bytes: &[u8]) -> Result<usize, LinkError> {
        let mut n = 0usize;
        for &b in bytes {
            // SAFETY: LSR is an NS16550 register inside the device's allowlist.
            let empty = unsafe { read_u8(self.lsr(), &self.allow) } & LSR_THRE != 0;
            if !empty {
                break;
            }
            // SAFETY: THR is an NS16550 register inside the device's allowlist.
            unsafe { write_u8(self.rbr_thr(), b, &self.allow) };
            n += 1;
        }
        Ok(n)
    }

    /// Drain available RX bytes; `WouldBlock` when the FIFO is empty.
    fn recv(&mut self, buf: &mut [u8]) -> Result<usize, LinkError> {
        let mut n = 0usize;
        while n < buf.len() {
            // SAFETY: LSR is an NS16550 register inside the device's allowlist.
            let ready = unsafe { read_u8(self.lsr(), &self.allow) } & LSR_DR != 0;
            if !ready {
                break;
            }
            // SAFETY: RBR is an NS16550 register inside the device's allowlist.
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

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::allowlist::AllowedRange;
    use std::vec::Vec;

    const LSR_THRE: u8 = 1 << 5;
    const LSR_DR: u8 = 1 << 0;

    /// Heap-backed fake 16550 register file: RBR/THR at +0, LSR at +5.
    /// The driver does raw volatile pointer MMIO, so a real buffer address
    /// stands in for the device's register window on the host.
    struct Fake16550 {
        regs: Vec<u8>,
    }

    impl Fake16550 {
        fn new(lsr: u8) -> Self {
            let mut regs = std::vec![0u8; 8];
            regs[LSR as usize] = lsr;
            Self { regs }
        }

        fn base(&self) -> u64 {
            self.regs.as_ptr() as u64
        }

        fn allow(&self) -> Allowlist {
            Allowlist::from_ranges(&[AllowedRange {
                base: self.base(),
                size: self.regs.len() as u64,
            }])
        }

        fn uart(&self) -> Ns16550Uart {
            Ns16550Uart::inherited(self.base(), self.allow())
        }
    }

    #[test]
    fn write_blocks_until_thre_then_stores_bytes() {
        let f = Fake16550::new(LSR_THRE);
        let mut u = f.uart();
        u.write(b"hi");
        // THR is a single register: last byte written wins on real HW; on
        // the fake file every write lands at +0 — assert the path ran and
        // the final byte is visible.
        assert_eq!(f.regs[RBR_THR_DLL as usize], b'i');
    }

    #[test]
    fn read_returns_available_bytes_and_stops() {
        let mut f = Fake16550::new(LSR_THRE | LSR_DR);
        f.regs[RBR_THR_DLL as usize] = b'A';
        let mut u = f.uart();
        let mut buf = [0u8; 4];
        // DR stays set in the fake — read drains up to buf len.
        let n = u.read(&mut buf);
        assert_eq!(n, 4);
        assert_eq!(&buf, b"AAAA");
    }

    #[test]
    fn read_returns_zero_when_dr_clear() {
        let f = Fake16550::new(LSR_THRE);
        let mut u = f.uart();
        let mut buf = [0u8; 4];
        assert_eq!(u.read(&mut buf), 0);
    }

    #[test]
    fn send_partial_when_fifo_not_empty() {
        // THRE clear → send accepts nothing.
        let f = Fake16550::new(LSR_DR);
        let mut u = f.uart();
        assert_eq!(u.send(b"xy").unwrap(), 0);
        // THRE set → all bytes accepted.
        let f2 = Fake16550::new(LSR_THRE);
        let mut u2 = f2.uart();
        assert_eq!(u2.send(b"xy").unwrap(), 2);
        assert_eq!(f2.regs[RBR_THR_DLL as usize], b'y');
    }

    #[test]
    fn recv_wouldblock_on_empty_fifo() {
        let f = Fake16550::new(LSR_THRE);
        let mut u = f.uart();
        let mut buf = [0u8; 8];
        assert!(matches!(u.recv(&mut buf), Err(LinkError::WouldBlock)));
    }

    #[test]
    fn recv_drains_fifo() {
        let mut f = Fake16550::new(LSR_THRE | LSR_DR);
        f.regs[RBR_THR_DLL as usize] = 0x55;
        let mut u = f.uart();
        let mut buf = [0u8; 2];
        assert_eq!(u.recv(&mut buf).unwrap(), 2);
        assert_eq!(buf, [0x55, 0x55]);
    }

    #[test]
    fn mtu_is_link_default() {
        let f = Fake16550::new(LSR_THRE);
        assert_eq!(f.uart().mtu(), LINK_MTU);
    }
}
