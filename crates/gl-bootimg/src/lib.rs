//! Android boot image parser/builder.
//!
//! Layouts follow the official AOSP boot-image-header documentation and
//! mkbootimg.py (boot v0–v4, vendor_boot v3–v4). `gl patch` composes the
//! injected image deterministically (docs/02-components.md): same inputs → same
//! bytes, `id[]` recomputed as SHA-1 exactly like mkbootimg.
//!
//! spec: docs/02-components.md (injected image layout) + docs/02-components.md (determinism)
//!
//! This crate is host-first (std); a no_std read path can be added later.

pub mod sha1;

use std::vec::Vec;

pub const BOOT_MAGIC: &[u8; 8] = b"ANDROID!";
pub const VENDOR_BOOT_MAGIC: &[u8; 8] = b"VNDRBOOT";

/// Header sizes (bytes) — from mkbootimg.py constants.
pub const HDR_V0_SIZE: u32 = 1632;
pub const HDR_V1_SIZE: u32 = 1648;
pub const HDR_V2_SIZE: u32 = 1660;
pub const HDR_V3_SIZE: u32 = 2112;
pub const HDR_V4_SIZE: u32 = 2120;
pub const VENDOR_HDR_V3_SIZE: u32 = 2112;
pub const VENDOR_HDR_V4_SIZE: u32 = 2128;

/// Fixed page size for v3+ images.
pub const PAGE_V3: u32 = 4096;

/// Structured view of a parsed boot image.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BootImage {
    pub header_version: u32, // 0..=4
    pub page_size: u32,      // v0–v2 from header; 4096 for v3+
    pub kernel: Vec<u8>,
    pub ramdisk: Vec<u8>,
    pub second: Option<Vec<u8>>,
    /// v1/v2 only (dtbo or acpio payload, kept raw).
    pub recovery_dtbo: Option<Vec<u8>>,
    pub dtb: Option<Vec<u8>>, // v2 in-header; v3+ lives in vendor_boot
    pub name: String,
    pub cmdline: String,
    pub extra_cmdline: String,
    pub os_version: u32,
    pub tags_addr: Option<u32>,
    pub kernel_addr: Option<u32>,
    pub ramdisk_addr: Option<u32>,
    pub second_addr: Option<u32>,
    pub recovery_dtbo_offset: Option<u64>,
    pub dtb_addr: Option<u64>,
    /// SHA-1 words carried in the header (`id`).
    pub id: [u32; 8],
    /// v4 boot signature (raw, appended after sections).
    pub signature: Option<Vec<u8>>,
    /// vendor_boot payload for v3/v4 images.
    pub vendor_boot: Option<VendorBoot>,
}

/// Structured view of a parsed vendor_boot image (v3/v4).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VendorBoot {
    pub header_version: u32,
    pub page_size: u32, // 4096
    pub kernel_addr: u32,
    pub ramdisk_addr: u32,
    pub vendor_ramdisk: Vec<u8>,
    pub dtb: Vec<u8>,
    pub vendor_cmdline: String,
    /// v4 tables (raw payloads).
    pub vendor_ramdisk_table: Option<Vec<u8>>,
    pub bootconfig: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BootImgError {
    TooShort,
    BadMagic,
    UnknownLayout,
    UnsupportedVersion(u32),
    TruncatedSection(&'static str),
    BuildMismatch(&'static str),
}

impl core::fmt::Display for BootImgError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::TooShort => f.write_str("image too short"),
            Self::BadMagic => f.write_str("bad magic (expected ANDROID!)"),
            Self::UnknownLayout => f.write_str("header layout not recognized"),
            Self::UnsupportedVersion(v) => core::write!(f, "unsupported header version {v}"),
            Self::TruncatedSection(name) => core::write!(f, "truncated section: {name}"),
            Self::BuildMismatch(name) => core::write!(f, "build sanity failed: {name}"),
        }
    }
}

type R<T> = Result<T, BootImgError>;

fn rd_u32(b: &[u8], off: usize) -> R<u32> {
    let s = b.get(off..off + 4).ok_or(BootImgError::TooShort)?;
    Ok(u32::from_le_bytes(
        <[u8; 4]>::try_from(s).map_err(|_| BootImgError::TooShort)?,
    ))
}

fn rd_u64(b: &[u8], off: usize) -> R<u64> {
    // little-endian: low word first
    Ok((rd_u32(b, off + 4)? as u64) << 32 | rd_u32(b, off)? as u64)
}

fn rd_str(b: &[u8], off: usize, len: usize) -> R<String> {
    let s = b.get(off..off + len).ok_or(BootImgError::TooShort)?;
    let end = s.iter().position(|&c| c == 0).unwrap_or(len);
    Ok(String::from_utf8_lossy(&s[..end]).into_owned())
}

fn pad_to(len: usize, page: u32) -> usize {
    let page = page as usize;
    len.div_ceil(page) * page
}

/// Take `len` bytes at `off` and return them plus the page-aligned offset after.
fn take_section<'a>(
    b: &'a [u8],
    off: &mut usize,
    len: usize,
    page: u32,
    name: &'static str,
) -> R<&'a [u8]> {
    let s = b
        .get(*off..*off + len)
        .ok_or(BootImgError::TruncatedSection(name))?;
    *off = pad_to(*off + len, page);
    Ok(s)
}

/// Parse a boot image (v0–v4). vendor_boot is not part of `img`; callers pass
/// it via [`parse_vendor_boot`] and attach it to the struct.
pub fn parse(img: &[u8]) -> R<BootImage> {
    if img.len() < 1660 {
        // both v2 max header and minimal v3 must exceed small sizes
        if img.len() < HDR_V3_SIZE as usize && img.len() < HDR_V0_SIZE as usize {
            return Err(BootImgError::TooShort);
        }
    }
    if &img[0..8] != BOOT_MAGIC {
        return Err(BootImgError::BadMagic);
    }
    // Layout detection: v3/v4 carry header_size at offset 20 and
    // header_version at offset 36; legacy (v0–v2) carries header_version at 40.
    let maybe_v = rd_u32(img, 40)?;
    let maybe_v3_header_size = rd_u32(img, 20)?;
    if (maybe_v == 3 || maybe_v == 4)
        && (maybe_v3_header_size == HDR_V3_SIZE || maybe_v3_header_size == HDR_V4_SIZE)
    {
        parse_v3v4(img, maybe_v)
    } else if maybe_v <= 2 && rd_u32(img, 36).is_ok() {
        parse_legacy(img, maybe_v)
    } else {
        Err(BootImgError::UnknownLayout)
    }
}

fn parse_legacy(img: &[u8], header_version: u32) -> R<BootImage> {
    let page_size = rd_u32(img, 36)?;
    if page_size == 0 || !page_size.is_power_of_two() {
        return Err(BootImgError::UnknownLayout);
    }
    let kernel_size = rd_u32(img, 8)? as usize;
    let ramdisk_size = rd_u32(img, 16)? as usize;
    let second_size = rd_u32(img, 24)? as usize;
    let os_version = rd_u32(img, 44)?;
    let mut id = [0u32; 8];
    for (i, w) in id.iter_mut().enumerate() {
        *w = rd_u32(img, 576 + i * 4)?;
    }
    let hdr_words = match header_version {
        0 => HDR_V0_SIZE,
        1 => HDR_V1_SIZE,
        2 => HDR_V2_SIZE,
        v => return Err(BootImgError::UnsupportedVersion(v)),
    };
    let mut off = pad_to(hdr_words as usize, page_size);
    let kernel = take_section(img, &mut off, kernel_size, page_size, "kernel")?.to_vec();
    let ramdisk = take_section(img, &mut off, ramdisk_size, page_size, "ramdisk")?.to_vec();
    let second = if second_size > 0 {
        Some(take_section(img, &mut off, second_size, page_size, "second")?.to_vec())
    } else {
        None
    };
    let mut recovery_dtbo = None;
    let mut recovery_dtbo_offset = None;
    if header_version >= 1 {
        let sz = rd_u32(img, 1632)? as usize;
        recovery_dtbo_offset = Some(rd_u64(img, 1636)?);
        if sz > 0 {
            recovery_dtbo =
                Some(take_section(img, &mut off, sz, page_size, "recovery_dtbo")?.to_vec());
        }
    }
    let mut dtb = None;
    let mut dtb_addr = None;
    if header_version >= 2 {
        let sz = rd_u32(img, 1648)? as usize;
        dtb_addr = Some(rd_u64(img, 1652)?);
        if sz > 0 {
            dtb = Some(take_section(img, &mut off, sz, page_size, "dtb")?.to_vec());
        }
    }
    Ok(BootImage {
        header_version,
        page_size,
        kernel,
        ramdisk,
        second,
        recovery_dtbo,
        dtb,
        name: rd_str(img, 48, 16)?,
        cmdline: rd_str(img, 64, 512)?,
        extra_cmdline: rd_str(img, 608, 1024)?,
        os_version,
        tags_addr: Some(rd_u32(img, 32)?),
        kernel_addr: Some(rd_u32(img, 12)?),
        ramdisk_addr: Some(rd_u32(img, 20)?),
        second_addr: Some(rd_u32(img, 28)?),
        recovery_dtbo_offset,
        dtb_addr,
        id,
        signature: None,
        vendor_boot: None,
    })
}

fn parse_v3v4(img: &[u8], header_version: u32) -> R<BootImage> {
    let kernel_size = rd_u32(img, 8)? as usize;
    let ramdisk_size = rd_u32(img, 12)? as usize;
    let os_version = rd_u32(img, 16)?;
    let id = [0u32; 8];
    let mut off = pad_to(PAGE_V3 as usize, PAGE_V3);
    let kernel = take_section(img, &mut off, kernel_size, PAGE_V3, "kernel")?.to_vec();
    let ramdisk = take_section(img, &mut off, ramdisk_size, PAGE_V3, "ramdisk")?.to_vec();
    let mut signature = None;
    if header_version == 4 {
        // signature_size sits right after the cmdline (struct offset 1580)
        let sig_size = rd_u32(img, 1580)? as usize;
        if sig_size > 0 {
            signature = Some(take_section(img, &mut off, sig_size, PAGE_V3, "signature")?.to_vec());
        }
    }
    Ok(BootImage {
        header_version,
        page_size: PAGE_V3,
        kernel,
        ramdisk,
        second: None,
        recovery_dtbo: None,
        dtb: None,
        name: String::new(),
        cmdline: rd_str(img, 44, 512 + 1024)?,
        extra_cmdline: String::new(),
        os_version,
        tags_addr: None,
        kernel_addr: None,
        ramdisk_addr: None,
        second_addr: None,
        recovery_dtbo_offset: None,
        dtb_addr: None,
        id,
        signature,
        vendor_boot: None,
    })
}

/// Parse a vendor_boot image (v3/v4) and attach it to `image`.
pub fn parse_vendor_boot(vb: &[u8], image: &mut BootImage) -> R<()> {
    if vb.len() < VENDOR_HDR_V3_SIZE as usize {
        return Err(BootImgError::TooShort);
    }
    if &vb[0..8] != VENDOR_BOOT_MAGIC {
        return Err(BootImgError::BadMagic);
    }
    let header_version = rd_u32(vb, 8)?;
    if header_version != 3 && header_version != 4 {
        return Err(BootImgError::UnsupportedVersion(header_version));
    }
    let page_size = rd_u32(vb, 12)?;
    let kernel_addr = rd_u32(vb, 16)?;
    let ramdisk_addr = rd_u32(vb, 20)?;
    let vendor_ramdisk_size = rd_u32(vb, 24)? as usize;
    let dtb_size = rd_u32(vb, 32)? as usize;
    let dtb_addr = rd_u64(vb, 36)?;
    // v4 appends the table/bootconfig offsets before vendor_cmdline
    let cmdline_off = if header_version == 4 {
        60usize
    } else {
        44usize
    };
    let mut off = pad_to(PAGE_V3 as usize, PAGE_V3);
    let vendor_ramdisk =
        take_section(vb, &mut off, vendor_ramdisk_size, PAGE_V3, "vendor_ramdisk")?.to_vec();
    let dtb = take_section(vb, &mut off, dtb_size, PAGE_V3, "dtb")?.to_vec();
    let mut vendor_ramdisk_table = None;
    let mut bootconfig = None;
    if header_version == 4 {
        let t_size = rd_u32(vb, 44)? as usize;
        let t_off = rd_u32(vb, 48)? as usize;
        let b_size = rd_u32(vb, 52)? as usize;
        let b_off = rd_u32(vb, 56)? as usize;
        if t_size > 0 {
            vendor_ramdisk_table = Some(
                vb.get(t_off..t_off + t_size)
                    .ok_or(BootImgError::TruncatedSection("vendor_ramdisk_table"))?
                    .to_vec(),
            );
        }
        if b_size > 0 {
            bootconfig = Some(
                vb.get(b_off..b_off + b_size)
                    .ok_or(BootImgError::TruncatedSection("bootconfig"))?
                    .to_vec(),
            );
        }
    }
    let vendor = VendorBoot {
        header_version,
        page_size,
        kernel_addr,
        ramdisk_addr,
        vendor_ramdisk,
        dtb,
        vendor_cmdline: rd_str(vb, cmdline_off, 2048)?,
        vendor_ramdisk_table,
        bootconfig,
    };
    image.header_version = image.header_version.max(3);
    image.kernel_addr = Some(vendor.kernel_addr);
    image.ramdisk_addr = Some(vendor.ramdisk_addr);
    image.dtb = Some(vendor.dtb.clone());
    image.dtb_addr = Some(dtb_addr);
    image.vendor_boot = Some(vendor);
    Ok(())
}

// ------------------------------------------------------------------ build

fn push_padded(out: &mut Vec<u8>, data: &[u8], page: u32) {
    out.extend_from_slice(data);
    let pad = pad_to(data.len(), page) - data.len();
    out.extend(std::iter::repeat_n(0u8, pad));
}

fn wr_u32(out: &mut [u8], off: usize, v: u32) -> R<()> {
    let slot = out
        .get_mut(off..off + 4)
        .ok_or(BootImgError::BuildMismatch("header"))?;
    slot.copy_from_slice(&v.to_le_bytes());
    Ok(())
}

fn wr_u64(out: &mut [u8], off: usize, v: u64) -> R<()> {
    let slot = out
        .get_mut(off..off + 8)
        .ok_or(BootImgError::BuildMismatch("header"))?;
    slot.copy_from_slice(&v.to_le_bytes());
    Ok(())
}

/// Serialize a boot image (deterministic: same fields → same bytes).
/// Sections are laid out like mkbootimg: header page(s), kernel, ramdisk,
/// second, recovery_dtbo, dtb, then the v4 signature.
pub fn build(img: &BootImage) -> R<Vec<u8>> {
    match img.header_version {
        0..=2 => build_legacy(img),
        3 | 4 => build_v3v4(img),
        v => Err(BootImgError::UnsupportedVersion(v)),
    }
}

fn build_legacy(img: &BootImage) -> R<Vec<u8>> {
    let page = img.page_size;
    if page == 0 || !page.is_power_of_two() {
        return Err(BootImgError::BuildMismatch("page_size"));
    }
    let hdr_words = match img.header_version {
        0 => HDR_V0_SIZE,
        1 => HDR_V1_SIZE,
        2 => HDR_V2_SIZE,
        v => return Err(BootImgError::UnsupportedVersion(v)),
    } as usize;
    let mut out = vec![0u8; pad_to(hdr_words, page)];
    out[0..8].copy_from_slice(BOOT_MAGIC);
    wr_u32(&mut out, 8, img.kernel.len() as u32)?;
    wr_u32(
        &mut out,
        12,
        img.kernel_addr
            .ok_or(BootImgError::BuildMismatch("kernel_addr"))?,
    )?;
    wr_u32(&mut out, 16, img.ramdisk.len() as u32)?;
    wr_u32(
        &mut out,
        20,
        img.ramdisk_addr
            .ok_or(BootImgError::BuildMismatch("ramdisk_addr"))?,
    )?;
    let second_len = img.second.as_ref().map(|s| s.len()).unwrap_or(0);
    wr_u32(&mut out, 24, second_len as u32)?;
    wr_u32(
        &mut out,
        28,
        img.second_addr
            .ok_or(BootImgError::BuildMismatch("second_addr"))?,
    )?;
    wr_u32(
        &mut out,
        32,
        img.tags_addr
            .ok_or(BootImgError::BuildMismatch("tags_addr"))?,
    )?;
    wr_u32(&mut out, 36, page)?;
    wr_u32(&mut out, 40, img.header_version)?;
    wr_u32(&mut out, 44, img.os_version)?;
    let name = img.name.as_bytes();
    out.get_mut(48..48 + 16)
        .ok_or(BootImgError::BuildMismatch("name"))?
        .iter_mut()
        .for_each(|b| *b = 0);
    out[48..48 + name.len().min(16)].copy_from_slice(&name[..name.len().min(16)]);
    let cmdline = img.cmdline.as_bytes();
    out[64..64 + cmdline.len().min(512)].copy_from_slice(&cmdline[..cmdline.len().min(512)]);
    for (i, w) in img.id.iter().enumerate() {
        wr_u32(&mut out, 576 + i * 4, *w)?;
    }
    let extra = img.extra_cmdline.as_bytes();
    out[608..608 + extra.len().min(1024)].copy_from_slice(&extra[..extra.len().min(1024)]);
    if img.header_version >= 1 {
        wr_u32(
            &mut out,
            1632,
            img.recovery_dtbo.as_ref().map(|s| s.len()).unwrap_or(0) as u32,
        )?;
        wr_u64(&mut out, 1636, img.recovery_dtbo_offset.unwrap_or(0))?;
        wr_u32(&mut out, 1644, hdr_words as u32)?;
    }
    if img.header_version >= 2 {
        wr_u32(
            &mut out,
            1648,
            img.dtb.as_ref().map(|s| s.len()).unwrap_or(0) as u32,
        )?;
        wr_u64(&mut out, 1652, img.dtb_addr.unwrap_or(0))?;
    }
    push_padded(&mut out, &img.kernel, page);
    push_padded(&mut out, &img.ramdisk, page);
    if let Some(s) = &img.second {
        push_padded(&mut out, s, page);
    }
    if let Some(r) = &img.recovery_dtbo {
        push_padded(&mut out, r, page);
    }
    if let Some(d) = &img.dtb {
        push_padded(&mut out, d, page);
    }
    Ok(out)
}

fn build_v3v4(img: &BootImage) -> R<Vec<u8>> {
    let hdr_words = if img.header_version == 4 {
        HDR_V4_SIZE
    } else {
        HDR_V3_SIZE
    } as usize;
    let mut out = vec![0u8; pad_to(hdr_words, PAGE_V3)];
    out[0..8].copy_from_slice(BOOT_MAGIC);
    wr_u32(&mut out, 8, img.kernel.len() as u32)?;
    wr_u32(&mut out, 12, img.ramdisk.len() as u32)?;
    wr_u32(&mut out, 16, img.os_version)?;
    wr_u32(&mut out, 20, hdr_words as u32)?;
    wr_u32(&mut out, 40, img.header_version)?;
    let cmdline = img.cmdline.as_bytes();
    out[44..44 + cmdline.len().min(512 + 1024)]
        .copy_from_slice(&cmdline[..cmdline.len().min(512 + 1024)]);
    if img.header_version == 4 {
        wr_u32(
            &mut out,
            1580,
            img.signature.as_ref().map(|s| s.len()).unwrap_or(0) as u32,
        )?;
    }
    push_padded(&mut out, &img.kernel, PAGE_V3);
    push_padded(&mut out, &img.ramdisk, PAGE_V3);
    if let Some(sig) = &img.signature {
        push_padded(&mut out, sig, PAGE_V3);
    }
    Ok(out)
}

/// Serialize a vendor_boot image (v3/v4) for images that carry one.
pub fn build_vendor_boot(vb: &VendorBoot) -> R<Vec<u8>> {
    let hdr_words = if vb.header_version == 4 {
        VENDOR_HDR_V4_SIZE
    } else {
        VENDOR_HDR_V3_SIZE
    } as usize;
    let mut out = vec![0u8; pad_to(hdr_words, PAGE_V3)];
    out[0..8].copy_from_slice(VENDOR_BOOT_MAGIC);
    wr_u32(&mut out, 8, vb.header_version)?;
    wr_u32(&mut out, 12, PAGE_V3)?;
    wr_u32(&mut out, 16, vb.kernel_addr)?;
    wr_u32(&mut out, 20, vb.ramdisk_addr)?;
    wr_u32(&mut out, 24, vb.vendor_ramdisk.len() as u32)?;
    wr_u32(&mut out, 28, hdr_words as u32)?;
    wr_u32(&mut out, 32, vb.dtb.len() as u32)?;
    // dtb_addr lives in the boot header (image.dtb_addr) — vendor header stores none
    let cmdline_off = if vb.header_version == 4 {
        60usize
    } else {
        44usize
    };
    let cmdline = vb.vendor_cmdline.as_bytes();
    out[cmdline_off..cmdline_off + cmdline.len().min(2048)]
        .copy_from_slice(&cmdline[..cmdline.len().min(2048)]);
    let mut off = pad_to(PAGE_V3 as usize, PAGE_V3);
    push_padded(&mut out, &vb.vendor_ramdisk, PAGE_V3);
    off += pad_to(vb.vendor_ramdisk.len(), PAGE_V3);
    push_padded(&mut out, &vb.dtb, PAGE_V3);
    off += pad_to(vb.dtb.len(), PAGE_V3);
    if vb.header_version == 4 {
        let t = vb
            .vendor_ramdisk_table
            .as_ref()
            .map(|s| s.len())
            .unwrap_or(0);
        let b = vb.bootconfig.as_ref().map(|s| s.len()).unwrap_or(0);
        wr_u32(&mut out, 44, t as u32)?;
        wr_u32(&mut out, 48, if t > 0 { off as u32 } else { 0 })?;
        off += pad_to(t, PAGE_V3);
        push_padded(
            &mut out,
            vb.vendor_ramdisk_table.as_deref().unwrap_or(&[]),
            PAGE_V3,
        );
        wr_u32(&mut out, 52, b as u32)?;
        wr_u32(&mut out, 56, if b > 0 { off as u32 } else { 0 })?;
        push_padded(&mut out, vb.bootconfig.as_deref().unwrap_or(&[]), PAGE_V3);
    }
    Ok(out)
}

// ------------------------------------------------------------------ info/patch

/// Human- and machine-readable summary for `gl image info`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageInfo {
    pub header_version: u32,
    pub page_size: u32,
    pub kernel_size: usize,
    pub ramdisk_size: usize,
    pub has_second: bool,
    pub has_recovery_dtbo: bool,
    pub has_dtb: bool,
    pub has_vendor_boot: bool,
    pub cmdline: String,
    pub os_version_raw: u32,
}

pub fn info(img: &BootImage) -> ImageInfo {
    ImageInfo {
        header_version: img.header_version,
        page_size: img.page_size,
        kernel_size: img.kernel.len(),
        ramdisk_size: img.ramdisk.len(),
        has_second: img.second.is_some(),
        has_recovery_dtbo: img.recovery_dtbo.is_some(),
        has_dtb: img.dtb.is_some(),
        has_vendor_boot: img.vendor_boot.is_some(),
        cmdline: img.cmdline.clone(),
        os_version_raw: img.os_version,
    }
}

/// The injected-image kernel field composition (docs/02-components.md):
/// `[GLB stub][GLB main][assets][original kernel]` — deterministic.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InjectionComponents {
    /// PIC stub with a Linux Image header (docs/03-building.md).
    pub stub: Vec<u8>,
    /// GLB main payload (activated on key press).
    pub main: Vec<u8>,
    /// Assets bundle (fonts/strings/window message bitmaps).
    pub assets: Vec<u8>,
}

/// Compose the injected image (docs/02-components.md). Everything but the kernel field is
/// preserved; sizes and the SHA-1 `id` are recomputed like mkbootimg.
pub fn patch(stock: &BootImage, components: &InjectionComponents) -> R<BootImage> {
    let mut patched = stock.clone();
    let mut kernel = Vec::with_capacity(
        components.stub.len()
            + components.main.len()
            + components.assets.len()
            + stock.kernel.len(),
    );
    kernel.extend_from_slice(&components.stub);
    kernel.extend_from_slice(&components.main);
    kernel.extend_from_slice(&components.assets);
    kernel.extend_from_slice(&stock.kernel);
    patched.kernel = kernel;
    patched.id = sha1_id(&patched);
    Ok(patched)
}

/// mkbootimg-style `id`: SHA-1 over kernel | ramdisk | second.
pub fn sha1_id(img: &BootImage) -> [u32; 8] {
    let mut h = sha1::Sha1::new();
    h.update(&img.kernel);
    h.update(&img.ramdisk);
    if let Some(s) = &img.second {
        h.update(s);
    }
    let digest = h.finish();
    let mut id = [0u32; 8];
    for i in 0..8 {
        let b0 = digest[i * 2] as u32;
        let b1 = digest[i * 2 + 1] as u32;
        id[i] = (b0 << 8) | b1;
    }
    id
}
