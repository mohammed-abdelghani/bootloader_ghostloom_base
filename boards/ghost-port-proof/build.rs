//! ghost-port-proof BSP build script: emits the machine FDT as assembler
//! source (`machine_dtb.s`) for `global_asm!`.
//!
//! QEMU's `raspi4b` machine has **no FDT** (measured: `-machine raspi4b,
//! dumpdtb=` → "This machine doesn't have an FDT"). On real hardware the
//! VideoCore bootloader supplies the DTB; here the BSP provides the minimal
//! machine description the firmware actually consumes — the `/memory` node
//! `gl-runtime::arch::ram_regions` parses for heap sizing (docs/01-architecture.md).
//!
//! Values are MEASURED from `info mtree` on QEMU 10.0.13:
//! RAM is one contiguous region 0x00000000..0x7fffffff (2048 MiG).

use std::env;
use std::fs;
use std::path::Path;

const RAM_BASE: u64 = 0x0;
const RAM_SIZE: u64 = 0x8000_0000; // 2048 MiB — raspi4b -m is fixed

fn be32(v: u32, out: &mut Vec<u8>) {
    out.extend_from_slice(&v.to_be_bytes());
}

fn push_str(strings: &mut Vec<u8>, s: &str) -> u32 {
    let off = strings.len() as u32;
    strings.extend_from_slice(s.as_bytes());
    strings.push(0);
    off
}

fn align4(v: &mut Vec<u8>) {
    while !v.len().is_multiple_of(4) {
        v.push(0);
    }
}

fn main() {
    // ---- structure block ----
    let mut st = Vec::new();
    let mut strings = vec![0u8]; // leading NUL: offset 0 = ""

    let off_addr_cells = push_str(&mut strings, "#address-cells");
    let off_size_cells = push_str(&mut strings, "#size-cells");
    let off_device_type = push_str(&mut strings, "device_type");
    let off_reg = push_str(&mut strings, "reg");
    let off_model = push_str(&mut strings, "model");

    // root node "/"
    be32(1, &mut st); // FDT_BEGIN_NODE
    st.extend_from_slice(b"/\0");
    align4(&mut st);
    // #address-cells = <4>, #size-cells = <2>
    for (nameoff, val) in [(off_addr_cells, 4u32), (off_size_cells, 2u32)] {
        be32(3, &mut st); // FDT_PROP
        be32(4, &mut st);
        be32(nameoff, &mut st);
        be32(val, &mut st);
    }
    // model = "ghost-port-proof" (identification only)
    let model = b"ghost-port-proof\0";
    be32(3, &mut st);
    be32(model.len() as u32, &mut st);
    be32(off_model, &mut st);
    st.extend_from_slice(model);
    align4(&mut st);

    // child node "memory"
    be32(1, &mut st); // FDT_BEGIN_NODE
    st.extend_from_slice(b"memory\0");
    align4(&mut st);
    // device_type = "memory"
    let dt = b"memory\0";
    be32(3, &mut st);
    be32(dt.len() as u32, &mut st);
    be32(off_device_type, &mut st);
    st.extend_from_slice(dt);
    align4(&mut st);
    // reg = <RAM_BASE RAM_SIZE> as two big-endian u64 cells
    be32(3, &mut st);
    be32(16, &mut st);
    be32(off_reg, &mut st);
    st.extend_from_slice(&RAM_BASE.to_be_bytes());
    st.extend_from_slice(&RAM_SIZE.to_be_bytes());
    be32(2, &mut st); // FDT_END_NODE (closes "memory")
    be32(2, &mut st); // FDT_END_NODE (closes root "/")
    be32(9, &mut st); // FDT_END

    // ---- header ----
    let off_mem_rsvmap = 40u32;
    let off_dt_struct = off_mem_rsvmap + 16; // one empty reserve entry
    let off_dt_strings = off_dt_struct + st.len() as u32;
    let totalsize = off_dt_strings + strings.len() as u32;

    let mut fdt = Vec::with_capacity(totalsize as usize);
    fdt.extend_from_slice(&0xd00dfeedu32.to_be_bytes()); // magic
    be32(totalsize, &mut fdt);
    be32(off_dt_struct, &mut fdt);
    be32(off_dt_strings, &mut fdt);
    be32(off_mem_rsvmap, &mut fdt);
    be32(17, &mut fdt); // version
    be32(16, &mut fdt); // last_comp_version
    be32(0, &mut fdt); // boot_cpuid_phys
    be32(strings.len() as u32, &mut fdt);
    be32(st.len() as u32, &mut fdt);
    // empty memory reserve map (terminator only)
    fdt.extend_from_slice(&[0u8; 16]);
    fdt.extend_from_slice(&st);
    fdt.extend_from_slice(&strings);
    assert_eq!(fdt.len() as u32, totalsize);

    // ---- emit assembler ----
    let out_dir = env::var("OUT_DIR").unwrap_or_else(|_| panic!("OUT_DIR unset"));
    let mut s = String::from(
        ".section .machine_dtb,\"a\",%progbits\n\
         .globl __machine_dtb\n\
         .type __machine_dtb,@object\n\
         __machine_dtb:\n",
    );
    for chunk in fdt.chunks(12) {
        s.push_str(".byte ");
        for (i, b) in chunk.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            s.push_str(&format!("0x{b:02x}"));
        }
        s.push('\n');
    }
    s.push_str(&format!(".size __machine_dtb, {}\n", fdt.len()));
    fs::write(Path::new(&out_dir).join("machine_dtb.s"), s)
        .unwrap_or_else(|e| panic!("write machine_dtb.s: {e}"));

    // SD card backing for sd0 (SDHCI @ 0xFE300000): raspi4b requires a
    // power-of-2 card size (measured: vvfat's ~504 MiB is rejected), and
    // QEMU's sd.c treats ≤2 GiB cards as SDSC (CSD v1) — the firmware
    // SDHCI driver decodes CSD v2 only, so the image must exceed
    // SDSC_MAX_CAPACITY to negotiate SDHC/CCS. A sparse 4 GiB raw image
    // in target/ is a valid blank card and costs no real disk.
    // sim-device.yaml references this stable path.
    let manifest =
        env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| panic!("CARGO_MANIFEST_DIR unset"));
    let img = Path::new(&manifest).join("../../target/ghost-port-proof-sd0.img");
    if let Some(parent) = img.parent() {
        fs::create_dir_all(parent).ok();
    }
    if !img.exists() {
        let f = fs::File::create(&img).unwrap_or_else(|e| panic!("create sd0 image: {e}"));
        f.set_len(4 << 30)
            .unwrap_or_else(|e| panic!("size sd0 image: {e}")); // sparse
    }
    println!("cargo:rerun-if-changed=build.rs");
}
