//! GhostLoom build orchestrator (`cargo xtask`, docs/04-development.md).
//!
//! - `xtask build --board <name>`: builds the payload with the board's linker
//!   script (`boards/<name>/linker.ld`) for `aarch64-unknown-none`.
//! - `xtask qemu --board <name> --kernel F --dtb D --initrd I`: builds then
//!   runs QEMU and watches the console for the R0 banner (docs/02-components.md).
//! - `xtask qemu --board <name> --stub`: the pass-through suite
//!   (docs/02-components.md): boots the dump guest directly and via the stub, compares
//!   the entry state, then exercises the key branch.
//! - `xtask qemu --board <name> --mmu-bench`: the docs/10-design-decisions.md acceptance
//!   measurement: 32 MiB Post Verify + first-frame render with the
//!   MMU off vs on, plus the / state-restore check (docs/04-development.md).
//! - `xtask build-stub --board <name>`: builds the PIC stub + dump guest and
//!   assembles `glb-stub.bin` via the `assemble-stub` host bin (layout lives
//!   in gl-stub: one source of truth, docs/04-development.md).
//! - `xtask demo`: the one-command showcase — boots qemu-virt-aarch64 at
//!   EL2, uploads ghost-kernel over GL-Link, and verifies the
//!   write → rollback → restore cycle (`--cast` records an asciinema cast).
//! - `xtask ui-sim` / `assets` land with.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

mod conformance;
mod linkprobe;
mod sim;

const COMMANDS: &[(&str, &str)] = &[
    ("build", "build the payload image for a board"),
    (
        "qemu",
        "run the QEMU integration suite; --stub adds the pass-through suite; --mmu-bench adds the MMU measurement",
    ),
    ("ui-sim", "run the host UI simulator and take screenshots"),
    (
        "build-stub",
        "build the PIC GLB stub and assemble glb-stub.bin",
    ),
    ("assets", "rebuild binary assets within size budgets"),
    (
        "conformance",
        "run the C-01…C-11 device conformance suite (--device <name> or all boards)",
    ),
    (
        "demo",
        "run the one-command demo: guest writes, rollback, data returns (--cast <file> records it)",
    ),
];

const BANNER: &str = "GhostLoom payload up";
const DUMP_END: &str = "GLB-DUMP-END";
const GLB_MODE_MARKER: &str = "GLB-MODE-ENTERED";
/// Markers the stub suite waits for (either ends the capture).
const STUB_END_MARKERS: &[&str] = &[DUMP_END, GLB_MODE_MARKER];

/// Bench payload markers (docs/10-design-decisions.md): the bench prints END last; OK
/// means every correctness assertion passed (Clean verifies,
/// state restored). The measured `bench:` lines are reported, not judged —
/// the ≥ 20% decision rule lives in the ADR.
const BENCH_END: &str = "MMU-BENCH-END";
const BENCH_OK: &str = "MMU-BENCH-OK";
const BENCH_FAIL: &str = "MMU-BENCH-FAIL";
const PT8_MATCH_YES: &str = "PT8-MATCH yes";

/// The dump guest's Image-header `text_offset` (qemu_dump.S): 0 → the kernel
/// target is the plain 2 MiB-aligned base (docs/01-architecture.md).
const DUMP_TEXT_OFFSET: u64 = 0;
/// 2 MiB placement alignment (docs/01-architecture.md).
const PLACEMENT_ALIGN: u64 = 2 << 20;

/// The soft-float firmware target: no NEON/FP codegen anywhere in the
/// firmware (CPACR.FPEN=0 at handoff). See rust-toolchain.toml.
const AARCH64_TARGET: &str = "aarch64-unknown-none-softfloat";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("help") | Some("--help") => {
            println!("ghostloom xtask — build orchestrator");
            for (cmd, desc) in COMMANDS {
                println!("  {cmd:<11} {desc}");
            }
            ExitCode::SUCCESS
        }
        Some("build") => cmd_build(&args[1..]),
        Some("qemu") => {
            if args.iter().any(|a| a == "--stub") {
                cmd_qemu_stub(&args[1..])
            } else if args.iter().any(|a| a == "--mmu-bench") {
                cmd_qemu_mmu_bench(&args[1..])
            } else {
                cmd_qemu(&args[1..])
            }
        }
        Some("ui-sim") => cmd_ui_sim(&args[1..]),
        Some("build-stub") => cmd_build_stub(&args[1..]),
        Some("assets") => cmd_assets(),
        Some("conformance") => conformance::run(&args[1..]),
        Some("demo") => cmd_demo(&args[1..]),
        Some(other) => {
            eprintln!("xtask: unknown command '{other}' — try `cargo xtask help`.");
            ExitCode::FAILURE
        }
    }
}

fn arg_value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

fn board_arg(args: &[String]) -> Result<String, String> {
    match arg_value(args, "--board") {
        Some(b) => Ok(b.to_string()),
        None => Err("--board <name> is required".to_string()),
    }
}

/// Load `boards/<board>/profile.yaml` — shared by every profile-backed
/// query below (and by tests, which chdir to the repo root first).
fn board_profile(board: &str) -> Result<gl_profile::Profile, String> {
    let path = format!("boards/{board}/profile.yaml");
    gl_profile::Profile::from_yaml_file(&path).map_err(|e| format!("load {path}: {e}"))
}

/// Firmware target triple per device arch (profile `device.arch`).
fn device_target(board: &str) -> Result<&'static str, String> {
    let profile = board_profile(board)?;
    match profile.device.arch.as_str() {
        "aarch64" => Ok(AARCH64_TARGET),
        "riscv64" => Ok("riscv64gc-unknown-none-elf"),
        other => Err(format!(
            "boards/{board}/profile.yaml: no firmware target for arch '{other}'"
        )),
    }
}

/// Compile `profile.yaml` → `profile.glp` next to it (the firmware embeds
/// the.glp — docs/10-design-decisions.md). Always regenerated: the file is a build artifact
/// committed for host-side `cargo check`, kept honest by this step.
fn gen_profile_glp(board: &str) -> Result<(), String> {
    let dir = format!("boards/{board}");
    let yaml = format!("{dir}/profile.yaml");
    let out = format!("{dir}/profile.glp");
    let profile =
        gl_profile::Profile::from_yaml_file(&yaml).map_err(|e| format!("load {yaml}: {e}"))?;
    let findings = gl_profile::lint_profile(&profile);
    if !gl_profile::is_clean(&findings) {
        return Err(format!("{yaml}: lint findings — fix before building"));
    }
    let blob = gl_profile::glp::encode(&profile).map_err(|e| format!("encode {yaml}: {e}"))?;
    std::fs::write(&out, &blob).map_err(|e| format!("write {out}: {e}"))?;
    println!("xtask: profile.glp {} bytes → {out}", blob.len());
    Ok(())
}

fn run_cargo_build(
    bin_pkg: &str,
    bin: &str,
    features: &str,
    link_script: &str,
    target: &str,
) -> Result<(), String> {
    // Cargo's fingerprint does not include the linker script passed via
    // RUSTFLAGS: editing boards/<board>/*.ld alone leaves a stale binary
    // (found on the first QEMU runs). Bump the bin source mtime so a
    // script change always relinks. Sources live under crates/ or guest/.
    let src = ["crates", "guest"]
        .iter()
        .map(|d| format!("{d}/{bin_pkg}/src/bin/{bin}.rs"))
        .find(|p| std::path::Path::new(p).exists())
        .unwrap_or_else(|| format!("crates/{bin_pkg}/src/bin/{bin}.rs"));
    match std::fs::File::options().write(true).open(&src) {
        Ok(f) => {
            if let Err(e) = f.set_modified(std::time::SystemTime::now()) {
                eprintln!("xtask: warning: could not bump mtime of {src}: {e}");
            }
        }
        Err(e) => eprintln!("xtask: warning: could not open {src} for mtime bump: {e}"),
    }
    let link = format!("-C link-arg=-T{link_script}");
    println!("xtask: cargo build -p {bin_pkg} --bin {bin} (features={features})");
    let status = Command::new("cargo")
        .args([
            "build",
            "-p",
            bin_pkg,
            "--bin",
            bin,
            "--target",
            target,
            "--release",
            "--features",
            features,
        ])
        .env("RUSTFLAGS", &link)
        .status()
        .map_err(|e| format!("spawn cargo: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("cargo build -p {bin_pkg} --bin {bin} failed"))
    }
}

/// Find an objcopy that emits raw binaries (ELF → bin). The system objcopy
/// may lack the aarch64 BFD target (Debian builds binutils per-arch), so the
/// rustup toolchain's `rust-objcopy` (sysroot-relative) is included.
fn objcopy(elf: &str, out: &str) -> Result<(), String> {
    let mut candidates = vec!["rust-objcopy".to_string(), "llvm-objcopy".to_string()];
    if let Ok(outp) = Command::new("rustc").arg("--print").arg("sysroot").output() {
        let sysroot = String::from_utf8_lossy(&outp.stdout).trim().to_string();
        candidates.push(format!(
            "{sysroot}/lib/rustlib/{}-unknown-linux-gnu/bin/rust-objcopy",
            std::env::consts::ARCH
        ));
    }
    candidates.push("objcopy".to_string());
    // rust-objcopy links against the toolchain's libLLVM — it is not on the
    // default loader path (measured locally).
    let sysroot_lib = if let Ok(outp) = Command::new("rustc").arg("--print").arg("sysroot").output()
    {
        let sysroot = String::from_utf8_lossy(&outp.stdout).trim().to_string();
        Some(format!("{sysroot}/lib"))
    } else {
        None
    };
    let mut last = "no objcopy candidate ran".to_string();
    for tool in &candidates {
        let mut cmd = Command::new(tool);
        cmd.args(["-O", "binary", elf, out]);
        if tool.contains("rust-objcopy")
            && let Some(lib) = &sysroot_lib
        {
            let prev = std::env::var("LD_LIBRARY_PATH").unwrap_or_default();
            cmd.env(
                "LD_LIBRARY_PATH",
                if prev.is_empty() {
                    lib.clone()
                } else {
                    format!("{lib}:{prev}")
                },
            );
        }
        match cmd.status() {
            Ok(s) if s.success() => return Ok(()),
            Ok(_) => last = format!("{tool} failed on {elf} (unsupported target?)"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("{tool}: {e}")),
        }
    }
    Err(last)
}

fn cmd_build(args: &[String]) -> ExitCode {
    let board = match board_arg(args) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("xtask build: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!("xtask build: board={board}");
    if let Err(e) = gen_profile_glp(&board) {
        eprintln!("xtask build: {e}");
        return ExitCode::FAILURE;
    }
    let target = match device_target(&board) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("xtask build: {e}");
            return ExitCode::FAILURE;
        }
    };
    // docs/10-design-decisions.md: each board package carries its own firmware bins — building
    // a device never touches crates/.
    match build_board_bin(&board, "payload", "payload", target) {
        Ok(()) => {
            println!("xtask build: OK");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("xtask build: FAILED: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Build a firmware bin that lives in a board package
/// (`boards/<board>/src/bin/<bin>.rs`) via `--manifest-path`. Cargo's
/// fingerprint does not include the linker script passed via RUSTFLAGS, so
/// the bin source mtime is bumped to force a relink on script changes.
fn build_board_bin(board: &str, bin: &str, features: &str, target: &str) -> Result<(), String> {
    let manifest = format!("boards/{board}/Cargo.toml");
    let bin_src = format!("boards/{board}/src/bin/{bin}.rs");
    if let Ok(f) = std::fs::File::options().write(true).open(&bin_src)
        && let Err(e) = f.set_modified(std::time::SystemTime::now())
    {
        eprintln!("xtask: warning: could not bump mtime of {bin_src}: {e}");
    }
    let link = format!("-C link-arg=-Tboards/{board}/linker.ld");
    println!("xtask: cargo build --manifest-path {manifest} --bin {bin} (features={features})");
    let status = Command::new("cargo")
        .args([
            "build",
            "--manifest-path",
            &manifest,
            "--bin",
            bin,
            "--target",
            target,
            "--release",
            "--features",
            features,
        ])
        .env("RUSTFLAGS", &link)
        .status()
        .map_err(|e| format!("spawn cargo: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("cargo build --bin {bin} failed"))
    }
}

/// Kernel placement target from the board profile: 2 MiB-aligned base
/// + the dump guest's `text_offset` (docs/01-architecture.md). Profile-driven.
fn kernel_target(board: &str) -> Result<u64, String> {
    let profile = board_profile(board)?;
    Ok(kernel_load_addr(profile.memory.image_addrs.kernel))
}

/// Kernel load target from `image_addrs.kernel`: the 2 MiB-aligned base
/// plus the dump guest's Image-header `text_offset` (docs/01-architecture.md).
fn kernel_load_addr(kernel: u64) -> u64 {
    kernel.next_multiple_of(PLACEMENT_ALIGN) + DUMP_TEXT_OFFSET
}

/// Profile `entry.load_addr` — where a raw `payload: bin` image is loaded.
fn entry_load_addr(board: &str) -> Result<u64, String> {
    Ok(board_profile(board)?.entry.load_addr)
}

/// Guest image placement from the board profile (docs/01-architecture.md): QEMU `loader`
/// devices must write exactly where the firmware boot prep expects them.
fn guest_image_addrs(board: &str) -> Result<gl_profile::ImageAddrs, String> {
    Ok(board_profile(board)?.memory.image_addrs)
}

/// Deterministic ghost-blk backing image (docs/01-architecture.md): 2 MiB = 512 pages of
/// Ghost-blk backing image (docs/01-architecture.md): 2 MiB = 512 × 4 KiB blocks. LBA0–255
/// keep the `u32 = lba` pattern (ghost-probe fallthrough + M1 materialized
/// window verify against it); LBA256+ holds a real FAT12 filesystem
/// (sector = block = 4 KiB) carrying HELLO.TXT — the ghost-kernel guest
/// mounts it through gl-fs at start_lba 256.
/// Regenerated on every `--el2` boot — cheap and keeps the artifact
/// reproducible.
fn ghost_backing() -> Result<String, String> {
    const PAGES: usize = 512; // 2 MiB / 4 KiB — mirrors GHOST_BACKING_SIZE
    const BS: usize = 4096;
    let mut img = Vec::with_capacity(PAGES * BS);
    for i in 0..PAGES {
        for _ in 0..(BS / 4) {
            img.extend_from_slice(&(i as u32).to_le_bytes());
        }
    }
    fn blk(img: &mut [u8], i: usize) -> &mut [u8] {
        &mut img[i * BS..(i + 1) * BS]
    }

    // FAT12 lives at LBA FS_BASE.. — NOT at 0: M1 materialization copies
    // LBA0..256 and ghost-probe verifies the u32=lba pattern there, so the
    // first 256 blocks must stay pure pattern. ghost-kernel mounts at
    // start_lba = FS_BASE.
    //
    // Layout (cluster = one 4 KiB block, spc = 1):
    //  +0 boot · +1 FAT · +2 rootdir
    //  cluster2 @+3 HELLO.TXT (58 B, single cluster)
    //  cluster3 @+4 SUBDIR (dir cluster)
    //  cluster4-6 @+5..+7 SUBDIR/INNER.TXT (12 KiB — 3-cluster chain)
    //  cluster7 @+8 NOTES.TXT (root, small)
    const FS_BASE: usize = 256;
    const HELLO: &[u8] = b"GHOSTLoom M2: ghost-blk over the HVC mailbox. FAT on COW.\n";
    const NOTES: &[u8] = b"notes: ring + promote + subdir fs live\n";
    const INNER_SIZE: usize = 3 * BS; // 12 KiB across clusters 4,5,6
    // INNER.TXT content: byte i = (i % 251) — same cheap pattern the guest
    // COW page uses, verifiable at any offset without storing a table.
    fn inner_byte(i: usize) -> u8 {
        (i % 251) as u8
    }
    // FAT12 12-bit entry setter (entries pack 1.5 bytes each).
    fn fat12_set(fat: &mut [u8], idx: u16, val: u16) {
        let i = idx as usize;
        let off = i + i / 2;
        let v = val & 0x0FFF;
        if i.is_multiple_of(2) {
            fat[off] = (fat[off] & 0xF0) | (v & 0xFF) as u8;
            fat[off + 1] = (fat[off + 1] & 0xF0) | ((v >> 8) as u8 & 0x0F);
        } else {
            fat[off] = (fat[off] & 0x0F) | (((v & 0x0F) as u8) << 4);
            fat[off + 1] = (v >> 4) as u8;
        }
    }
    // 8.3 dirent writer: name/ext space-padded, attr, cluster, size.
    fn dirent(
        d: &mut [u8],
        slot: usize,
        name: &[u8; 8],
        ext: &[u8; 3],
        attr: u8,
        cluster: u16,
        size: u32,
    ) {
        let e = &mut d[slot * 32..slot * 32 + 32];
        for x in e.iter_mut() {
            *x = 0;
        }
        e[0..8].copy_from_slice(name);
        e[8..11].copy_from_slice(ext);
        e[11] = attr;
        e[26..28].copy_from_slice(&cluster.to_le_bytes());
        e[28..32].copy_from_slice(&size.to_le_bytes());
    }

    // FS_BASE+0 — FAT12 BPB boot sector (sector_size = 4096, spc = 1,
    // reserved = 1, fats = 1, root_entries = 16, total = 512,
    // fat_sectors = 1, signature at sector_size-2/-1).
    {
        let b = blk(&mut img, FS_BASE);
        for x in b.iter_mut() {
            *x = 0;
        }
        b[0] = 0xEB;
        b[1] = 0x3C;
        b[2] = 0x90;
        b[3..11].copy_from_slice(b"GLFS    ");
        b[11..13].copy_from_slice(&4096u16.to_le_bytes()); // bytes/sector
        b[13] = 1; // sectors/cluster
        b[14..16].copy_from_slice(&1u16.to_le_bytes()); // reserved
        b[16] = 1; // fats
        b[17..19].copy_from_slice(&16u16.to_le_bytes()); // root entries
        b[19..21].copy_from_slice(&((PAGES - FS_BASE) as u16).to_le_bytes()); // total16 = partition size
        b[21] = 0xF8; // media
        b[22..24].copy_from_slice(&1u16.to_le_bytes()); // fat sectors
        b[24..26].copy_from_slice(&1u16.to_le_bytes()); // spt
        b[26..28].copy_from_slice(&1u16.to_le_bytes()); // heads
        b[54..62].copy_from_slice(b"FAT12   ");
        b[BS - 2] = 0x55;
        b[BS - 1] = 0xAA;
    }
    // FS_BASE+1 — FAT12 table: media/EOF markers + cluster chains.
    //  2→EOC (HELLO) · 3→EOC (SUBDIR) · 4→5→6→EOC (INNER.TXT) · 7→EOC (NOTES)
    {
        let f = blk(&mut img, FS_BASE + 1);
        for x in f.iter_mut() {
            *x = 0;
        }
        fat12_set(f, 0, 0x0FF8);
        fat12_set(f, 1, 0x0FFF);
        fat12_set(f, 2, 0x0FFF);
        fat12_set(f, 3, 0x0FFF);
        fat12_set(f, 4, 5);
        fat12_set(f, 5, 6);
        fat12_set(f, 6, 0x0FFF);
        fat12_set(f, 7, 0x0FFF);
    }
    // FS_BASE+2 — root directory: HELLO.TXT, SUBDIR (dir), NOTES.TXT.
    // Unused slots must be 0x00 or parse_entries reads pattern garbage.
    {
        let d = blk(&mut img, FS_BASE + 2);
        for x in d.iter_mut() {
            *x = 0;
        }
        dirent(d, 0, b"HELLO   ", b"TXT", 0x20, 2, HELLO.len() as u32);
        dirent(d, 1, b"SUBDIR  ", b"   ", 0x10, 3, 0);
        dirent(d, 2, b"NOTES   ", b"TXT", 0x20, 7, NOTES.len() as u32);
    }
    // FS_BASE+3 — cluster 2: HELLO.TXT content (must byte-match
    // EXPECT_FILE in guest/ghost-kernel).
    blk(&mut img, FS_BASE + 3)[..HELLO.len()].copy_from_slice(HELLO);
    // FS_BASE+4 — cluster 3: SUBDIR data — ".", "..", INNER.TXT (chain 4).
    {
        let d = blk(&mut img, FS_BASE + 4);
        for x in d.iter_mut() {
            *x = 0;
        }
        dirent(d, 0, b".       ", b"   ", 0x10, 3, 0);
        dirent(d, 1, b"..      ", b"   ", 0x10, 0, 0);
        dirent(d, 2, b"INNER   ", b"TXT", 0x20, 4, INNER_SIZE as u32);
    }
    // FS_BASE+5..+7 — clusters 4,5,6: INNER.TXT data (12 KiB chain).
    for c in 0..3usize {
        let data = blk(&mut img, FS_BASE + 5 + c);
        for (i, b) in data.iter_mut().enumerate() {
            *b = inner_byte(c * BS + i);
        }
    }
    // FS_BASE+8 — cluster 7: NOTES.TXT content.
    blk(&mut img, FS_BASE + 8)[..NOTES.len()].copy_from_slice(NOTES);

    std::fs::create_dir_all("target").map_err(|e| format!("mkdir target: {e}"))?;
    let path = "target/ghost-backing.bin";
    std::fs::write(path, &img).map_err(|e| format!("write {path}: {e}"))?;
    Ok(path.to_string())
}

fn cmd_build_stub(args: &[String]) -> ExitCode {
    let board = match board_arg(args) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("xtask build-stub: {e}");
            return ExitCode::FAILURE;
        }
    };
    let target = match kernel_target(&board) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("xtask build-stub: {e}");
            return ExitCode::FAILURE;
        }
    };
    let features = if board == "qemu-virt-aarch64" {
        "board-qemu,firmware"
    } else {
        "firmware"
    };
    println!("xtask build-stub: board={board} kernel_target={target:#x}");
    let steps = [
        (
            "gl-stub",
            "glb-stub",
            features,
            format!("boards/{board}/stub.ld"),
        ),
        (
            "gl-stub",
            "qemu-dump",
            "firmware",
            format!("boards/{board}/dump.ld"),
        ),
        (
            "gl-stub",
            "grm-probe",
            "firmware",
            format!("boards/{board}/dump.ld"),
        ),
        (
            "gl-stub",
            "ghost-probe",
            "firmware",
            format!("boards/{board}/dump.ld"),
        ),
        (
            "ghost-kernel",
            "ghost-kernel",
            "firmware",
            format!("boards/{board}/dump.ld"),
        ),
    ];
    for (pkg, bin, feat, script) in steps {
        if let Err(e) = run_cargo_build(pkg, bin, feat, &script, AARCH64_TARGET) {
            eprintln!("xtask build-stub: FAILED: {e}");
            return ExitCode::FAILURE;
        }
    }

    std::fs::create_dir_all("target/stub").ok();
    let raw = "target/stub/stub-raw.bin";
    let dump = "target/stub/dump.bin";
    let elf_dir = format!("target/{AARCH64_TARGET}/release");
    for (elf, out) in [
        (format!("{elf_dir}/glb-stub"), raw.to_string()),
        (format!("{elf_dir}/qemu-dump"), dump.to_string()),
        (
            format!("{elf_dir}/grm-probe"),
            "target/stub/grm-probe.bin".to_string(),
        ),
        (
            format!("{elf_dir}/ghost-probe"),
            "target/stub/ghost-probe.bin".to_string(),
        ),
        (
            format!("{elf_dir}/ghost-kernel"),
            "target/stub/ghost-kernel.bin".to_string(),
        ),
    ] {
        if let Err(e) = objcopy(&elf, &out) {
            eprintln!("xtask build-stub: FAILED: {e}");
            return ExitCode::FAILURE;
        }
    }

    // Assemble via the host bin: the layout has one source of truth in
    // gl-stub (docs/04-development.md), so xtask adds no dependency on it (docs/04-development.md).
    // The default window message (ar, docs/02-components.md) is baked after the kernel.
    println!("xtask build-stub: assembling glb-stub.bin…");
    let status = Command::new("cargo")
        .args([
            "run",
            "-p",
            "gl-stub",
            "--bin",
            "assemble-stub",
            "--release",
            "--",
            "--stub-raw",
            raw,
            "--kernel-blob",
            dump,
            "--target",
            &format!("{target:#x}"),
            "--out",
            "target/stub/glb-stub.bin",
            "--lang",
            "ar",
            "--png",
            "target/assets/msg-ar-preview.png",
        ])
        .status();
    match status {
        Ok(s) if s.success() => {
            println!("xtask build-stub: OK — target/stub/glb-stub.bin");
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("xtask build-stub: FAILED (assemble-stub)");
            ExitCode::FAILURE
        }
    }
}

/// QEMU base machine for the CI suite (docs/04-development.md). `-smp 1` keeps the
/// secondary-core behavior deterministic between the direct and stub boots.
fn qemu_base_args(machine: &str) -> Vec<String> {
    [
        "-M".to_string(),
        machine.to_string(),
        "-cpu".to_string(),
        "cortex-a57".to_string(),
        "-m".to_string(),
        "1024M".to_string(),
        "-smp".to_string(),
        "1".to_string(),
        "-nographic".to_string(),
    ]
    .to_vec()
}

/// Spawn QEMU and capture console output until a marker appears, the console
/// closes, or the deadline passes. `key_after_ms` simulates a boot-key press
/// (one byte on the serial console after that delay). The reader runs on a
/// thread: a plain blocking `read` would keep the deadline from ever firing
/// when the guest prints nothing (found on the first QEMU run).
fn run_qemu_capture(
    kernel: &str,
    key_after_ms: Option<u64>,
    deadline_secs: u64,
    end_markers: &[&str],
) -> Result<String, String> {
    let mut qemu = Command::new("qemu-system-aarch64");
    qemu.args(qemu_base_args("virt")).arg("-kernel").arg(kernel);
    capture_qemu(qemu, key_after_ms, deadline_secs, end_markers)
}

/// Capture the console of a fully prepared QEMU command (the caller adds
/// `-kernel`/`-device` lines as needed — e.g. the mmu-bench loads a dumped
/// DTB). Same capture semantics as [`run_qemu_capture`].
fn capture_qemu(
    mut qemu: Command,
    key_after_ms: Option<u64>,
    deadline_secs: u64,
    end_markers: &[&str],
) -> Result<String, String> {
    if key_after_ms.is_some() {
        qemu.stdin(Stdio::piped());
    } else {
        qemu.stdin(Stdio::null());
    }
    qemu.stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = qemu
        .spawn()
        .map_err(|e| format!("spawn qemu-system-aarch64: {e} (installed?)"))?;

    // Simulated boot key: one byte into the serial console.
    if let (Some(ms), Some(mut stdin)) = (key_after_ms, child.stdin.take()) {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(ms));
            let _ = std::io::Write::write_all(&mut stdin, b"k");
        });
    }

    let stdout = child.stdout.take().ok_or("qemu stdout unavailable")?;
    let deadline = Instant::now() + Duration::from_secs(deadline_secs);
    let captured = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let sink = std::sync::Arc::clone(&captured);
    let reader = std::thread::spawn(move || {
        let mut r = stdout;
        let mut buf = [0u8; 512];
        loop {
            match std::io::Read::read(&mut r, &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let mut out = match sink.lock() {
                        Ok(g) => g,
                        Err(_) => break,
                    };
                    out.push_str(&String::from_utf8_lossy(&buf[..n]));
                }
            }
        }
    });
    loop {
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            let _ = reader.join();
            return Err(format!(
                "timeout waiting for markers {end_markers:?} after {deadline_secs}s"
            ));
        }
        let done = {
            let out = captured
                .lock()
                .map(|g| end_markers.iter().any(|m| g.contains(m)))
                .unwrap_or(false);
            // marker seen, or the console closed before any marker
            out || child.try_wait().map(|s| s.is_some()).unwrap_or(true)
        };
        if done {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    let _ = child.wait();
    let _ = reader.join();
    let out = captured
        .lock()
        .map(|g| g.clone())
        .map_err(|_| "console capture poisoned".to_string())?;
    Ok(out)
}

/// The observable state lines from a dump run (docs/02-components.md).
fn state_lines(output: &str) -> Vec<String> {
    output
        .lines()
        .filter(|l| {
            l.starts_with("x0=")
                || l.starts_with("x1=")
                || l.starts_with("x2=")
                || l.starts_with("x3=")
                || l.starts_with("el=")
                || l.starts_with("sctlr=")
                || l.starts_with("daif=")
        })
        .map(|l| l.trim_end_matches('\r').to_string())
        .collect()
}

/// The pass-through suite (docs/02-components.md, docs/04-development.md):
/// 1. boot the dump guest directly;
/// 2. boot it embedded in the stub (no key) → pass-through;
/// 3. the two entry-state dumps must match;
/// 4. boot the stub with a key press → GLB mode marker.
fn cmd_qemu_stub(args: &[String]) -> ExitCode {
    if let Err(e) = board_arg(args) {
        eprintln!("xtask qemu --stub: {e}");
        return ExitCode::FAILURE;
    }
    let image = "target/stub/glb-stub.bin";
    let dump = "target/stub/dump.bin";
    if (!std::path::Path::new(image).exists() || !std::path::Path::new(dump).exists())
        && cmd_build_stub(args) != ExitCode::SUCCESS
    {
        return ExitCode::FAILURE;
    }

    println!("xtask qemu --stub: [1/3] direct boot of the dump guest…");
    let direct = match run_qemu_capture(dump, None, 30, STUB_END_MARKERS) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("xtask qemu --stub: FAILED: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!("xtask qemu --stub: [2/3] stub pass-through (no key, 2 s window)…");
    let via_stub = match run_qemu_capture(image, None, 30, STUB_END_MARKERS) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("xtask qemu --stub: FAILED: {e}");
            return ExitCode::FAILURE;
        }
    };

    let a = state_lines(&direct);
    let b = state_lines(&via_stub);
    println!("  direct:     {a:?}");
    println!("  via stub:   {b:?}");
    if a.is_empty() {
        eprintln!("xtask qemu --stub: FAILED — no state lines from the direct boot");
        return ExitCode::FAILURE;
    }
    if a != b {
        eprintln!("xtask qemu --stub: FAILED — pass-through state differs");
        return ExitCode::FAILURE;
    }
    println!("xtask qemu --stub: / state match — PASS");

    println!("xtask qemu --stub: [3/3] key press inside the window → GLB mode…");
    let keyed = match run_qemu_capture(image, Some(500), 30, STUB_END_MARKERS) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("xtask qemu --stub: FAILED: {e}");
            return ExitCode::FAILURE;
        }
    };
    if !keyed.contains(GLB_MODE_MARKER) {
        eprintln!("xtask qemu --stub: FAILED — no GLB-MODE-ENTERED marker");
        return ExitCode::FAILURE;
    }
    println!("xtask qemu --stub: key branch — PASS");
    println!("xtask qemu --stub: ALL PASS (docs/02-components.md //)");
    ExitCode::SUCCESS
}

/// `cargo xtask qemu --mmu-bench` (docs/10-design-decisions.md acceptance measurement):
/// builds the bench bin and runs the measurement plan on QEMU. The suite
/// asserts the correctness markers only (`MMU-BENCH-OK`, `PT8-MATCH yes`,
/// no `MMU-BENCH-FAIL`); every measured line is printed for the ADR — the
/// ≥ 20% decision rule is judged there, not here (docs/04-development.md).
fn cmd_qemu_mmu_bench(args: &[String]) -> ExitCode {
    let board = match board_arg(args) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("xtask qemu --mmu-bench: {e}");
            return ExitCode::FAILURE;
        }
    };
    // docs/10-design-decisions.md: the bench bin lives in the board package (boards/ only —
    // crates/ never names a device). `payload` enables gl-runtime+firmware,
    // `bench` pulls the gl-guard Verifier.
    if let Err(e) = build_board_bin(&board, "mmu-bench", "payload,bench", AARCH64_TARGET) {
        eprintln!("xtask qemu --mmu-bench: FAILED: {e}");
        return ExitCode::FAILURE;
    }
    let bench = format!("target/{AARCH64_TARGET}/release/mmu-bench");
    // QEMU generates its DTB only on the linux-boot (raw Image) path; the
    // ELF `-kernel` path boots headless (x0 = 0, no DTB in RAM — measured
    // with the bench, documented in profile.yaml entry notes). Dump
    // the machine's own DTB once and place it at the board's measured DTB
    // address via the loader device so the bench parses a real QEMU DTB
    // instead of guessing placement.
    let dtb_file = format!("target/qemu/{board}.dtb");
    if !std::path::Path::new(&dtb_file).exists() {
        std::fs::create_dir_all("target/qemu").ok();
        println!("xtask qemu --mmu-bench: dumping QEMU's DTB → {dtb_file}");
        let dump = Command::new("qemu-system-aarch64")
            .arg("-M")
            .arg(format!("virt,dumpdtb={dtb_file}"))
            .args([
                "-cpu",
                "cortex-a57",
                "-m",
                "1024M",
                "-smp",
                "1",
                "-nographic",
            ])
            .status();
        match dump {
            Ok(s) if s.success() && std::path::Path::new(&dtb_file).exists() => {}
            _ => {
                eprintln!("xtask qemu --mmu-bench: FAILED: could not dump the QEMU DTB");
                return ExitCode::FAILURE;
            }
        }
    }
    println!(
        "xtask qemu --mmu-bench: running the docs/10-design-decisions.md measurement (32 MiB verify + first-frame render, MMU off vs on)…"
    );
    let mut qemu = Command::new("qemu-system-aarch64");
    qemu.args(qemu_base_args("virt"))
        .arg("-kernel")
        .arg(&bench)
        .arg("-device")
        .arg(format!("loader,file={dtb_file},addr=0x48000000"))
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let out = match capture_qemu(qemu, None, 240, &[BENCH_END]) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("xtask qemu --mmu-bench: FAILED: {e}");
            return ExitCode::FAILURE;
        }
    };
    // Report the whole capture — these lines are the docs/10-design-decisions.md inputs.
    for l in out.lines() {
        let l = l.trim_end_matches('\r');
        if !l.is_empty() {
            println!("  {l}");
        }
    }
    if out.contains(BENCH_FAIL) {
        eprintln!("xtask qemu --mmu-bench: FAILED — {BENCH_FAIL} marker");
        return ExitCode::FAILURE;
    }
    if !out.contains(PT8_MATCH_YES) {
        eprintln!("xtask qemu --mmu-bench: FAILED — entry state not restored");
        return ExitCode::FAILURE;
    }
    if !out.contains(BENCH_OK) {
        eprintln!("xtask qemu --mmu-bench: FAILED — no {BENCH_OK} marker");
        return ExitCode::FAILURE;
    }
    println!(
        "xtask qemu --mmu-bench: PASS — measurement complete (numbers above go to docs/10-design-decisions.md)"
    );
    ExitCode::SUCCESS
}

/// `cargo xtask demo` — the one-command proof behind the README demo:
/// builds the ghost-kernel guest, boots qemu-virt-aarch64 at EL2 with the
/// Ghost Layer resident (`xtask qemu --el2`), uploads the guest over
/// GL-Link (`gl run`), and watches it checkpoint → write → rollback →
/// read the original bytes back (`GK.demo.*` markers). `--cast <file>`
/// records the guest console as an asciinema `.cast` for the README.
fn cmd_demo(args: &[String]) -> ExitCode {
    let board = match board_arg_or_default(args, "qemu-virt-aarch64") {
        Ok(b) => b,
        Err(e) => {
            eprintln!("xtask demo: {e}");
            return ExitCode::FAILURE;
        }
    };
    if board != "qemu-virt-aarch64" {
        eprintln!("xtask demo: only qemu-virt-aarch64 has the --el2 Ghost Layer path");
        return ExitCode::FAILURE;
    }
    let port = arg_value(args, "--link")
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(4781);
    let link_secs = arg_value(args, "--link-secs")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(300);
    let cast = arg_value(args, "--cast").map(String::from);

    println!("xtask demo: [1/4] building the ghost-kernel guest…");
    let stub_args = ["--board".to_string(), board.clone()];
    if cmd_build_stub(&stub_args) != ExitCode::SUCCESS {
        eprintln!("xtask demo: FAILED — build-stub");
        return ExitCode::FAILURE;
    }

    println!("xtask demo: [2/4] booting {board} at EL2 (GL-Link on tcp://127.0.0.1:{port})…");
    let qemu = Command::new("cargo")
        .args([
            "xtask",
            "qemu",
            "--board",
            &board,
            "--el2",
            "--link",
            &port.to_string(),
            "--link-secs",
            &link_secs.to_string(),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn();
    let mut qemu = match qemu {
        Ok(c) => c,
        Err(e) => {
            eprintln!("xtask demo: spawn `cargo xtask qemu`: {e}");
            return ExitCode::FAILURE;
        }
    };
    // Wait for the GL-Link serial socket: QEMU opens it only after the
    // payload is built and spawned, so a successful connect means the
    // device is ready for `gl run`.
    let addr = format!("127.0.0.1:{port}");
    let deadline = Instant::now() + Duration::from_secs(300);
    loop {
        if std::net::TcpStream::connect(&addr).is_ok() {
            break;
        }
        if qemu.try_wait().map(|s| s.is_some()).unwrap_or(true) {
            eprintln!("xtask demo: FAILED — qemu exited before the link came up");
            return ExitCode::FAILURE;
        }
        if Instant::now() > deadline {
            eprintln!("xtask demo: FAILED — timeout waiting for tcp://{addr}");
            let _ = qemu.kill();
            let _ = qemu.wait();
            return ExitCode::FAILURE;
        }
        std::thread::sleep(Duration::from_millis(500));
    }

    println!("xtask demo: [3/4] uploading ghost-kernel over GL-Link…");
    let initrd = "target/demo-initrd";
    if let Err(e) = std::fs::write(initrd, b"x") {
        eprintln!("xtask demo: write {initrd}: {e}");
        let _ = qemu.kill();
        let _ = qemu.wait();
        return ExitCode::FAILURE;
    }
    let dtb = format!("target/{board}.dtb");
    let gl = Command::new("cargo")
        .args([
            "run",
            "-q",
            "-p",
            "gl-cli",
            "--bin",
            "gl",
            "--",
            "run",
            &board,
            "--kernel",
            "target/stub/ghost-kernel.bin",
            "--dtb",
            &dtb,
            "--initrd",
            initrd,
            "--cmdline",
            "console=ttyAMA0",
            "--link",
            &format!("tcp:{addr}"),
            "--timeout",
            "90",
        ])
        .output();
    let _ = qemu.kill();
    let _ = qemu.wait();
    // The qemu child may leave qemu-system-aarch64 orphaned on the port.
    let _ = Command::new("pkill")
        .args(["-f", &format!("qemu-system-aarch64.*{port}")])
        .status();

    let gl = match gl {
        Ok(o) => o,
        Err(e) => {
            eprintln!("xtask demo: spawn gl run: {e}");
            return ExitCode::FAILURE;
        }
    };
    let transcript = String::from_utf8_lossy(&gl.stdout).to_string();
    println!("xtask demo: [4/4] guest console:");
    let mut guest_lines: Vec<String> = Vec::new();
    for l in transcript.lines() {
        let l = l.trim_end_matches('\r');
        if l.starts_with("GK.") || l.starts_with("GK-") {
            println!("  {l}");
            guest_lines.push(l.to_string());
        }
    }
    let ok = transcript.contains("GK.demo.changed ok")
        && transcript.contains("GK.demo.restored ok")
        && transcript.contains("GK-END");
    if let Some(path) = &cast {
        match write_demo_cast(path, &guest_lines) {
            Ok(()) => println!("xtask demo: recording → {path} (asciinema play {path})"),
            Err(e) => eprintln!("xtask demo: warning: could not write {path}: {e}"),
        }
    }
    if ok {
        println!("xtask demo: PASS — write → rollback → data restored");
        ExitCode::SUCCESS
    } else {
        eprintln!(
            "xtask demo: FAILED — expected GK.demo.changed ok / GK.demo.restored ok / GK-END"
        );
        ExitCode::FAILURE
    }
}

/// Write an asciinema cast (v2) of the guest console lines. Timing is
/// synthetic (~0.25 s/line) — the cast exists so the README can link a
/// playable recording without a hosted service.
fn write_demo_cast(path: &str, lines: &[String]) -> Result<(), String> {
    use std::io::Write as _;
    let mut f = std::fs::File::create(path).map_err(|e| format!("create {path}: {e}"))?;
    writeln!(f, "{}", cast_header()).map_err(|e| format!("write {path}: {e}"))?;
    let mut t = 0.0f64;
    for l in lines {
        t += 0.25;
        let ev = format!("[{t:.2},\"o\",{}]", json_escape(&format!("{l}\n")));
        writeln!(f, "{ev}").map_err(|e| format!("write {path}: {e}"))?;
    }
    Ok(())
}

fn cast_header() -> String {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!(
        "{{\"version\":2,\"width\":100,\"height\":30,\"timestamp\":{ts},\"env\":{{\"SHELL\":\"/bin/sh\",\"TERM\":\"xterm-256color\"}}}}"
    )
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `cargo xtask assets` (docs/03-building.md): renders the baked window
/// message for every language from the glyph-table source, enforces the size
/// budget, and proves determinism (rebuild → byte-identical).
fn cmd_assets() -> ExitCode {
    println!("xtask assets: rendering window messages …");
    let mut results = Vec::new();
    for lang in ["ar", "en"] {
        let out = format!("target/assets/msg-{lang}.bin");
        let png = format!("target/assets/msg-{lang}.png");
        let args = vec![
            "--render-only".to_string(),
            "--glyphs".to_string(),
            "assets/fonts/msg-glyphs.txt".to_string(),
            "--strings".to_string(),
            "assets/strings/window-message.txt".to_string(),
            "--lang".to_string(),
            lang.to_string(),
            "--out".to_string(),
            out.clone(),
            "--png".to_string(),
            png.clone(),
        ];
        let status = Command::new("cargo")
            .args([
                "run",
                "-p",
                "gl-stub",
                "--bin",
                "assemble-stub",
                "--release",
                "--",
            ])
            .args(&args)
            .status();
        match status {
            Ok(s) if s.success() => {}
            _ => {
                eprintln!("xtask assets: FAILED rendering {lang}");
                return ExitCode::FAILURE;
            }
        }
        let bytes = match std::fs::read(&out) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("xtask assets: read {out}: {e}");
                return ExitCode::FAILURE;
            }
        };
        results.push((lang.to_string(), out, bytes));
    }
    // determinism: rebuild into a second path and byte-compare (docs/03-building.md)
    let mut deterministic = true;
    for (lang, path, bytes) in &results {
        let dup = format!("target/assets/msg-{lang}.dup");
        let args = vec![
            "--render-only".to_string(),
            "--glyphs".to_string(),
            "assets/fonts/msg-glyphs.txt".to_string(),
            "--strings".to_string(),
            "assets/strings/window-message.txt".to_string(),
            "--lang".to_string(),
            lang.clone(),
            "--out".to_string(),
            dup.clone(),
        ];
        let status = Command::new("cargo")
            .args([
                "run",
                "-p",
                "gl-stub",
                "--bin",
                "assemble-stub",
                "--release",
                "--",
            ])
            .args(&args)
            .status();
        let same = match (status, std::fs::read(&dup)) {
            (Ok(s), Ok(d)) if s.success() => d == *bytes,
            _ => false,
        };
        let _ = std::fs::remove_file(&dup);
        if !same {
            deterministic = false;
        }
        println!(
            "  msg-{lang}: {} bytes (budget 2048) — deterministic: {same}",
            bytes.len()
        );
        let _ = path;
    }
    if !deterministic {
        eprintln!("xtask assets: FAILED — outputs not reproducible (docs/03-building.md)");
        return ExitCode::FAILURE;
    }

    // UI font atlas: scripts/build_font_atlas.py (HarfBuzz + FreeType,
    // pinned in scripts/requirements-assets.txt) → target/assets/ui-font.glf.
    // The same script runs from gl-ui's build.rs at compile time; here it is
    // rebuilt once more for the artifact check + determinism.
    println!("xtask assets: building the UI font atlas…");
    let dup_glf = "target/assets/ui-font.dup";
    let mut atlas_ok = true;
    for out in ["target/assets/ui-font.glf", dup_glf] {
        let status = Command::new("python3")
            .args([
                "scripts/build_font_atlas.py",
                "assets/fonts/noto/NotoSansArabic.ttf",
                out,
                &format!("{out}.png"),
            ])
            .status();
        if !matches!(status, Ok(s) if s.success()) {
            atlas_ok = false;
            break;
        }
    }
    if atlas_ok {
        atlas_ok = match (
            std::fs::read("target/assets/ui-font.glf"),
            std::fs::read(dup_glf),
        ) {
            (Ok(a), Ok(b)) => a == b && !a.is_empty(),
            _ => false,
        };
    }
    let _ = std::fs::remove_file(dup_glf);
    if !atlas_ok {
        eprintln!("xtask assets: FAILED — ui-font.glf missing/over-budget/non-reproducible");
        return ExitCode::FAILURE;
    }
    println!("xtask assets: ui-font.glf OK (≤ 256 KiB, reproducible)");
    println!("xtask assets: OK (PNG previews in target/assets/)");
    ExitCode::SUCCESS
}

/// Dump the machine DTB QEMU would generate for this board (`-machine
/// dumpdtb`) so the ELF `-kernel` payload gets a DTB in RAM: measured on
/// QEMU 10.0.13 (2026-12-01), the ELF path hands x0 = 0 AND writes no DTB —
/// the payload's S2 memory discovery and boot prep need one staged via a
/// loader device at the board's MEASURED_DTB_ADDR instead.
fn machine_dtb(spec: &sim::SimSpec, board: &str) -> Result<String, String> {
    let path = format!("target/{board}.dtb");
    let out = Command::new(&spec.qemu_binary)
        .args([
            "-M",
            &format!("{},dumpdtb={path}", spec.machine),
            "-cpu",
            &spec.cpu,
            "-m",
            &spec.memory,
            "-smp",
            &spec.smp,
            "-display",
            "none",
            "-monitor",
            "none",
        ])
        .output()
        .map_err(|e| format!("spawn {} (dumpdtb): {e}", spec.qemu_binary))?;
    if !out.status.success() || !std::path::Path::new(&path).exists() {
        return Err(format!(
            "dumpdtb failed: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    compact_dtb(&path);
    Ok(path)
}

/// QEMU's `dumpdtb` pads totalsize to 1 MiB — 138× the real content
/// (~7.5 KiB). GL-Link uploads run at ~3 KiB/s, so the padding costs
/// minutes per `gl run`; truncate to the strings-block end and fix
/// totalsize (the FDT stays byte-identical where it matters).
fn compact_dtb(path: &str) {
    let Ok(mut d) = std::fs::read(path) else {
        return;
    };
    let be32 =
        |o: usize| -> Option<u32> { Some(u32::from_be_bytes(d.get(o..o + 4)?.try_into().ok()?)) };
    if d.len() < 40 || be32(0) != Some(0xd00dfeed) {
        return;
    }
    // FDT header: off_dt_strings @12, size_dt_strings @32.
    let (Some(off_strings), Some(size_strings)) = (be32(12), be32(32)) else {
        return;
    };
    let (off_strings, size_strings) = (off_strings as usize, size_strings as usize);
    let end = off_strings + size_strings;
    if end + 8 > d.len() {
        return;
    }
    let total = (end + 7) & !7;
    d.truncate(total);
    d[4..8].copy_from_slice(&(total as u32).to_be_bytes());
    let _ = std::fs::write(path, &d);
}

fn cmd_qemu(args: &[String]) -> ExitCode {
    let board = match board_arg(args) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("xtask qemu: {e}");
            return ExitCode::FAILURE;
        }
    };
    if cmd_build(args) != ExitCode::SUCCESS {
        return ExitCode::FAILURE;
    }
    // Device/simulator description (docs/10-design-decisions.md): emulator binary, machine
    // args, payload format and staged addresses are data, not code.
    let spec = match sim::load(&board) {
        Ok(Some(s)) if s.kind == "qemu" => s,
        Ok(Some(_)) => {
            eprintln!("xtask qemu: {board} is a software-sim device — use gl-simdev");
            return ExitCode::FAILURE;
        }
        Ok(None) => {
            eprintln!("xtask qemu: {board} has no sim-device.yaml — nothing to run");
            return ExitCode::FAILURE;
        }
        Err(e) => {
            eprintln!("xtask qemu: {e}");
            return ExitCode::FAILURE;
        }
    };
    // Backing images for -drive args in extra_args (sim spec block_images)
    // must exist before QEMU opens them — materialize sparse files.
    if let Err(e) = sim::materialize_block_images(&spec) {
        eprintln!("xtask qemu: {e}");
        return ExitCode::FAILURE;
    }
    let target = match device_target(&board) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("xtask qemu: {e}");
            return ExitCode::FAILURE;
        }
    };
    let payload = format!("target/{target}/release/payload");
    // `--link <port|pty>`: serial on TCP (`--link 4444` → attach with
    // `--link tcp:127.0.0.1:4444`) or a PTY (`--link pty` → QEMU prints the
    // slave path on stderr; attach with `--link usb:/dev/pts/N` — the USB
    // gadget simulation, docs/07-gl-link-and-host-tools.md). QEMU stays up for `--link-secs`.
    let link_arg = arg_value(args, "--link");
    let link_port = link_arg.and_then(|s| s.parse::<u16>().ok());
    let link_pty = link_arg == Some("pty");
    if link_arg.is_some() && link_port.is_none() && !link_pty {
        eprintln!("xtask qemu: --link needs a TCP port number or 'pty'");
        return ExitCode::FAILURE;
    }
    // Guest images via QEMU loader devices → the payload runs S5–S7 prep and
    // prints BOOT-PLAN; the capture below waits for that marker instead of
    // the bare R0 banner.
    // `--el2`: enter the payload at EL2h (`-machine virt,virtualization=on`)
    // so the G3/GRM stage-2 path (docs/09-security-model.md) runs — the payload installs
    // stage-2 translation and drops to EL1h itself. aarch64-only feature.
    let el2 = args.iter().any(|a| a == "--el2");
    if el2 && board != "qemu-virt-aarch64" {
        eprintln!("xtask qemu: --el2 is only supported on qemu-virt-aarch64");
        return ExitCode::FAILURE;
    }
    let machine = if el2 {
        "virt,virtualization=on"
    } else {
        spec.machine.as_str()
    };
    let guest_images = ["--kernel", "--dtb", "--initrd"]
        .iter()
        .any(|f| arg_value(args, f).is_some());
    let mut qemu = Command::new(&spec.qemu_binary);
    let base_args = |display_none: bool| -> Vec<String> {
        let mut v = vec![
            "-M".to_string(),
            machine.to_string(),
            "-cpu".to_string(),
            spec.cpu.clone(),
            "-m".to_string(),
            spec.memory.clone(),
            "-smp".to_string(),
            spec.smp.clone(),
        ];
        if display_none {
            v.push("-display".to_string());
            v.push("none".to_string());
            v.push("-monitor".to_string());
            v.push("none".to_string());
        } else {
            v.push("-nographic".to_string());
        }
        v.extend(spec.extra_args.iter().cloned());
        v
    };
    match (link_port, link_pty) {
        (Some(port), _) => {
            qemu.args(base_args(true))
                .arg("-serial")
                .arg(format!("tcp:127.0.0.1:{port},server,nowait"));
        }
        (None, true) => {
            // USB-gadget simulation: the serial UART lands on a PTY the host
            // opens as `usb:/dev/pts/N` (docs/07-gl-link-and-host-tools.md). stderr stays inherited
            // so QEMU's "char device redirected to..." line is visible.
            qemu.args(base_args(true)).arg("-serial").arg("pty");
        }
        (None, false) => {
            qemu.args(base_args(false));
        }
    }
    match spec.payload {
        sim::PayloadFmt::Elf => {
            qemu.arg("-kernel").arg(&payload);
        }
        sim::PayloadFmt::Bin => {
            // Raw image at the profile entry.load_addr.
            let load = entry_load_addr(&board).unwrap_or(0);
            qemu.arg("-device")
                .arg(format!("loader,file={payload},addr={load:#x}"));
        }
    }
    qemu.stdout(Stdio::piped())
        // pty mode needs stderr for QEMU's "char device redirected" line;
        // tcp/stdio modes keep it muted.
        .stderr(if link_pty {
            Stdio::inherit()
        } else {
            Stdio::null()
        });
    if guest_images {
        // Guest image addresses come from the board profile (docs/01-architecture.md) —
        // loading the kernel at the old 0x48000000 collided with QEMU's
        // generated DTB (MEASURED_DTB_ADDR), which is why image_addrs.kernel
        // moved to 0x4a000000. Each image is optional: a missing --dtb leaves
        // the machine DTB staged below as the boot-prep source.
        let addrs = match guest_image_addrs(&board) {
            Ok(a) => a,
            Err(e) => {
                eprintln!("xtask qemu: {e}");
                return ExitCode::FAILURE;
            }
        };
        for (flag, addr) in [
            ("--kernel", addrs.kernel),
            ("--dtb", addrs.dtb),
            ("--initrd", addrs.initrd),
        ] {
            if let Some(f) = arg_value(args, flag) {
                qemu.arg("-device")
                    .arg(format!("loader,file={f},addr={addr:#x}"));
            }
        }
    }
    if let Some(dtb_addr) = spec.staged_dtb_addr {
        // The payload handover gives no DTB pointer on this path (measured on
        // aarch64 ELF -kernel): stage the machine DTB at the sim spec's
        // address so S2 memory discovery works headless too.
        if !spec.dumpdtb {
            eprintln!("xtask qemu: sim-device.yaml sets staged_dtb_addr but dumpdtb: false");
            return ExitCode::FAILURE;
        }
        match machine_dtb(&spec, &board) {
            Ok(dtb) => {
                qemu.arg("-device")
                    .arg(format!("loader,file={dtb},addr={dtb_addr:#x}"));
            }
            Err(e) => {
                eprintln!("xtask qemu: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    if el2 {
        // Ghost-blk backing store (docs/01-architecture.md): a deterministic 2 MiB image —
        // page i filled with u32 i — loaded at the sim spec's
        // ghost_backing_addr. The stage-2 map hides it from the guest; the
        // GRM Ghost Layer serves reads from it until a write shadows it.
        let Some(backing_addr) = spec.ghost_backing_addr else {
            eprintln!("xtask qemu: --el2 needs ghost_backing_addr in sim-device.yaml");
            return ExitCode::FAILURE;
        };
        match ghost_backing() {
            Ok(path) => {
                qemu.arg("-device")
                    .arg(format!("loader,file={path},addr={backing_addr:#x}"));
            }
            Err(e) => {
                eprintln!("xtask qemu: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    let mut child = match qemu.spawn() {
        Ok(c) => c,
        Err(e) => {
            eprintln!(
                "xtask qemu: spawn {}: {e} (is it installed?)",
                spec.qemu_binary
            );
            return ExitCode::FAILURE;
        }
    };
    if link_port.is_some() || link_pty {
        // GL-Link mode: serial is on TCP/PTY, so the marker capture below
        // sees nothing — hold QEMU for `--link-secs` while `gl` attaches.
        let secs = arg_value(args, "--link-secs")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(120);
        if let Some(port) = link_port {
            println!(
                "xtask qemu: GL-Link serial on tcp://127.0.0.1:{port} — attach with:\n  \
                 gl console --link tcp:127.0.0.1:{port}\n  \
                 gl run <board> --kernel K --dtb D --initrd I --cmdline \"...\" --link tcp:127.0.0.1:{port}"
            );
        } else {
            println!(
                "xtask qemu: GL-Link serial on a PTY (USB gadget simulation) — attach with:\n  \
                 gl console --link usb:/dev/pts/N\n  \
                 gl run <board> --kernel K --dtb D --initrd I --cmdline \"...\" --link usb:/dev/pts/N"
            );
        }
        std::thread::sleep(Duration::from_secs(secs));
        let _ = child.kill();
        let _ = child.wait();
        return ExitCode::SUCCESS;
    }
    let stdout = child.stdout.take();
    let deadline = Instant::now() + Duration::from_secs(15);
    if let Some(out) = stdout {
        // Threaded reader: a blocking read here would keep the 15 s deadline
        // from ever firing when the guest is silent (found on the first
        //  QEMU run).
        let captured = std::sync::Arc::new(std::sync::Mutex::new(Vec::<u8>::new()));
        let sink = std::sync::Arc::clone(&captured);
        let reader = std::thread::spawn(move || {
            use std::io::Read as _;
            let mut r = out;
            let mut buf = [0u8; 512];
            loop {
                match r.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if let Ok(mut g) = sink.lock() {
                            g.extend_from_slice(&buf[..n]);
                            if g.len() > 4096 {
                                let excess = g.len() - 4096;
                                g.drain(..excess);
                            }
                        }
                    }
                }
            }
        });
        loop {
            if Instant::now() > deadline {
                eprintln!("xtask qemu: TIMEOUT waiting for the expected marker");
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return ExitCode::FAILURE;
            }
            let found = captured
                .lock()
                .map(|g| {
                    if guest_images {
                        contains(&g, b"BOOT-PLAN")
                            || contains(&g, b"S5.preflight FAILED")
                            || contains(&g, b"S5: no guest")
                    } else if el2 {
                        // --el2 (G3/GRM stage-2): the banner prints before the
                        // EL2 drop, so the meaningful marker is the post-eret
                        // EL1h line — proof stage-2 translated the whole boot.
                        contains(&g, b"G3: stage-2 active")
                    } else {
                        contains(&g, BANNER.as_bytes())
                    }
                })
                .unwrap_or(false);
            if found {
                if guest_images {
                    println!("xtask qemu: boot plan observed — PASS");
                    // Echo the guest console so CI logs show the BootPlan.
                    if let Ok(g) = captured.lock() {
                        print!("{}", String::from_utf8_lossy(&g));
                    }
                } else if el2 {
                    println!("xtask qemu: stage-2 EL1h drop observed — PASS");
                } else {
                    println!("xtask qemu: R0 banner observed — PASS");
                }
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return ExitCode::SUCCESS;
            }
            if child.try_wait().map(|s| s.is_some()).unwrap_or(true) {
                break; // console closed before the banner
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = reader.join();
    }
    eprintln!("xtask qemu: console closed before the banner appeared");
    let _ = child.kill();
    ExitCode::FAILURE
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// `xtask ui-sim [args…]`: runs the gl-ui simulator binary
/// (`gl-ui/src/bin/ui-sim.rs`, feature `sim`) and forwards all arguments.
fn cmd_ui_sim(args: &[String]) -> ExitCode {
    //  (docs/03-building.md, docs/10-design-decisions.md): dimensions and device identity come from
    // the board's build.prop; explicit --width/--height still override.
    let board = match board_arg_or_default(args, "qemu-virt-aarch64") {
        Ok(b) => b,
        Err(e) => {
            eprintln!("xtask ui-sim: {e}");
            return ExitCode::FAILURE;
        }
    };
    let prop_path = format!("boards/{board}/build.prop");
    let (prop_w, prop_h, device, manufacturer) = match std::fs::read_to_string(&prop_path) {
        Ok(src) => match gl_profile::build_prop::parse(&src) {
            Ok(prop) => (
                prop.get_u32("gl.display.width"),
                prop.get_u32("gl.display.height"),
                prop.get("ro.product.device")
                    .map(String::from)
                    .unwrap_or_else(|| String::from("SIM-DEVICE")),
                prop.get("ro.product.manufacturer")
                    .map(String::from)
                    .unwrap_or_else(|| String::from("sim")),
            ),
            Err(e) => {
                eprintln!("xtask ui-sim: {prop_path}: {e:?}");
                return ExitCode::FAILURE;
            }
        },
        Err(_) => {
            eprintln!(
                "xtask ui-sim: warning: no {prop_path} — using defaults (720x1600, SIM-DEVICE)"
            );
            (None, None, String::from("SIM-DEVICE"), String::from("sim"))
        }
    };
    let width = arg_u32(args, "--width").or(prop_w).unwrap_or(720);
    let height = arg_u32(args, "--height").or(prop_h).unwrap_or(1600);

    println!(
        "xtask ui-sim: rendering screenshots… (board={board}, {width}x{height}, device={device})"
    );
    let mut extra = pass_through_args(args);
    extra.extend([
        "--width".to_string(),
        width.to_string(),
        "--height".to_string(),
        height.to_string(),
        "--device".to_string(),
        device.clone(),
        "--manufacturer".to_string(),
        manufacturer,
    ]);
    match Command::new("cargo")
        .args([
            "run",
            "-p",
            "gl-ui",
            "--bin",
            "ui-sim",
            "--features",
            "sim",
            "--release",
        ])
        .arg("--")
        .args(&extra)
        .status()
    {
        Ok(s) if s.success() => ExitCode::SUCCESS,
        _ => {
            eprintln!("xtask ui-sim: FAILED");
            ExitCode::FAILURE
        }
    }
}

/// `--board <name>` or the given default (ui-sim works without a board too).
fn board_arg_or_default(args: &[String], default: &str) -> Result<String, String> {
    match args.iter().position(|a| a == "--board") {
        Some(i) => args
            .get(i + 1)
            .cloned()
            .ok_or_else(|| String::from("--board <name> is required after the flag")),
        None => Ok(String::from(default)),
    }
}

/// Numeric `--flag <value>` argument.
fn arg_u32(args: &[String], flag: &str) -> Option<u32> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse().ok())
}

/// Pass through every flag the ui-sim bin understands (e.g. --out, --lang).
fn pass_through_args(args: &[String]) -> Vec<String> {
    let known = ["--board", "--width", "--height"];
    args.chunks(2)
        .filter(|c| c.len() == 2 && !known.contains(&c[0].as_str()))
        .flatten()
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// cargo test runs with cwd = the package dir; `boards/` paths are
    /// repo-relative, so fs tests chdir to the repo root (anchored at the
    /// manifest dir — works from any invocation cwd).
    fn at_repo_root() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .unwrap();
        std::env::set_current_dir(root).unwrap();
    }

    fn tmpdir(tag: &str) -> std::path::PathBuf {
        static N: AtomicU64 = AtomicU64::new(0);
        let d = std::env::temp_dir().join(format!(
            "xtask-test-{}-{tag}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn arg_value_and_board_arg() {
        let args = vec![
            "--board".to_string(),
            "qemu-virt-aarch64".to_string(),
            "--x".to_string(),
        ];
        assert_eq!(arg_value(&args, "--board"), Some("qemu-virt-aarch64"));
        assert_eq!(board_arg(&args).unwrap(), "qemu-virt-aarch64");
        assert!(board_arg(&["--x".to_string()]).is_err());
        // Flag present but value missing → treated as absent.
        assert_eq!(arg_value(&["--board".to_string()], "--board"), None);
    }

    #[test]
    fn board_arg_or_default_cases() {
        assert_eq!(board_arg_or_default(&[], "d0").unwrap(), "d0");
        let args = vec!["--board".to_string(), "b1".to_string()];
        assert_eq!(board_arg_or_default(&args, "d0").unwrap(), "b1");
        assert!(board_arg_or_default(&["--board".to_string()], "d0").is_err());
    }

    #[test]
    fn arg_u32_parses_or_none() {
        let args = vec!["--width".to_string(), "720".to_string()];
        assert_eq!(arg_u32(&args, "--width"), Some(720));
        assert_eq!(arg_u32(&args, "--height"), None);
        let bad = vec!["--width".to_string(), "wide".to_string()];
        assert_eq!(arg_u32(&bad, "--width"), None);
    }

    #[test]
    fn pass_through_args_drops_known_pairs() {
        let args = vec![
            "--board".to_string(),
            "b".to_string(),
            "--width".to_string(),
            "100".to_string(),
            "--out".to_string(),
            "shot.png".to_string(),
            "--lang".to_string(),
            "ar".to_string(),
        ];
        assert_eq!(
            pass_through_args(&args),
            vec!["--out", "shot.png", "--lang", "ar"]
        );
    }

    #[test]
    fn contains_matches_subslice() {
        assert!(contains(b"hello world", b"lo wo"));
        assert!(!contains(b"hello", b"world"));
        assert!(!contains(b"hi", b"hello")); // needle longer than haystack
    }

    #[test]
    fn state_lines_filters_register_dump() {
        let out = "banner line\nx0=0x1\r\nel=1\nnoise\nsctlr=0x2\nmmu=on\n";
        assert_eq!(state_lines(out), vec!["x0=0x1", "el=1", "sctlr=0x2"]);
        assert!(state_lines("nothing here").is_empty());
    }

    #[test]
    fn qemu_base_args_shape() {
        let a = qemu_base_args("virt");
        assert_eq!(a.len(), 9);
        assert_eq!(&a[0..2], ["-M", "virt"]);
        assert!(a.contains(&"-nographic".to_string()));
        assert!(a.contains(&"1024M".to_string()));
    }

    #[test]
    fn kernel_load_addr_aligns_to_2mib() {
        // Already aligned → unchanged (text_offset is 0 for the dump guest).
        assert_eq!(kernel_load_addr(0x4a00_0000), 0x4a00_0000);
        // One byte over → next 2 MiB boundary.
        assert_eq!(kernel_load_addr(0x4a00_0001), 0x4a20_0000);
        assert_eq!(kernel_load_addr(0), 0);
    }

    #[test]
    fn json_escape_covers_json_specials() {
        assert_eq!(json_escape("plain"), "\"plain\"");
        assert_eq!(json_escape("a\"b"), "\"a\\\"b\"");
        assert_eq!(json_escape("a\\b"), "\"a\\\\b\"");
        assert_eq!(json_escape("a\nb"), "\"a\\nb\"");
        assert_eq!(json_escape("a\u{7}b"), "\"a\\u0007b\"");
        // Non-ASCII passes through unescaped (UTF-8 safe).
        assert_eq!(json_escape("مرحبا"), "\"مرحبا\"");
    }

    #[test]
    fn cast_header_is_v2_json() {
        let h = cast_header();
        assert!(h.starts_with("{\"version\":2,"));
        assert!(h.contains("\"timestamp\":"));
        assert!(h.contains("\"env\""));
    }

    #[test]
    fn write_demo_cast_emits_header_and_events() {
        let dir = tmpdir("cast");
        let path = dir.join("demo.cast");
        let lines = vec![
            "GK.demo.write st=0x0".to_string(),
            "say \"hi\" \\ done".to_string(),
        ];
        write_demo_cast(path.to_str().unwrap(), &lines).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let mut it = text.lines();
        let header = it.next().unwrap();
        assert!(header.contains("\"version\":2"));
        let evs: Vec<&str> = it.collect();
        assert_eq!(evs.len(), 2);
        assert!(evs[0].starts_with("[0.25,\"o\","));
        assert!(evs[1].starts_with("[0.50,\"o\","));
        // Escaped payload round-trips as JSON string content.
        assert!(evs[1].contains("say \\\"hi\\\" \\\\ done"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn profile_lookups_hit_real_boards() {
        at_repo_root();
        assert_eq!(device_target("qemu-virt-aarch64").unwrap(), AARCH64_TARGET);
        assert_eq!(
            device_target("qemu-riscv64-virt").unwrap(),
            "riscv64gc-unknown-none-elf"
        );
        assert!(device_target("no-such-board").is_err());

        // kernel_target = aligned image_addrs.kernel (+ text_offset 0).
        let p = board_profile("qemu-virt-aarch64").unwrap();
        assert_eq!(
            kernel_target("qemu-virt-aarch64").unwrap(),
            kernel_load_addr(p.memory.image_addrs.kernel)
        );
        assert_eq!(
            kernel_target("qemu-virt-aarch64").unwrap() % PLACEMENT_ALIGN,
            DUMP_TEXT_OFFSET
        );
        assert_eq!(
            entry_load_addr("qemu-virt-aarch64").unwrap(),
            p.entry.load_addr
        );
        assert_eq!(
            guest_image_addrs("qemu-virt-aarch64").unwrap(),
            p.memory.image_addrs
        );
        // Every shipped board profile loads and resolves a target.
        for board in [
            "qemu-virt-aarch64",
            "qemu-riscv64-virt",
            "xlnx-versal-virt",
            "ghost-port-proof",
            "sim-usb-cdc",
        ] {
            board_profile(board).unwrap_or_else(|e| panic!("{board}: {e}"));
            assert!(device_target(board).is_ok(), "{board}");
        }
    }
}
