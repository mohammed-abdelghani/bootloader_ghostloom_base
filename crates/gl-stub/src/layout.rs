//! Stub image layout (docs/18 §2): one source of truth shared by the runtime
//! reader (`bin/glb-stub.rs`, via linker symbols) and the host assembler
//! (`bin/assemble-stub.rs`, used by `cargo xtask build-stub`).
//!
//! ```text
//! 0x0000  64 B  Linux arm64 Image header (magic "ARM\x64" @ 0x38) so the
//!               stock bootloader accepts the injected image as a kernel.
//! 0x0040   8 B  kernel target address (patched by the assembler; structural,
//!               CRC-free — pass-through must survive config corruption)
//! 0x0048   8 B  kernel blob size (patched by the assembler; structural)
//! 0x0050  ...   stub code/rodata/data/bss + stack (file-backed)
//! BLOB   64 B   StubConfig block (CRC32C — corrupt config falls back to
//!               defaults and still passes through, PT-5)
//! BLOB+64  ...  embedded original kernel (arm64 Image, PIC)
//! ```
//! `BLOB` = `align_up(stub file size, 8)`, which the runtime computes from the
//! linker symbol `__stub_blob_start` (boards/<board>/stub.ld).
//!
//! The alloc-using assembler is gated to host targets (`not(target_arch =
//! "aarch64")`); the firmware build compiles only the constants and never
//! links an allocator (PT-1: no allocator in the stub).

/// ARM64 Image header magic `"ARM\x64"` little-endian (docs/04 §4.1).
pub const IMAGE_MAGIC: u32 = 0x644D_5241;

/// Offset of the kernel placement target inside the stub image.
pub const TARGET_OFFSET: u64 = 0x40;
/// Offset of the embedded kernel size inside the stub image.
pub const KERNEL_SIZE_OFFSET: u64 = 0x48;
/// Header `image_size` field offset (patched to the total file size).
pub const IMAGE_SIZE_FIELD: u64 = 0x10;

/// Stub config block size (docs/18 §4, baked at inject time).
pub const CONFIG_SIZE: u64 = 64;
/// Config block magic.
pub const CONFIG_MAGIC: &[u8; 8] = b"GLSTCFG1";

/// 2 MiB kernel placement alignment (PT-4, docs/04 §4.1).
pub const PLACEMENT_ALIGN: u64 = 2 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutError {
    /// Stub raw is too small to carry header + target/size slots.
    StubTooSmall,
    /// Stub raw lacks the ARM64 Image magic at 0x38 (docs/18 §2).
    BadMagic,
    /// Empty kernel blob.
    EmptyKernel,
    /// Config block does not fit the fixed 64-byte layout.
    ConfigTooLarge,
    /// Unrecoverable size arithmetic (checked ops failed).
    Overflow,
}

/// The baked boot-key window configuration (docs/18 §4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssembleOptions {
    /// Window duration in milliseconds (0 = held-key check only).
    pub timeout_ms: u32,
    /// Draw the baked message bitmap when a framebuffer exists.
    pub show_message: bool,
    /// Language of the baked message (0 = ar, 1 = en).
    pub language: u8,
    /// Count a key already held at window start.
    pub detect_held: bool,
}

impl Default for AssembleOptions {
    fn default() -> Self {
        Self {
            timeout_ms: 2000, // docs/18 §4 default
            show_message: true,
            language: 0, // ar
            detect_held: false,
        }
    }
}

/// Assemble `glb-stub.bin` (docs/18 §2): `[header][target/size][stub][config][kernel]`.
/// Deterministic: same inputs produce byte-identical output (INV-13, docs/18 §12).
/// Host-side only: the firmware never links an allocator (PT-1).
#[cfg(not(any(target_arch = "aarch64", target_arch = "riscv64")))]
pub fn build_stub_image(
    stub_raw: &[u8],
    kernel_blob: &[u8],
    config: &crate::config::StubConfig,
    target: u64,
    msg: Option<&[u8]>,
) -> Result<std::vec::Vec<u8>, LayoutError> {
    if stub_raw.len() < TARGET_OFFSET as usize + 16 {
        return Err(LayoutError::StubTooSmall);
    }
    if stub_raw[0x38..0x3C] != IMAGE_MAGIC.to_le_bytes() {
        return Err(LayoutError::BadMagic);
    }
    if kernel_blob.is_empty() {
        return Err(LayoutError::EmptyKernel);
    }
    // BLOB = align_up(stub file size, 8) — must match the runtime's
    // __stub_blob_start delta exactly (PT-3: the kernel bytes we copy must be
    // the bytes the bootloader actually loaded).
    let blob = (stub_raw.len() as u64).next_multiple_of(8);
    let msg_len = msg.map_or(0, |m| m.len() as u64);
    let total = blob
        .checked_add(CONFIG_SIZE)
        .and_then(|v| v.checked_add(kernel_blob.len() as u64))
        .and_then(|v| v.checked_add(msg_len))
        .ok_or(LayoutError::Overflow)?;

    let mut out = std::vec![0u8; blob as usize];
    out[..stub_raw.len()].copy_from_slice(stub_raw);

    // Structural placement fields (CRC-free: pass-through must survive a
    // corrupt config block, PT-5 + INV-5).
    write_u64(&mut out, TARGET_OFFSET, target);
    write_u64(&mut out, KERNEL_SIZE_OFFSET, kernel_blob.len() as u64);

    // Header image_size = total file size (arm64 boot protocol, docs/04 §4.1).
    write_u64(&mut out, IMAGE_SIZE_FIELD, total);

    out.resize(blob as usize, 0);
    // config carries the message placement when a bitmap is baked (P0-18):
    // the bitmap lives AFTER the kernel blob so the kernel offset stays
    // structural (target@0x40/size@0x48) regardless of the message.
    let mut cfg = *config;
    if let Some(m) = msg {
        cfg.msg_offset = (blob + CONFIG_SIZE + kernel_blob.len() as u64) as u32;
        cfg.msg_len = m.len() as u32;
    }
    let config_bytes = cfg.encode();
    out.extend_from_slice(&config_bytes);
    out.extend_from_slice(kernel_blob);
    if let Some(m) = msg {
        out.extend_from_slice(m);
    }
    Ok(out)
}

#[cfg(not(any(target_arch = "aarch64", target_arch = "riscv64")))]
fn write_u64(out: &mut [u8], off: u64, v: u64) {
    let off = off as usize;
    out[off..off + 8].copy_from_slice(&v.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::{
        CONFIG_SIZE, IMAGE_MAGIC, IMAGE_SIZE_FIELD, KERNEL_SIZE_OFFSET, TARGET_OFFSET,
        build_stub_image,
    };
    use crate::config::StubConfig;

    /// A minimal fake stub raw: header with magic + target/size slots.
    fn fake_stub_raw() -> std::vec::Vec<u8> {
        let mut v = std::vec![0u8; 0x50];
        v[0x38..0x3C].copy_from_slice(&IMAGE_MAGIC.to_le_bytes());
        v
    }

    #[test]
    fn assembles_deterministically_with_documented_offsets() {
        // spec: 18-install §2 (injected image layout) + §12 (deterministic)
        let cfg = StubConfig::default();
        let a = build_stub_image(&fake_stub_raw(), &[1, 2, 3, 4], &cfg, 0x4800_0000, None);
        let b = build_stub_image(&fake_stub_raw(), &[1, 2, 3, 4], &cfg, 0x4800_0000, None);
        assert_eq!(a, b, "same inputs must produce identical bytes (INV-13)");

        let img = match a {
            Ok(v) => v,
            Err(e) => panic!("assemble failed: {e:?}"),
        };
        // blob starts at align_up(0x50, 8) = 0x50 (already aligned)
        let blob = 0x50u64;
        let total = blob + CONFIG_SIZE + 4;
        assert_eq!(img.len() as u64, total);
        // structural fields patched at their documented offsets
        let rd64 = |off: usize| -> u64 {
            let mut b = [0u8; 8];
            b.copy_from_slice(&img[off..off + 8]);
            u64::from_le_bytes(b)
        };
        assert_eq!(rd64(TARGET_OFFSET as usize), 0x4800_0000);
        assert_eq!(rd64(KERNEL_SIZE_OFFSET as usize), 4);
        assert_eq!(rd64(IMAGE_SIZE_FIELD as usize), total);
        // config sits at blob, kernel follows
        let cfg2 = StubConfig::decode(&img[blob as usize..(blob + CONFIG_SIZE) as usize]);
        assert_eq!(cfg2, cfg, "config must roundtrip through the image");
        assert_eq!(&img[(blob + CONFIG_SIZE) as usize..], &[1, 2, 3, 4]);
    }

    #[test]
    fn rejects_bad_magic_and_empty_kernel() {
        // spec: 18-install §2 (stub starts with a valid Linux Image header)
        let mut bad = fake_stub_raw();
        bad[0x38] = 0;
        assert_eq!(
            build_stub_image(&bad, &[1], &StubConfig::default(), 0x4800_0000, None),
            Err(super::LayoutError::BadMagic)
        );
        assert_eq!(
            build_stub_image(
                &fake_stub_raw(),
                &[],
                &StubConfig::default(),
                0x4800_0000,
                None
            ),
            Err(super::LayoutError::EmptyKernel)
        );
        assert_eq!(
            build_stub_image(&[0u8; 8], &[1], &StubConfig::default(), 0x4800_0000, None),
            Err(super::LayoutError::StubTooSmall)
        );
    }

    #[test]
    fn message_bitmap_lands_after_the_kernel_and_config_carries_it() {
        // spec: 18-install §2 (bitmap after the kernel blob; kernel offset
        // stays structural) + §4 (config msg fields)
        let img = match build_stub_image(
            &fake_stub_raw(),
            &[7, 7, 7, 7],
            &StubConfig::default(),
            0x4800_0000,
            Some(&[0b1100_0000, 0b0000_0011]),
        ) {
            Ok(v) => v,
            Err(e) => panic!("assemble failed: {e:?}"),
        };
        let blob = 0x50u64;
        let kernel_off = blob + 64;
        let msg_off = kernel_off + 4;
        // config block at blob: decode and check msg fields
        let cfg = StubConfig::decode(&img[blob as usize..(blob + 64) as usize]);
        assert_eq!(
            cfg.msg_offset as u64, msg_off,
            "msg_offset must be image-relative"
        );
        assert_eq!(cfg.msg_len, 2);
        assert_eq!(
            &img[msg_off as usize..msg_off as usize + 2],
            &[0b1100_0000, 0b0000_0011]
        );
        // the kernel stays exactly where the structural rule puts it
        assert_eq!(
            &img[kernel_off as usize..kernel_off as usize + 4],
            &[7, 7, 7, 7]
        );
    }

    #[test]
    fn blob_alignment_matches_runtime_rule() {
        // stub raw ending unaligned: the config must start at align_up(len, 8)
        // so the runtime's __stub_blob_start (ALIGN(., 8)) finds it (PT-3).
        let mut raw = fake_stub_raw();
        raw.push(0xAA); // len = 0x51 → blob must start at 0x58
        let img = match build_stub_image(&raw, &[9], &StubConfig::default(), 0x4800_0000, None) {
            Ok(v) => v,
            Err(e) => panic!("assemble failed: {e:?}"),
        };
        let blob = 0x58usize;
        assert_eq!(
            StubConfig::decode(&img[blob..blob + 64]),
            StubConfig::default()
        );
        assert_eq!(img[blob + 64], 9);
    }
}
