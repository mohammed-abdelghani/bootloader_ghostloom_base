//! SDHCI (SD Host Controller) block driver — PIO polling mode only
//! (docs/02-components.md). Implements [`gl_hal::BlockRead`]; there is no write path
//! in this crate, so verify/COW layers can read but never write.
//!
//! Register map and bit definitions follow the SD Host Controller spec as
//! implemented by QEMU `generic-sdhci` (raspi4b Arasan) — offsets verified
//! against `hw/sd/sdhci-internal.h`. Card protocol is the SD standard:
//! CMD0 → CMD8 → ACMD41 (OCR poll) → CMD3 (RCA) → CMD7 (select) → CMD16
//! (512 B blocks) → CMD17 per-block reads. Capacity comes from CMD9/CSD
//! v2 (DEVICE_SIZE, 22-bit sector count − 1).
//!
//! 1-bit bus, 3.3 V, 512-byte blocks — the minimal bring-up configuration;
//! 4-bit/UHS tuning is a later optimization, not a correctness issue.

use crate::allowlist::Allowlist;
use crate::mmio::{read_u8, read_u32, write_u8, write_u32};
use gl_hal::{BlkError, BlockRead};

// ---- Register offsets (byte) ----
const BLK_SIZECNT: u64 = 0x04; // u32: low16 = block size, high16 = count
const ARGUMENT: u64 = 0x08;
const TRNMOD_CMD: u64 = 0x0C; // u32: low16 = transfer mode, high16 = command
const RSPREG0: u64 = 0x10;
const RSPREG1: u64 = 0x14;
const RSPREG3: u64 = 0x1C; // CSD bytes 0..2 for 136-bit responses
const BUF_DATA: u64 = 0x20;
const PRESENT_STATE: u64 = 0x24;
const POWER_CTRL: u64 = 0x29;
const CLK_CTRL: u64 = 0x2C; // u16 clock + u8 timeout + u8 reset
const SW_RESET: u64 = 0x2F;
const INT_STATUS: u64 = 0x30; // u32: low16 normal, high16 error
const INT_STATUS_EN: u64 = 0x34; // u32: low16 normal en, high16 error en

// ---- Present State bits ----
const PRS_CMD_INHIBIT: u32 = 0x0001;
const PRS_DATA_INHIBIT: u32 = 0x0002;
const PRS_DATA_AVAILABLE: u32 = 0x0800; // one-block buffer has data
const PRS_CARD_PRESENT: u32 = 0x0001_0000;

// ---- Clock Control bits ----
const CLK_INT_EN: u32 = 0x0001;
const CLK_INT_STABLE: u32 = 0x0002;
const CLK_SDCLK_EN: u32 = 0x0004;

// ---- Transfer Mode bits ----
const TRNS_READ: u32 = 0x0010;

// ---- Command register encoding (u16 @0x0E) ----
// bits[1:0] response select: 0=none, 1=136-bit, 2=48-bit, 3=48-bit+busy;
// bit5 = data present; bits[13:8] = command index.
const RSP_NONE: u16 = 0;
const RSP_136: u16 = 1;
const RSP_48: u16 = 2;
const RSP_48_BUSY: u16 = 3;
const CMD_DATA: u16 = 0x20;

const fn cmd_reg(index: u16, resp: u16, data: bool) -> u16 {
    (index << 8) | (if data { CMD_DATA } else { 0 }) | resp
}

// SD commands
const CMD_GO_IDLE: u16 = 0;
const CMD_ALL_SEND_CID: u16 = 2;
const CMD_SEND_REL_ADDR: u16 = 3;
const CMD_SELECT_CARD: u16 = 7;
const CMD_IF_COND: u16 = 8;
const CMD_SEND_CSD: u16 = 9;
const CMD_APP_CMD: u16 = 55;
const CMD_READ_BLOCK: u16 = 17;
const CMD_SET_BLOCKLEN: u16 = 16;
const ACMD_SD_SEND_OP_COND: u16 = 41;

const OCR_BUSY: u32 = 1 << 31;
const OCR_CCS: u32 = 1 << 30; // high-capacity: LBA addressing
const OCR_HCS: u32 = 1 << 20; // host capacity support → SDHC negotiation
const OCR_VOLTAGE_WINDOW: u32 = 0x40FF_8000;

/// Bounded MMIO poll — a wedged controller must not hang the session
/// (same contract as the virtio used-ring timeout). 100k trapped MMIO
/// reads ≈ 0.1–1 s on QEMU TCG — generous for a live controller
/// (commands complete in µs–ms), fatal-fast for a dead one.
const POLL_LIMIT: u32 = 100_000;

/// SDHCI block device over PIO polling. One card, one outstanding
/// command — single-core bring-up (AP-7).
pub struct SdhciBlk {
    base: u64,
    allow: Allowlist,
    num_blocks: u64,
    /// CCS card: LBA addressing. SDSC: byte addressing (lba * 512).
    high_capacity: bool,
}

impl SdhciBlk {
    /// Probe + initialize the card. Fails fast with [`BlkError::Io`] when
    /// the controller or card does not answer — callers skip the device.
    ///
    /// `allow` must cover `base..base+0x100` (the SDHCI register file).
    pub fn new(base: u64, allow: Allowlist) -> Result<Self, BlkError> {
        let mut dev = Self {
            base,
            allow,
            num_blocks: 0,
            high_capacity: false,
        };
        dev.init()?;
        Ok(dev)
    }

    #[inline]
    fn rd8(&self, off: u64) -> u8 {
        // SAFETY: `base + off` is an SDHCI register inside the device's
        // allowlist; read_u8 enforces the touch policy.
        unsafe { read_u8(self.base + off, &self.allow) }
    }
    #[inline]
    fn wr8(&self, off: u64, v: u8) {
        // SAFETY: `base + off` is an SDHCI register inside the device's
        // allowlist; write_u8 enforces the touch policy.
        unsafe { write_u8(self.base + off, v, &self.allow) }
    }
    #[inline]
    fn rd32(&self, off: u64) -> u32 {
        // SAFETY: `base + off` is an SDHCI register inside the device's
        // allowlist; read_u32 enforces the touch policy.
        unsafe { read_u32(self.base + off, &self.allow) }
    }
    #[inline]
    fn wr32(&self, off: u64, v: u32) {
        // SAFETY: `base + off` is an SDHCI register inside the device's
        // allowlist; write_u32 enforces the touch policy.
        unsafe { write_u32(self.base + off, v, &self.allow) }
    }

    fn poll_reg(&self, off: u64, mask: u32, want: bool) -> Result<(), BlkError> {
        for _ in 0..POLL_LIMIT {
            if (self.rd32(off) & mask != 0) == want {
                return Ok(());
            }
            core::hint::spin_loop();
        }
        Err(BlkError::Io)
    }

    #[inline]
    fn cmd_idle(&mut self) -> Result<(), BlkError> {
        self.poll_reg(PRESENT_STATE, PRS_CMD_INHIBIT | PRS_DATA_INHIBIT, false)
    }

    fn check_errors(&mut self) -> Result<(), BlkError> {
        let st = self.rd32(INT_STATUS);
        if st >> 16 != 0 {
            self.wr32(INT_STATUS, st); // W1C clear
            return Err(BlkError::Io);
        }
        Ok(())
    }

    /// Issue a no-data command. Returns RSPREG0 for 48-bit responses.
    fn cmd(&mut self, index: u16, arg: u32, resp: u16) -> Result<u32, BlkError> {
        self.cmd_idle()?;
        self.wr32(ARGUMENT, arg);
        // TRNMOD @0x0C (u16) + CMDREG @0x0E (u16) in one aligned u32 write.
        self.wr32(TRNMOD_CMD, (cmd_reg(index, resp, false) as u32) << 16);
        self.poll_reg(PRESENT_STATE, PRS_CMD_INHIBIT, false)?;
        self.check_errors()?;
        if resp == RSP_48_BUSY {
            // R1b: wait out the busy period on the data path too.
            self.cmd_idle()?;
        }
        if resp != RSP_NONE {
            Ok(self.rd32(RSPREG0))
        } else {
            Ok(0)
        }
    }

    /// Issue CMD17 (READ_BLOCK) for one 512-byte block into `buf`.
    fn read_block(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), BlkError> {
        debug_assert_eq!(buf.len(), 512);
        self.cmd_idle()?;
        let arg = if self.high_capacity {
            lba
        } else {
            lba.saturating_mul(512)
        };
        self.wr32(BLK_SIZECNT, (1 << 16) | 512);
        self.wr32(ARGUMENT, arg as u32);
        // Transfer mode: PIO read, single block (no DMA, no multi).
        self.wr32(
            TRNMOD_CMD,
            ((cmd_reg(CMD_READ_BLOCK, RSP_48, true) as u32) << 16) | TRNS_READ,
        );
        // PIO read: DATA_INHIBIT stays set until the host drains the
        // buffer — waiting for it BEFORE reading deadlocks (measured:
        // PRNSTS stuck at DATA_INHIBIT|DATA_AVAILABLE, poll timeout).
        // Buffer Read Enable (0x0800) signals the block is readable.
        self.poll_reg(PRESENT_STATE, PRS_DATA_AVAILABLE, true)?;
        let (chunks, rem) = buf.as_chunks_mut::<4>();
        debug_assert!(rem.is_empty());
        for chunk in chunks {
            chunk.copy_from_slice(&self.rd32(BUF_DATA).to_le_bytes());
        }
        self.check_errors()?;
        // Transfer completes once the buffer is drained.
        self.cmd_idle()?;
        Ok(())
    }

    /// Controller + card bring-up. Any step failing → BlkError::Io.
    fn init(&mut self) -> Result<(), BlkError> {
        // 1) Software reset (all blocks), then wait for it to clear.
        self.wr8(SW_RESET, 0x01);
        for _ in 0..POLL_LIMIT {
            if self.rd8(SW_RESET) & 0x01 == 0 {
                break;
            }
            core::hint::spin_loop();
        }
        // 2) Enable all status bits so events land in INT_STATUS.
        self.wr32(INT_STATUS_EN, 0xFFFF_FFFF);
        // 3) Power on + bus voltage (PWRCON: bit0 on, bits[3:1] voltage).
        self.wr8(POWER_CTRL, 0x0F);
        // 4) Clock: internal clock + SDCLK enable, poll stable.
        self.wr32(CLK_CTRL, CLK_INT_EN | CLK_SDCLK_EN);
        self.poll_reg(CLK_CTRL, CLK_INT_STABLE, true)?;
        // 5) Wait for card detect, then GO_IDLE.
        self.poll_reg(PRESENT_STATE, PRS_CARD_PRESENT, true)?;
        self.cmd(CMD_GO_IDLE, 0, RSP_NONE)?;
        // 6) CMD8 (SDv2 voltage check) — optional: ignore failure for SDv1.
        let _ = self.cmd(CMD_IF_COND, 0x1AA5, RSP_48);
        // 7) ACMD41 loop: CMD55 prefix then SD_SEND_OP_COND until busy.
        let mut ocr = 0u32;
        for _ in 0..100 {
            // Pre-RCA: CMD55's argument is ignored until CMD3 assigns one.
            self.cmd(CMD_APP_CMD, 0, RSP_48)?;
            ocr = self.cmd(ACMD_SD_SEND_OP_COND, OCR_VOLTAGE_WINDOW | OCR_HCS, RSP_48)?;
            if ocr & OCR_BUSY != 0 {
                break;
            }
            // ~1 ms between retries on real HW; spin is fine on QEMU.
        }
        if ocr & OCR_BUSY == 0 {
            return Err(BlkError::Io);
        }
        self.high_capacity = ocr & OCR_CCS != 0;
        // 8) CID (optional but standard), RCA, SELECT, block length.
        self.cmd(CMD_ALL_SEND_CID, 0, RSP_136)?;
        let rca_resp = self.cmd(CMD_SEND_REL_ADDR, 0, RSP_48)?;
        let mut rca = ((rca_resp >> 16) & 0xFFFF) as u16;
        if rca == 0 {
            rca = 0x1234; // host-assigned fallback
        }
        // CMD9 SEND_CSD is only valid in STANDBY (before selection —
        // measured: in transfer state QEMU returns sd_invalid_state and
        // the 136-bit response never arrives). Read capacity first.
        let rca_arg = (rca as u32) << 16;
        self.num_blocks = self.read_capacity(rca_arg)?;
        // CMD7 SELECT takes RCA<<16 | 1 (bit0=1 selects; 0 deselects).
        self.cmd(CMD_SELECT_CARD, rca_arg | 1, RSP_48_BUSY)?;
        self.cmd(CMD_SET_BLOCKLEN, 512, RSP_48)?;
        Ok(())
    }

    /// CMD9 + CSD v2 decode → sector count. CSD arrives as a 136-bit
    /// response: RSPREG3 = bytes[0..2], RSPREG2 = bytes[3..6],
    /// RSPREG1 = bytes[7..10], RSPREG0 = bytes[11..14] (big-endian bit
    /// order per the SD spec — QEMU stores them pre-shuffled).
    fn read_capacity(&mut self, rca_arg: u32) -> Result<u64, BlkError> {
        self.cmd(CMD_SEND_CSD, rca_arg, RSP_136)?;
        let r3 = self.rd32(RSPREG3);
        let r1 = self.rd32(RSPREG1);
        // CSD byte0 = top byte of RSPREG3 (QEMU packs csd[0..2] there).
        let csd0 = (r3 >> 16) as u8;
        if csd0 >> 6 != 1 {
            return Err(BlkError::Io); // not CSD v2 — SDSC/unknown
        }
        // DEVICE_SIZE: CSD bytes 7-9, 22-bit count of 512 KiB units
        // minus one (SD spec; QEMU sd.c: size/(512*KiB) - 1 → csd[7..9]).
        // BlockRead counts 512-byte sectors → ×1024.
        let b7 = (r1 >> 24) as u8;
        let b8 = (r1 >> 16) as u8;
        let b9 = (r1 >> 8) as u8;
        let c_size = (((b7 & 0x3F) as u64) << 16) | ((b8 as u64) << 8) | b9 as u64;
        Ok((c_size + 1) * 1024)
    }
}

impl BlockRead for SdhciBlk {
    // spec: docs/01-architecture.md (BlockRead)
    fn block_size(&self) -> u32 {
        512
    }

    fn num_blocks(&self) -> u64 {
        self.num_blocks
    }

    fn read_blocks(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), BlkError> {
        if !buf.len().is_multiple_of(512) {
            return Err(BlkError::BadBuffer);
        }
        if lba.saturating_add((buf.len() / 512) as u64) > self.num_blocks {
            return Err(BlkError::BadLba);
        }
        let mut off = 0usize;
        for i in 0..(buf.len() / 512) {
            let chunk = &mut buf[off..off + 512];
            self.read_block(lba + i as u64, chunk)?;
            off += 512;
        }
        Ok(())
    }
}
