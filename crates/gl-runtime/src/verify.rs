//! G0 Pre/Post Verify over profile-declared storage (docs/01-architecture.md, docs/09-security-model.md
//!, conformance C-03/C-07/C-08).
//!
//! Runs inside the GL-Link session: PRE at `SESSION_OPEN` for the partitions
//! the session's `verify_scope` names, POST when the session ends —
//! `STATE_CLEAN` or `STATE_TAMPERED` with the first differing LBA. Every
//! access is `BlockRead`-only: the verify path has no write
//! capability by type, so "no writes" is structural, not a promise.
//!
//! Only storage kinds with a firmware read driver participate —
//! `virtio` ([`gl_drivers::VirtioBlk`]) and `sd` ([`gl_drivers::SdhciBlk`],
//! PIO poll mode); other kinds are skipped and the host reports the
//! capability gap. Partition geometry is not in the
//! profile schema yet, so the verified range is the device head bounded by
//! [`VERIFY_MAX_BLOCKS`] — documented limitation until partition tables
//! land (phase 3).

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write as _;
use gl_drivers::virtio_blk::{AvailRing, Desc, QueueMemory, UsedRing};
use gl_drivers::{AllowedRange, Allowlist, SdhciBlk, VirtioBlk};
use gl_hal::{BlockRead, Crc32c};
use gl_link::device::DeviceSession;
use gl_link::payload;

use crate::link::RamSink;

/// Verified window per device: 8192 × 512 B = 4 MiB → 32 KiB of CRCs.
/// SDHCI is PIO-polled — every block costs ~130 trapped MMIO reads, so
/// its window is smaller (still MiB-scale; partition geometry is a
/// documented limitation until phase 3+ tables land).
const VERIFY_MAX_BLOCKS_VIRTIO: u64 = 8192;
const VERIFY_MAX_BLOCKS_SD: u64 = 2048;
const BLOCK: usize = 512;
/// Blocks per `BlockRead` call: 8 × 512 B = 4 KiB — one device round-trip
/// covers eight CRCs. On SDHCI every block costs ~130 trapped MMIO reads,
/// so per-call overhead dominates the verify wall time.
const CHUNK_BLOCKS: u64 = 8;

/// virtio split-ring memory for one device (desc + avail + used), carved
/// from a static buffer — single core, pre-handoff (AP-7), one device.
#[repr(align(4096))]
struct QueueBuf {
    raw: [u64; 768], // 6 KiB: desc 4 KiB @0, avail 520 B @4096, used 1028 B @4616
}
static mut VQ: QueueBuf = QueueBuf { raw: [0; 768] };

fn queue_memory() -> QueueMemory {
    // SAFETY: VQ is payload-static RAM written once here on a single core
    // before any device DMA; the layout mirrors QueueMemory's contract.
    unsafe {
        let base = core::ptr::addr_of_mut!(VQ) as *mut u8;
        QueueMemory {
            desc: base as *mut Desc,
            avail: base.add(4096) as *mut AvailRing,
            used: base.add(4616) as *mut UsedRing,
        }
    }
}

/// One verified storage device: driver + per-block CRC plan.
struct VerifyDev {
    id: String,
    blk: Box<dyn BlockRead>,
    /// Flat per-block CRC32C over `[0, blocks)` — the Pre-Verify snapshot.
    crcs: Vec<u32>,
    blocks: u64,
}

/// Session-scoped verify state: populated at SESSION_OPEN, consumed at
/// session end. Empty when the session declared no storage scope.
pub struct SessionVerify {
    devs: Vec<VerifyDev>,
    /// CRC-32C provider: hardware `crc32cx` on AArch64 parts with FEAT_CRC32,
    /// the portable slice-by-8 reference elsewhere (docs/10-design-decisions.md D-13).
    crc: &'static dyn Crc32c,
}

impl SessionVerify {
    pub fn new() -> Self {
        Self {
            devs: Vec::new(),
            crc: gl_drivers::platform_crc32c(),
        }
    }

    /// True when at least one device was verified (post must run).
    pub fn armed(&self) -> bool {
        !self.devs.is_empty()
    }

    /// Resolve `session.verify_scope` against profile storage partitions and
    /// run Pre-Verify on each matching virtio device. Emits LOG_EVENTs and
    /// the VERIFY session state. Never fails the session — a device that
    /// cannot be read reports `VERIFY.pre error` and stays out of the plan.
    pub fn pre_verify(
        &mut self,
        session: &mut DeviceSession<RamSink>,
        console: &mut dyn gl_hal::Console,
    ) {
        let Some(open) = session.session.clone() else {
            return;
        };
        let scope: Vec<String> = open
            .verify_scope
            .iter()
            .filter_map(|s| String::from_utf8(s.clone()).ok())
            .collect();
        if scope.is_empty() {
            return;
        }
        let profile = &crate::ctx().profile;
        for st in &profile.storage {
            let Some(base) = st.base else { continue };
            if !matches!(
                st.kind,
                gl_profile::StorageType::Virtio | gl_profile::StorageType::Sd
            ) {
                continue;
            }
            let hit = st
                .partitions
                .iter()
                .any(|p| scope.iter().any(|s| *s == p.name || *s == st.id));
            if !hit {
                continue;
            }
            match self.verify_one(st.id.as_str(), base, st.kind) {
                Ok(dev) => {
                    let mut line = String::new();
                    let _ = write!(
                        line,
                        "VERIFY.pre {} blocks={} crcs={}..",
                        dev.id,
                        dev.blocks,
                        dev.crcs.len()
                    );
                    // Aggregate checksum: XOR of per-block CRCs — the
                    // "checksum" half of C-03, reported for the host log.
                    let xor = dev.crcs.iter().fold(0u32, |a, c| a ^ c);
                    let _ = write!(line, " xor=0x{xor:08x}");
                    self.push(session, console, payload::LOG_INFO, &line);
                    self.devs.push(dev);
                }
                Err(e) => {
                    let mut line = String::new();
                    let _ = write!(line, "VERIFY.pre {} error: {e}", st.id);
                    self.push(session, console, payload::LOG_ERROR, &line);
                }
            }
        }
        if self.armed() {
            // Queued on the session's out-buffer; the next poll flushes it.
            let _ = session.push_state(payload::STATE_RUNNING, payload::STAGE_S3, b"verify pre ok");
        }
    }

    /// Re-read every verified device and compare against the Pre plan.
    /// Emits `VERIFY.post CLEAN` or `VERIFY.post TAMPERED lba=N` plus the
    /// CLEAN/TAMPERED session state (docs/01-architecture.md terminal states).
    pub fn post_verify(
        &mut self,
        session: &mut DeviceSession<RamSink>,
        console: &mut dyn gl_hal::Console,
    ) {
        if self.devs.is_empty() {
            return;
        }
        let mut tampered: Option<(String, u64)> = None;
        for i in 0..self.devs.len() {
            // Split the borrow: the driver mutates, the id only reads.
            let dev = &mut self.devs[i];
            let id = dev.id.clone();
            match check_dev(dev, self.crc) {
                Ok(()) => {}
                Err(first_bad) => {
                    if tampered.is_none() {
                        tampered = Some((id, first_bad));
                    }
                }
            }
        }
        let total_clean = tampered.is_none();
        match tampered {
            None if total_clean => {
                let mut line = String::from("VERIFY.post CLEAN");
                for dev in &self.devs {
                    let _ = write!(line, " {}={}", dev.id, dev.blocks);
                }
                self.push(session, console, payload::LOG_INFO, &line);
                let _ =
                    session.push_state(payload::STATE_CLEAN, payload::STAGE_S3, line.as_bytes());
            }
            Some((id, lba)) => {
                let mut line = String::new();
                let _ = write!(line, "VERIFY.post TAMPERED {id} first_bad_lba={lba}");
                self.push(session, console, payload::LOG_ERROR, &line);
                let _ =
                    session.push_state(payload::STATE_TAMPERED, payload::STAGE_S3, line.as_bytes());
            }
            None => {}
        }
    }

    /// Probe + initialize one storage device and snapshot its head.
    /// `kind` selects the driver: virtio-mmio needs the 0x200 register
    /// window, SDHCI fits the profile-declared 0x100.
    fn verify_one(
        &mut self,
        id: &str,
        base: u64,
        kind: gl_profile::StorageType,
    ) -> Result<VerifyDev, String> {
        let size = match kind {
            gl_profile::StorageType::Sd => 0x100,
            _ => 0x200,
        };
        let allow = Allowlist::single(AllowedRange { base, size });
        let mut blk: Box<dyn BlockRead> = match kind {
            gl_profile::StorageType::Virtio => Box::new(
                VirtioBlk::new(base, allow, queue_memory()).map_err(|e| alloc::format!("{e}"))?,
            ),
            gl_profile::StorageType::Sd => {
                Box::new(SdhciBlk::new(base, allow).map_err(|e| alloc::format!("{e}"))?)
            }
            _ => return Err(alloc::string::String::from("no read driver")),
        };
        let max_blocks = match kind {
            gl_profile::StorageType::Sd => VERIFY_MAX_BLOCKS_SD,
            _ => VERIFY_MAX_BLOCKS_VIRTIO,
        };
        let blocks = blk.num_blocks().min(max_blocks);
        let mut crcs = Vec::with_capacity(blocks as usize);
        let mut buf = [0u8; (CHUNK_BLOCKS as usize) * BLOCK];
        let mut lba = 0u64;
        while lba < blocks {
            let n = ((blocks - lba) as usize).min(CHUNK_BLOCKS as usize);
            blk.read_blocks(lba, &mut buf[..n * BLOCK])
                .map_err(|e| alloc::format!("read lba {lba}: {e}"))?;
            for block in buf[..n * BLOCK].as_chunks::<BLOCK>().0 {
                crcs.push(self.crc.crc32c(block));
            }
            lba += n as u64;
        }
        Ok(VerifyDev {
            id: String::from(id),
            blk,
            crcs,
            blocks,
        })
    }

    /// Queue a LOG_EVENT. The console mirror is deliberately absent: the
    /// console UART IS the link transport during a session — raw text
    /// there corrupts COBS framing (measured: undecodable bytes starved
    /// the decoder in conformance C-03).
    fn push(
        &self,
        session: &mut DeviceSession<RamSink>,
        _console: &mut dyn gl_hal::Console,
        level: u8,
        text: &str,
    ) {
        let _ = session.push_log(0, payload::STAGE_S3, level, text.as_bytes());
    }
}

impl Default for SessionVerify {
    fn default() -> Self {
        Self::new()
    }
}

/// Re-read `dev` chunk-wise and return the first LBA whose CRC differs
/// (free fn — keeps the `&mut self.devs` iteration borrow simple). Early
/// exit inside a chunk: a tampered run stops at the bad block, not the
/// end of the device.
fn check_dev(dev: &mut VerifyDev, crc: &dyn Crc32c) -> Result<(), u64> {
    let mut buf = [0u8; (CHUNK_BLOCKS as usize) * BLOCK];
    let mut lba = 0u64;
    while lba < dev.blocks {
        let n = ((dev.blocks - lba) as usize).min(CHUNK_BLOCKS as usize);
        dev.blk
            .read_blocks(lba, &mut buf[..n * BLOCK])
            .map_err(|_| lba)?;
        for (i, block) in buf[..n * BLOCK].as_chunks::<BLOCK>().0.iter().enumerate() {
            if crc.crc32c(block) != dev.crcs[(lba as usize) + i] {
                return Err(lba + i as u64);
            }
        }
        lba += n as u64;
    }
    Ok(())
}
