//! `gl wear` — flash wear estimator (P4-09, F-048, docs/05 §13, O-06).
//!
//! Pure host-side math: given daily write volume, partition geometry and a
//! write-amplification factor, estimate drive lifetime in days. The WA
//! factor and P/E rating are *parameters* — real values stay UNVERIFIED
//! until device datasheets land (O-06); the estimator never invents them.

/// Inputs for one wear scenario.
#[derive(Debug, Clone)]
pub struct WearInput {
    /// Partition size in bytes.
    pub partition_bytes: u64,
    /// Flash erase block size in bytes (0 → treated as 4 KiB page model).
    pub erase_block: u64,
    /// Rated program/erase cycles per block.
    pub pe_cycles: u32,
    /// Write-amplification factor (host writes × WA = flash writes).
    pub wa: f64,
    /// Sustained host write rate in bytes/day.
    pub bytes_per_day: u64,
}

/// One scenario result.
#[derive(Debug, Clone, PartialEq)]
pub struct WearEstimate {
    /// Flash bytes written per day after amplification.
    pub flash_bytes_per_day: f64,
    /// Full-partition erase cycles consumed per day.
    pub cycles_per_day: f64,
    /// Days until `pe_cycles` exhausted (f64::INFINITY if no writes).
    pub days_to_wear: f64,
    /// True when inputs are degenerate (zero rate/size).
    pub degenerate: bool,
}

/// Estimate wear for `n` scenarios over the same geometry.
pub fn estimate(input: &WearInput) -> WearEstimate {
    if input.partition_bytes == 0 || input.bytes_per_day == 0 || input.pe_cycles == 0 {
        return WearEstimate {
            flash_bytes_per_day: 0.0,
            cycles_per_day: 0.0,
            days_to_wear: f64::INFINITY,
            degenerate: true,
        };
    }
    let erase = if input.erase_block == 0 {
        4096
    } else {
        input.erase_block
    };
    let flash_per_day = input.bytes_per_day as f64 * input.wa;
    // Worst-case amplification: every erase block rewritten once per "cycle".
    let blocks = input.partition_bytes.div_ceil(erase);
    let cycles_per_day = flash_per_day / (blocks * erase) as f64;
    let days = input.pe_cycles as f64 / cycles_per_day;
    WearEstimate {
        flash_bytes_per_day: flash_per_day,
        cycles_per_day,
        days_to_wear: days,
        degenerate: false,
    }
}

/// Built-in scenarios (docs/05 §13 names them): light / typical / heavy.
pub const SCENARIOS: &[(&str, u64)] = &[
    ("light (logs only)", 64 << 20),        // 64 MiB/day
    ("typical (OS updates)", 2 << 30),      // 2 GiB/day
    ("heavy (continuous write)", 16 << 30), // 16 GiB/day
];

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> WearInput {
        WearInput {
            partition_bytes: 8 << 30, // 8 GiB
            erase_block: 4 << 20,     // 4 MiB erase blocks (eMMC-ish)
            pe_cycles: 3000,
            wa: 4.0,
            bytes_per_day: 0,
        }
    }

    #[test]
    fn zero_writes_is_infinite_life() {
        let e = estimate(&base());
        assert!(e.degenerate);
        assert!(e.days_to_wear.is_infinite());
    }

    #[test]
    fn heavy_writes_wear_faster() {
        let mut light = base();
        light.bytes_per_day = 64 << 20;
        let mut heavy = base();
        heavy.bytes_per_day = 16 << 30;
        let el = estimate(&light);
        let eh = estimate(&heavy);
        assert!(eh.days_to_wear < el.days_to_wear);
        assert!(eh.flash_bytes_per_day > el.flash_bytes_per_day);
    }

    #[test]
    fn wa_scales_wear_linearly() {
        let mut a = base();
        a.bytes_per_day = 1 << 30;
        a.wa = 1.0;
        let mut b = base();
        b.bytes_per_day = 1 << 30;
        b.wa = 8.0;
        let ea = estimate(&a);
        let eb = estimate(&b);
        assert!((eb.days_to_wear - ea.days_to_wear / 8.0).abs() < 1e-6);
    }

    #[test]
    fn hand_computed() {
        // 8 GiB / 4 MiB blocks = 2048 blocks; 1 GiB/day * WA1 →
        // 0.125 full-partition cycles/day → 3000 / 0.125 = 24000 days.
        let mut i = base();
        i.bytes_per_day = 1 << 30;
        i.wa = 1.0;
        let e = estimate(&i);
        assert!((e.cycles_per_day - 0.125).abs() < 1e-9);
        assert!((e.days_to_wear - 24000.0).abs() < 1e-6);
    }
}
