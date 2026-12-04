# HARDWARE.md — ghost-port-proof (QEMU `raspi4b` / Raspberry Pi 4B)

Porting-proof device (docs/10-design-decisions.md). Every address below is **MEASURED** on
QEMU 10.0.13 via `info mtree` + the QEMU monitor — not copied from a
datasheet. `profile.yaml` is the data-only contract; this file is the
provenance log.

## Machine facts (MEASURED, QEMU 10.0.13)

- Machine: `raspi4b` (BCM2711 / Cortex-A72 cluster), `-cpu cortex-a72`
- RAM: one region `0x00000000..0x7fffffff` (2048 MiB); `-m` is FIXED — QEMU
  rejects other sizes.
- SMP: minimum **4** CPUs (`-smp 1` is rejected).
- Entry: `-kernel` ELF boots at **EL3h**; x0 = VideoCore boot params, **NOT**
  a DTB. `raspi4b` has **no FDT** (`dumpdtb` unsupported).
- UART: PL011 @ `0xFE201000` (the machine's only UART; `-serial` lands here).
- Storage: SDHCI @ `0xFE300000`/`0xFE340000` — a real SD card (`-drive
  if=sd`); card size must be a power of two (vvfat's ~504 MiB is rejected).
- Timer: PL031; interrupt controller: GIC-400; PCIe ECAM @ `0xf0000000`.

## BSP-owned boot glue (boards/-only, zero crates/ changes)

- `src/lib.rs` `gl_boot_stub`: EL3h → non-secure EL1h. Sets
  `SCR_EL3 = NS|RW`, **`HCR_EL2.RW = 1`** (raspi4b has EL2 enabled, so EL1's
  width is governed by HCR_EL2.RW — without it the eret is an *illegal
  exception return*, measured via `-d guest_errors`), `SPSR_EL3 = EL1h`,
  `ELR_EL3 = _entry`, `x0 = __machine_dtb`, `eret`.
- `build.rs`: emits a minimal machine FDT (`/memory` node with `reg` for
  `arch::ram_regions`) into `.machine_dtb`, and creates the sparse 4 GiB
  SD image `target/ghost-port-proof-sd0.img` (>2 GiB so QEMU negotiates
  SDHC/CSD v2 — ≤2 GiB gives SDSC/CSD v1, which the driver rejects).
- `linker.ld`: `ENTRY(gl_boot_stub)`; `.text.el3boot` is placed FIRST —
  raspi4b `-kernel` enters at the load base (`.text` start = `0x40080000`),
  not necessarily `e_entry` (measured: ELR was `0x40080000` while `e_entry`
  was `0x40080060`).

## Boot log (verified)

```
GhostLoom payload up — inherit, don't init
S2.dtb ok, ram_regions=1
S5: no guest kernel at image_addrs.kernel — safe halt
```

`cargo xtask qemu --board ghost-port-proof` → `R0 banner observed — PASS`.
`cargo xtask conformance --device ghost-port-proof` → **9 PASS**
(C-01/02/03/04/05/06/07/08/11); C-09/C-10 SKIP بقدرة غير مُعلنة.
Storage verify (C-03/07/08) يعمل عبر `gl_drivers::sdhci::SdhciBlk` —
PIO poll على controller @ `0xFE300000`، SDHC/CSD v2.
