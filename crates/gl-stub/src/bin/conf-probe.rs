//! conf-probe — conformance guest (C-05 earlycon+initramfs, C-06 G1 DTB).
//!
//! Boots via the normal GL-Link handoff (no EL2). Reads its DTB (x0 on
//! aarch64, a1 on riscv64 — the trampoline normalizes it to `dtb_ptr`),
//! prints markers on the UART named by `uart,0xBASE` in
//! /chosen/bootargs (PL011 on aarch64, ns16550 on riscv64 — picked by
//! target arch), verifies the initrd magic the host staged, and checks
//! every `g1=<path>[,<path>…]` cmdline entry is disabled-or-absent in the
//! prepared guest DTB — the device's own G1 contract, end to end.
//!
//! `conf_probe.S` / `conf_probe_rv.S` are only the entry trampolines; all
//! logic is here.

#![no_std]
#![no_main]

#[cfg(target_arch = "aarch64")]
core::arch::global_asm!(include_str!("conf_probe.S"));
#[cfg(target_arch = "riscv64")]
core::arch::global_asm!(include_str!("conf_probe_rv.S"));

// ---- polled UART: PL011 (aarch64) / ns16550 (riscv64) ----

struct Uart {
    base: usize,
}

impl Uart {
    /// PL011: FR.TXFF @+0x18 bit5, DR @+0x00 (32-bit MMIO).
    #[cfg(target_arch = "aarch64")]
    fn putc(&self, c: u8) {
        // SAFETY: PL011 registers at the cmdline-declared base; polled TX.
        unsafe {
            let fr = (self.base + 0x18) as *const u32;
            let dr = self.base as *mut u32;
            let mut spins = 0u32;
            while core::ptr::read_volatile(fr) & 0x20 != 0 && spins < 1_000_000 {
                spins += 1;
                core::arch::asm!("nop", options(nomem, nostack));
            }
            core::ptr::write_volatile(dr, c as u32);
        }
    }

    /// NS16550A: LSR @+0x05 bit5 (THRE), THR @+0x00 — byte-wide MMIO
    /// (a u32 access would fault on some RISC-V buses).
    #[cfg(target_arch = "riscv64")]
    fn putc(&self, c: u8) {
        // SAFETY: ns16550 registers at the cmdline-declared base; polled TX.
        unsafe {
            let lsr = (self.base + 0x05) as *const u8;
            let thr = self.base as *mut u8;
            let mut spins = 0u32;
            while core::ptr::read_volatile(lsr) & 0x20 == 0 && spins < 10_000_000 {
                spins += 1;
                core::arch::asm!("nop", options(nomem, nostack));
            }
            core::ptr::write_volatile(thr, c);
        }
    }

    fn puts(&self, s: &str) {
        for &b in s.as_bytes() {
            self.putc(b);
        }
    }
}

// ---- minimal FDT walker (structure block; allocation-free) ----

struct Fdt<'a> {
    struct_: &'a [u8],
    strs: &'a [u8],
}

impl<'a> Fdt<'a> {
    fn new(blob: &'a [u8]) -> Option<Self> {
        if blob.len() < 40 || blob[0..4] != [0xd0, 0x0d, 0xfe, 0xed] {
            return None;
        }
        fn be32(blob: &[u8], o: usize) -> Option<usize> {
            Some(u32::from_be_bytes(blob.get(o..o + 4)?.try_into().ok()?) as usize)
        }
        let (off_struct, off_strings, total) = (be32(blob, 8)?, be32(blob, 12)?, be32(blob, 4)?);
        let end = off_struct.saturating_add(total).min(blob.len());
        Some(Self {
            struct_: blob.get(off_struct..end)?,
            strs: blob.get(off_strings..)?,
        })
    }
    fn sname(&self, off: usize) -> Option<&'a str> {
        let s = self.strs.get(off..)?.split(|&b| b == 0).next()?;
        core::str::from_utf8(s).ok()
    }
    /// Visit every node: `cb(path, props)` where props are (name, value).
    /// `path` borrows the walker's stack buffer (short-lived); prop names
    /// and values borrow the FDT blob ('a).
    fn walk(&self, mut cb: impl FnMut(&str, &[(&'a str, &'a [u8])])) {
        let mut i = 0usize;
        let mut path = [0u8; 384];
        let mut plen = 0usize;
        let mut props: [(&'a str, &'a [u8]); 48] = [("", &[]); 48];
        let mut pn = 0usize;
        while i + 4 <= self.struct_.len() {
            let tok =
                u32::from_be_bytes(self.struct_[i..i + 4].try_into().unwrap_or([0; 4])) as usize;
            i += 4;
            match tok {
                1 => {
                    let start = i;
                    while i < self.struct_.len() && self.struct_[i] != 0 {
                        i += 1;
                    }
                    let name = core::str::from_utf8(&self.struct_[start..i]).unwrap_or("");
                    i = (i + 4) & !3;
                    if plen + name.len() + 2 < path.len() {
                        path[plen] = b'/';
                        path[plen + 1..plen + 1 + name.len()].copy_from_slice(name.as_bytes());
                        plen += 1 + name.len();
                    }
                    pn = 0;
                }
                2 => {
                    if pn > 0 {
                        if let Ok(p) = core::str::from_utf8(&path[..plen]) {
                            cb(p, &props[..pn]);
                        }
                    }
                    while plen > 0 && path[plen - 1] != b'/' {
                        plen -= 1;
                    }
                    plen = plen.saturating_sub(1);
                }
                3 => {
                    if i + 8 > self.struct_.len() {
                        break;
                    }
                    let len =
                        u32::from_be_bytes(self.struct_[i..i + 4].try_into().unwrap_or([0; 4]))
                            as usize;
                    let noff =
                        u32::from_be_bytes(self.struct_[i + 4..i + 8].try_into().unwrap_or([0; 4]))
                            as usize;
                    i += 8;
                    let val = self.struct_.get(i..i + len).unwrap_or(&[]);
                    i = (i + len + 3) & !3;
                    if pn < props.len()
                        && let Some(n) = self.sname(noff)
                    {
                        props[pn] = (n, val);
                        pn += 1;
                    }
                }
                9 => break,
                _ => {}
            }
        }
        if pn > 0
            && let Ok(p) = core::str::from_utf8(&path[..plen])
        {
            cb(p, &props[..pn]);
        }
    }
}

// ---- small helpers ----

fn prop_u64(props: &[(&str, &[u8])], name: &str) -> Option<u64> {
    props.iter().find(|(n, _)| *n == name).and_then(|(_, v)| {
        if v.len() < 8 {
            return None;
        }
        v[..8].try_into().ok().map(u64::from_be_bytes)
    })
}

fn prop_str<'a>(props: &[(&'a str, &'a [u8])], name: &str) -> Option<&'a str> {
    props
        .iter()
        .find(|(n, _)| *n == name)
        .and_then(|(_, v)| core::str::from_utf8(v).ok())
        .map(|s| s.trim_end_matches('\0'))
}

#[derive(Clone, Copy)]
enum Status {
    Disabled,
    Other,
}

fn status_of(fdt: &Fdt<'_>, want: &str) -> Option<Status> {
    let mut out = None;
    let want = want.trim_start_matches('/');
    fdt.walk(|path, props| {
        if path.trim_start_matches('/') == want {
            out = prop_str(props, "status").map(|s| {
                if s == "disabled" {
                    Status::Disabled
                } else {
                    Status::Other
                }
            });
        }
    });
    out
}

fn hex_u64(s: &str) -> Option<u64> {
    u64::from_str_radix(s.trim_start_matches("0x"), 16).ok()
}

#[unsafe(no_mangle)]
pub extern "C" fn conf_kmain(dtb_ptr: u64) -> ! {
    // 'static: the DTB sits in guest RAM for the machine's lifetime.
    // SAFETY: `dtb_ptr` is the guest DTB pointer handed over at entry; the
    // 1 MiB window covers any FDT (callers pass the machine-sized blob).
    let blob: &'static [u8] = unsafe { core::slice::from_raw_parts(dtb_ptr as *const u8, 1 << 20) };

    let mut uart: Option<Uart> = None;
    let mut initrd: Option<(u64, u64)> = None;
    let mut bootargs = "";
    let mut g1: [u8; 384] = [0; 384];
    let mut g1_len = 0usize;

    if let Some(fdt) = Fdt::new(blob) {
        // /chosen props — one targeted walk.
        fdt.walk(|path, props| {
            if path.trim_start_matches('/') != "chosen" {
                return;
            }
            if let Some(b) = prop_str(props, "bootargs") {
                bootargs = b;
            }
            initrd = prop_u64(props, "linux,initrd-start").zip(prop_u64(props, "linux,initrd-end"));
        });
        // cmdline params: uart,0xBASE · g1=/path, path
        for tok in bootargs.split(|c: char| c == ' ' || c == '\0') {
            if let Some(v) = tok.strip_prefix("uart,") {
                if let Some(base) = hex_u64(v) {
                    uart = Some(Uart {
                        base: base as usize,
                    });
                }
            } else if let Some(v) = tok.strip_prefix("g1=") {
                let n = v.len().min(g1.len() - g1_len);
                g1[g1_len..g1_len + n].copy_from_slice(&v.as_bytes()[..n]);
                g1_len += n;
            }
        }
    }

    let Some(uart) = uart else {
        park();
    };
    uart.puts("CONF.probe start\r\n");
    uart.puts("CONF.earlycon ok\r\n");

    // initramfs: magic "GLCONF1!" at linux,initrd-start.
    match initrd {
        Some((start, end)) if end > start => {
            let len = (end - start) as usize;
            // SAFETY: initrd range is inside guest RAM per the prepared DTB.
            let img = unsafe { core::slice::from_raw_parts(start as *const u8, len.min(1 << 20)) };
            if img.starts_with(b"GLCONF1!") {
                uart.puts("CONF.initramfs ok len=");
                // no_std: print the length as decimal by hand.
                let mut buf = [0u8; 12];
                let mut n = len;
                let mut i = buf.len();
                loop {
                    i -= 1;
                    buf[i] = b'0' + (n % 10) as u8;
                    n /= 10;
                    if n == 0 {
                        break;
                    }
                }
                uart.puts(core::str::from_utf8(&buf[i..]).unwrap_or("?"));
                uart.puts("\r\n");
            } else {
                uart.puts("CONF.initramfs FAIL magic\r\n");
            }
        }
        _ => uart.puts("CONF.initramfs FAIL no-range\r\n"),
    }

    // G1: every g1= path must be absent or status=disabled.
    let g1s = core::str::from_utf8(&g1[..g1_len]).unwrap_or("");
    let mut g1_ok = true;
    if let Some(fdt) = Fdt::new(blob) {
        for path in g1s.split(',').filter(|s| !s.is_empty()) {
            match status_of(&fdt, path) {
                None => uart.puts("CONF.g1 absent "),
                Some(Status::Disabled) => {
                    uart.puts("CONF.g1 disabled ");
                }
                Some(Status::Other) => {
                    g1_ok = false;
                    uart.puts("CONF.g1 ENABLED ");
                }
            }
            uart.puts(path);
            uart.puts("\r\n");
        }
    }
    uart.puts(if g1_ok {
        "CONF.g1 ok\r\n"
    } else {
        "CONF.g1 FAIL\r\n"
    });
    uart.puts("CONF-END\r\n");
    park();
}

fn park() -> ! {
    loop {
        // SAFETY: wfe/wfi parks the core forever; execution never returns.
        #[cfg(target_arch = "aarch64")]
        unsafe {
            core::arch::asm!("wfe");
        }
        #[cfg(target_arch = "riscv64")]
        unsafe {
            core::arch::asm!("wfi");
        }
    }
}

#[cfg(any(target_arch = "aarch64", target_arch = "riscv64"))]
#[panic_handler]
fn conf_panic(_info: &core::panic::PanicInfo<'_>) -> ! {
    park()
}
