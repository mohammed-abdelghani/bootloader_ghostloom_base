//! gl-bootimg tests: parse/build roundtrip for v0–v4 + vendor_boot, patch
//! determinism (docs/02-components.md), mkbootimg-style id.
//! spec: docs/02-components.md — round-trip on synthetic images per header version

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::vec::Vec;

use gl_bootimg::{
    BOOT_MAGIC, BootImage, InjectionComponents, VendorBoot, build, build_vendor_boot, info, parse,
    parse_vendor_boot, patch, sha1,
};

fn ok<T, E: std::fmt::Debug>(r: Result<T, E>, what: &str) -> T {
    match r {
        Ok(v) => v,
        Err(e) => panic!("{what}: {e:?}"),
    }
}

fn must<T>(o: Option<T>, what: &str) -> T {
    match o {
        Some(v) => v,
        None => panic!("{what}: none"),
    }
}

fn synthetic_legacy(version: u32) -> BootImage {
    BootImage {
        header_version: version,
        page_size: 2048,
        kernel: (0..5000u32).map(|i| (i % 256) as u8).collect(),
        ramdisk: vec![0x42; 3000],
        second: if version == 0 {
            None
        } else {
            Some(vec![0x11; 100])
        },
        recovery_dtbo: if version >= 1 {
            Some(vec![0x22; 200])
        } else {
            None
        },
        dtb: if version >= 2 {
            Some(vec![0x33; 400])
        } else {
            None
        },
        name: String::from("acme"),
        cmdline: String::from("console=ttyAMA0 earlycon"),
        extra_cmdline: String::from("androidboot.x=y"),
        os_version: 0x0007_0300,
        tags_addr: Some(0x4400_8000),
        kernel_addr: Some(0x4008_0000),
        ramdisk_addr: Some(0x4400_0000),
        second_addr: Some(0x40f0_2000),
        recovery_dtbo_offset: if version >= 1 { Some(96) } else { None },
        dtb_addr: if version >= 2 {
            Some(0x4800_0000)
        } else {
            None
        },
        id: [0; 8],
        signature: None,
        vendor_boot: None,
    }
}

fn synthetic_v3(version: u32) -> BootImage {
    BootImage {
        header_version: version,
        page_size: 4096,
        kernel: (0..8000u32).map(|i| (i * 13 % 256) as u8).collect(),
        ramdisk: vec![0x5A; 2000],
        second: None,
        recovery_dtbo: None,
        dtb: None,
        name: String::new(),
        cmdline: String::from("console=ttyAMA0 androidboot.x=y"),
        extra_cmdline: String::new(),
        os_version: 0,
        tags_addr: None,
        kernel_addr: None,
        ramdisk_addr: None,
        second_addr: None,
        recovery_dtbo_offset: None,
        dtb_addr: None,
        id: [0; 8],
        signature: if version == 4 {
            Some(vec![0x99; 64])
        } else {
            None
        },
        vendor_boot: None,
    }
}

fn synthetic_vendor(version: u32) -> VendorBoot {
    VendorBoot {
        header_version: version,
        page_size: 4096,
        kernel_addr: 0x4008_0000,
        ramdisk_addr: 0x4400_0000,
        vendor_ramdisk: vec![0x77; 1500],
        dtb: vec![0x66; 700],
        vendor_cmdline: String::from("androidboot.vendor=acme"),
        vendor_ramdisk_table: if version == 4 {
            Some(vec![0xAA; 80])
        } else {
            None
        },
        bootconfig: if version == 4 {
            Some(vec![0xBB; 40])
        } else {
            None
        },
    }
}

#[test]
fn legacy_roundtrip_is_byte_exact() {
    for version in 0..=2u32 {
        let img = synthetic_legacy(version);
        let blob = ok(build(&img), "build v{version}");
        let parsed = ok(parse(&blob), "parse v{version}");
        assert_eq!(parsed, img, "v{version} roundtrip");
        let rebuilt = ok(build(&parsed), "rebuild v{version}");
        assert_eq!(blob, rebuilt, "v{version} build must be deterministic");
        assert_eq!(&blob[0..8], BOOT_MAGIC);
    }
}

#[test]
fn v3v4_roundtrip_with_vendor_boot() {
    for version in 3..=4u32 {
        let mut img = synthetic_v3(version);
        let vb = synthetic_vendor(version);
        let vb_blob = ok(build_vendor_boot(&vb), "vendor build");
        let vb_parsed_back = {
            let mut probe = BootImage::default();
            ok(parse_vendor_boot(&vb_blob, &mut probe), "vendor parse");
            must(probe.vendor_boot, "vendor attached")
        };
        assert_eq!(vb_parsed_back, vb, "vendor_boot v{version} roundtrip");
        // attach vendor fields to the image, then roundtrip the boot image
        ok(parse_vendor_boot(&vb_blob, &mut img), "attach");
        img.dtb_addr = Some(0x4800_0000);
        let blob = ok(build(&img), "build v{version}");
        let parsed = ok(parse(&blob), "parse v{version}");
        assert_eq!(parsed.header_version, version);
        assert_eq!(parsed.kernel, img.kernel);
        assert_eq!(parsed.cmdline, img.cmdline);
        if version == 4 {
            assert_eq!(parsed.signature, img.signature);
        }
    }
}

#[test]
fn info_reports_sections() {
    let img = synthetic_legacy(2);
    let inf = info(&img);
    assert_eq!(inf.header_version, 2);
    assert!(inf.has_dtb && inf.has_recovery_dtbo && inf.has_second);
    assert_eq!(inf.kernel_size, 5000);
}

#[test]
fn bad_magic_rejected() {
    let mut img = synthetic_legacy(0);
    img.cmdline = String::new();
    let mut blob = ok(build(&img), "build");
    blob[0] = b'X';
    assert!(parse(&blob).is_err());
}

#[test]
fn patch_is_deterministic_and_preserves_the_rest() {
    let stock = synthetic_legacy(2);
    let components = InjectionComponents {
        stub: vec![0x01; 512],
        main: vec![0x02; 1024],
        assets: vec![0x03; 256],
    };
    let patched1 = ok(patch(&stock, &components), "patch");
    let patched2 = ok(patch(&stock, &components), "patch2");
    let b1 = ok(build(&patched1), "build");
    let b2 = ok(build(&patched2), "build");
    assert_eq!(
        b1, b2,
        "same inputs must produce identical bytes (docs/02-components.md)"
    );

    // composition order: stub | main | assets | original kernel
    let expect_len = 512 + 1024 + 256 + stock.kernel.len();
    assert_eq!(patched1.kernel.len(), expect_len);
    assert_eq!(&patched1.kernel[..512], &vec![0x01u8; 512][..]);
    assert_eq!(&patched1.kernel[512..1536], &vec![0x02u8; 1024][..]);
    assert_eq!(&patched1.kernel[1792..], &stock.kernel[..]);

    // untouched fields preserved
    assert_eq!(patched1.ramdisk, stock.ramdisk);
    assert_eq!(patched1.cmdline, stock.cmdline);
    assert_eq!(patched1.dtb, stock.dtb);
    // id recomputed from the new kernel (mkbootimg-style sha1)
    assert_ne!(patched1.id, [0; 8]);
    assert_eq!(patched1.id, gl_bootimg::sha1_id(&patched1));
}

#[test]
fn sha1_vectors() {
    let h = sha1::Sha1::new();
    let d = h.finish();
    assert_eq!(
        d.iter()
            .map(|b| format!("{b:02x}"))
            .collect::<Vec<_>>()
            .join(""),
        "da39a3ee5e6b4b0d3255bfef95601890afd80709"
    );
}
