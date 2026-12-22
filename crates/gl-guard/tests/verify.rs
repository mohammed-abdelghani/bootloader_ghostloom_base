//! G0 Verify nucleus tests: CLEAN on untouched backing, TAMPERED with exact
//! first-differing LBA after any external write (docs/01-architecture.md + docs/09-security-model.md).
//! spec: docs/01-architecture.md + docs/09-security-model.md

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::vec::Vec;

use gl_guard::{Verifier, VerifyOutcome, VerifyRange};
use gl_hal::{BlkError, BlockRead, SOFT_CRC32C};

struct RamBacking {
    data: Vec<u8>,
}

impl BlockRead for RamBacking {
    fn block_size(&self) -> u32 {
        512
    }
    fn num_blocks(&self) -> u64 {
        (self.data.len() / 512) as u64
    }
    fn read_blocks(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), BlkError> {
        if lba.saturating_add((buf.len() / 512) as u64) > self.num_blocks() {
            return Err(BlkError::BadLba);
        }
        let s = lba as usize * 512;
        buf.copy_from_slice(&self.data[s..s + buf.len()]);
        Ok(())
    }
}

#[test]
fn clean_when_backing_untouched() {
    let mut backing = RamBacking {
        data: vec![0x5A; 32 * 512],
    };
    let ranges = [VerifyRange::new(0, 16), VerifyRange::new(20, 8)];
    let plan = Verifier::pre_verify(&mut backing, &ranges, &SOFT_CRC32C)
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(plan.block_crcs.len(), 24);
    let outcome = Verifier::post_verify(&mut backing, &plan, &SOFT_CRC32C)
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(outcome, VerifyOutcome::Clean);
}

#[test]
fn tampered_reports_first_differing_lba() {
    let mut backing = RamBacking {
        data: vec![0x5A; 32 * 512],
    };
    let ranges = [VerifyRange::new(0, 16), VerifyRange::new(20, 8)];
    let plan = Verifier::pre_verify(&mut backing, &ranges, &SOFT_CRC32C)
        .unwrap_or_else(|e| panic!("{e:?}"));

    // a write inside range 1 (LBA 25) — simulated guest escape (the negative
    // test of docs/04-development.md C-08 shape)
    backing.data[25 * 512 + 100] ^= 0xFF;
    let outcome = Verifier::post_verify(&mut backing, &plan, &SOFT_CRC32C)
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        outcome,
        VerifyOutcome::Tampered {
            range: 1,
            first_bad_lba: 25
        },
        "first differing LBA must be exact"
    );
}

#[test]
fn first_difference_across_range_boundary() {
    let mut backing = RamBacking {
        data: vec![0x11; 32 * 512],
    };
    let ranges = [VerifyRange::new(4, 12)];
    let plan = Verifier::pre_verify(&mut backing, &ranges, &SOFT_CRC32C)
        .unwrap_or_else(|e| panic!("{e:?}"));
    // corrupt at the very first block of the range
    backing.data[4 * 512] ^= 0x01;
    let outcome = Verifier::post_verify(&mut backing, &plan, &SOFT_CRC32C)
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        outcome,
        VerifyOutcome::Tampered {
            range: 0,
            first_bad_lba: 4
        }
    );
}

#[test]
fn out_of_range_read_is_surfaced() {
    let mut backing = RamBacking {
        data: vec![0u8; 8 * 512],
    };
    let ranges = [VerifyRange::new(0, 100)]; // beyond the device
    assert!(Verifier::pre_verify(&mut backing, &ranges, &SOFT_CRC32C).is_err());
}
