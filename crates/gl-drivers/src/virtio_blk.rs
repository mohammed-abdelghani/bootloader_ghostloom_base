//! virtio-mmio block device (docs/02-components.md): the QEMU CI reference backing store.
//! Modern (v2) virtio-mmio transport, split ring, single in-flight request,
//! polled used-ring completion (AP-7: single core, no interrupts in v1).
//! Queue buffers live in RAM the runtime hands over; the request header and
//! status byte are owned by the driver so descriptor addresses stay valid
//! until completion.
//!
//! Register/config offsets per the virtio 1.x MMIO transport spec; device base
//! comes from the profile (UNVERIFIED until measured on QEMU).
//!
//! spec: docs/01-architecture.md (implements BlockRead — no write path in this crate)

use crate::allowlist::Allowlist;
use crate::mmio::{read_u32, read_u64, write_u32, write_u64};
use gl_hal::{BlkError, BlockRead};

// virtio-mmio register offsets (v2 transport)
const REG_MAGIC: u64 = 0x000;
const REG_VERSION: u64 = 0x004;
const REG_DEVICE_ID: u64 = 0x008;
const REG_DEVICE_FEATURES: u64 = 0x010;
const REG_DEVICE_FEATURES_SEL: u64 = 0x014;
const REG_DRIVER_FEATURES: u64 = 0x020;
const REG_DRIVER_FEATURES_SEL: u64 = 0x024;
const REG_QUEUE_SEL: u64 = 0x030;
const REG_QUEUE_NUM_MAX: u64 = 0x034;
const REG_QUEUE_NUM: u64 = 0x038;
const REG_QUEUE_READY: u64 = 0x044;
const REG_QUEUE_NOTIFY: u64 = 0x050;
const REG_INT_ACK: u64 = 0x064;
const REG_STATUS: u64 = 0x070;
const REG_QUEUE_DESC_LOW: u64 = 0x080;
const REG_QUEUE_DESC_HIGH: u64 = 0x084;
const REG_QUEUE_AVAIL_LOW: u64 = 0x090;
const REG_QUEUE_AVAIL_HIGH: u64 = 0x094;
const REG_QUEUE_USED_LOW: u64 = 0x0A0;
const REG_QUEUE_USED_HIGH: u64 = 0x0A4;
/// Device-specific config space (block capacity, u64 LBA count).
const REG_CONFIG_CAPACITY: u64 = 0x100;

// virtio status bits
const ST_ACKNOWLEDGE: u32 = 1;
const ST_DRIVER: u32 = 2;
const ST_DRIVER_OK: u32 = 4;
const ST_FEATURES_OK: u32 = 8;
const ST_FAILED: u32 = 128;

/// Feature bit 32 (VIRTIO_F_VERSION_1) — high word of the 64-bit features.
const FEAT_VERSION_1_HI: u32 = 1 << 0;
const VIRTIO_BLK_F_RO: u64 = 1 << 5;

const VIRTIO_BLK_T_IN: u32 = 0;

const MAGIC_VALUE: u32 = 0x7472_6976; // "virt"
const VERSION_MMIO_V2: u32 = 2;
const BLOCK_DEVICE_ID: u32 = 2;

pub const MAX_QUEUE: usize = 256;
const DESC_F_NEXT: u16 = 1;
const DESC_F_WRITE: u16 = 2;
const REQ_HEADER_SIZE: usize = 16;
const STATUS_SIZE: usize = 1;
/// Virtio status byte: OK.
const VIRTIO_BLK_S_OK: u8 = 0;

/// One split-ring descriptor (16 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct Desc {
    addr: u64,
    len: u32,
    flags: u16,
    next: u16,
}

/// avail ring: flags, idx, ring[len] (used_event omitted: EVENT_IDX off).
#[repr(C)]
pub struct AvailRing {
    pub flags: u16,
    pub idx: u16,
    pub ring: [u16; MAX_QUEUE],
}

/// used ring: flags, idx, entries[len/2].
#[repr(C)]
pub struct UsedRing {
    pub flags: u16,
    pub idx: u16,
    pub entries: [UsedElem; MAX_QUEUE / 2],
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct UsedElem {
    pub id: u32,
    pub len: u32,
}

/// Queue memory laid out by the runtime (must be RAM-resident, device-coherent
/// on QEMU; real boards may need cache maintenance — handled in gl-runtime).
pub struct QueueMemory {
    pub desc: *mut Desc,
    pub avail: *mut AvailRing,
    pub used: *mut UsedRing,
}

/// virtio-mmio block driver, queue 0, one request in flight.
pub struct VirtioBlk {
    base: u64,
    allow: Allowlist,
    queue: QueueMemory,
    last_used_idx: u16,
    num_blocks: u64,
    /// Owned request header (address handed to the device).
    header: [u8; REQ_HEADER_SIZE],
    /// Owned status byte (address handed to the device).
    status: [u8; STATUS_SIZE],
}

impl VirtioBlk {
    /// Probe and initialize. Errors (not panics) on missing/incompatible device.
    pub fn new(base: u64, allow: Allowlist, queue: QueueMemory) -> Result<Self, BlkError> {
        let num_blocks: u64;
        // SAFETY: all register accesses are on the device's allowlisted range
        // (built by the board from hw_touch_allowlist). Probe reads are T0;
        // configuration writes are T1 on a peripheral this profile owns.
        unsafe {
            if read_u32(base + REG_MAGIC, &allow) != MAGIC_VALUE {
                return Err(BlkError::Unsupported);
            }
            if read_u32(base + REG_VERSION, &allow) != VERSION_MMIO_V2 {
                return Err(BlkError::Unsupported);
            }
            if read_u32(base + REG_DEVICE_ID, &allow) != BLOCK_DEVICE_ID {
                return Err(BlkError::Unsupported);
            }
            // reset, then acknowledge/driver
            write_u32(base + REG_STATUS, 0, &allow);
            write_u32(base + REG_STATUS, ST_ACKNOWLEDGE, &allow);
            write_u32(base + REG_STATUS, ST_ACKNOWLEDGE | ST_DRIVER, &allow);
            // Feature negotiation (virtio-mmio v2): DeviceFeatures is read
            // through DeviceFeaturesSel halves; DriverFeatures is written
            // the same way. VIRTIO_F_VERSION_1 (bit 32 = high-half bit 0)
            // must be offered by the device and accepted by the driver.
            write_u32(base + REG_DEVICE_FEATURES_SEL, 0, &allow);
            let _feat_lo = read_u32(base + REG_DEVICE_FEATURES, &allow);
            write_u32(base + REG_DEVICE_FEATURES_SEL, 1, &allow);
            let feat_hi = read_u32(base + REG_DEVICE_FEATURES, &allow);
            if feat_hi & FEAT_VERSION_1_HI == 0 {
                write_u32(base + REG_STATUS, ST_FAILED, &allow);
                return Err(BlkError::Unsupported);
            }
            write_u32(base + REG_DRIVER_FEATURES_SEL, 1, &allow);
            write_u32(base + REG_DRIVER_FEATURES, FEAT_VERSION_1_HI, &allow);
            write_u32(base + REG_DRIVER_FEATURES_SEL, 0, &allow);
            write_u32(base + REG_DRIVER_FEATURES, 0, &allow);
            let cur = read_u32(base + REG_STATUS, &allow);
            write_u32(base + REG_STATUS, cur | ST_FEATURES_OK, &allow);
            if read_u32(base + REG_STATUS, &allow) & ST_FEATURES_OK == 0 {
                write_u32(base + REG_STATUS, ST_FAILED, &allow);
                return Err(BlkError::Unsupported);
            }
            // queue 0
            write_u32(base + REG_QUEUE_SEL, 0, &allow);
            let max = read_u32(base + REG_QUEUE_NUM_MAX, &allow);
            if (max as usize) < MAX_QUEUE {
                write_u32(base + REG_STATUS, ST_FAILED, &allow);
                return Err(BlkError::Unsupported);
            }
            write_u32(base + REG_QUEUE_NUM, MAX_QUEUE as u32, &allow);
            write_u64(
                base + REG_QUEUE_DESC_LOW,
                queue.desc as *const Desc as u64,
                &allow,
            );
            write_u64(
                base + REG_QUEUE_AVAIL_LOW,
                queue.avail as *const AvailRing as u64,
                &allow,
            );
            write_u64(
                base + REG_QUEUE_USED_LOW,
                queue.used as *const UsedRing as u64,
                &allow,
            );
            write_u32(base + REG_QUEUE_READY, 1, &allow);
            write_u32(base + REG_INT_ACK, 0xFFFF_FFFF, &allow);
            let cur = read_u32(base + REG_STATUS, &allow);
            write_u32(base + REG_STATUS, cur | ST_DRIVER_OK, &allow);

            num_blocks = read_u64(base + REG_CONFIG_CAPACITY, &allow);
        }
        Ok(Self {
            base,
            allow,
            queue,
            last_used_idx: 0,
            num_blocks,
            header: [0; REQ_HEADER_SIZE],
            status: [0; STATUS_SIZE],
        })
    }

    /// Device-reported read-only flag (VIRTIO_BLK_F_RO, feature bit 5).
    pub fn read_only_device(&self) -> bool {
        // SAFETY: feature-register reads are inside the allowlisted range.
        unsafe {
            write_u32(self.base + REG_DEVICE_FEATURES_SEL, 0, &self.allow);
            read_u32(self.base + REG_DEVICE_FEATURES, &self.allow) & (VIRTIO_BLK_F_RO as u32) != 0
        }
    }

    /// Issue one IN request and poll for completion.
    fn read_req(&mut self, sector: u64, data: &mut [u8]) -> Result<(), BlkError> {
        let head: u16 = 0; // single in-flight: descriptors 0,1,2 always
        // SAFETY: queue memory is exclusively owned by this driver; the header
        // and status bytes are `self` fields (stable addresses), and `data`
        // lives until this call returns — all pointers stay valid through the
        // completion poll below.
        unsafe {
            let descs = core::slice::from_raw_parts_mut(self.queue.desc, MAX_QUEUE);
            // header: type u32, reserved u32, sector u64 (little-endian)
            self.header[0..4].copy_from_slice(&VIRTIO_BLK_T_IN.to_le_bytes());
            self.header[4..8].copy_from_slice(&[0u8; 4]);
            self.header[8..16].copy_from_slice(&sector.to_le_bytes());
            descs[0] = Desc {
                addr: self.header.as_ptr() as u64,
                len: REQ_HEADER_SIZE as u32,
                flags: DESC_F_NEXT, // device reads the header; chain on
                next: 1,
            };
            descs[1] = Desc {
                addr: data.as_ptr() as u64,
                len: data.len() as u32,
                flags: DESC_F_NEXT | DESC_F_WRITE, // device writes data; chain on
                next: 2,
            };
            descs[2] = Desc {
                addr: self.status.as_ptr() as u64,
                len: STATUS_SIZE as u32,
                flags: DESC_F_WRITE, // device writes the status (last)
                next: 0,
            };
            let avail = &mut *self.queue.avail;
            avail.ring[(avail.idx as usize) % MAX_QUEUE] = head;
            core::sync::atomic::fence(core::sync::atomic::Ordering::Release);
            avail.idx = avail.idx.wrapping_add(1);
            core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
            write_u32(self.base + REG_QUEUE_NOTIFY, 0, &self.allow);

            // poll for completion — bounded: a wedged device must not hang
            // the link session forever (conformance C-03 surfaced this as a
            // 120 s host timeout). ~1e8 spins ≈ seconds on QEMU TCG.
            let mut spins = 0u32;
            loop {
                // Volatile: the device writes this ring — a plain read can
                // be hoisted out of the spin by the optimizer.
                let used_idx =
                    core::ptr::read_volatile(core::ptr::addr_of!((*self.queue.used).idx));
                if used_idx != self.last_used_idx {
                    break;
                }
                spins += 1;
                if spins >= 10_000_000 {
                    return Err(BlkError::Io);
                }
                core::hint::spin_loop();
            }
            let entry_slot = (self.last_used_idx as usize) % (MAX_QUEUE / 2);
            let entry_id = (*self.queue.used).entries[entry_slot].id;
            if entry_id != head as u32 {
                return Err(BlkError::Io);
            }
        }
        if self.status[0] != VIRTIO_BLK_S_OK {
            return Err(BlkError::Io);
        }
        self.last_used_idx = self.last_used_idx.wrapping_add(1);
        Ok(())
    }
}

impl BlockRead for VirtioBlk {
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
        // one 512-byte block per descriptor round for bring-up simplicity;
        // multi-block descriptors land with the gl-ghost cache integration
        for (i, chunk) in buf.chunks_mut(512).enumerate() {
            self.read_req(lba + i as u64, chunk)?;
        }
        Ok(())
    }
}
