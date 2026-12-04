/*
 * arch/riscv64/boot.S — S1 entry for the QEMU `virt` machine (docs/10-design-decisions.md,
 * Device B). Park secondary harts, remember the DTB pointer, zero BSS, set
 * the stack, call the Rust entry with a0 = DTB.
 *
 * QEMU riscv64 -kernel handover (MEASURED on QEMU 10.0.13, 2026-12-03):
 * - OpenSBI is the -bios default; it enters the payload at S-mode.
 * - a0 = hartid (mhartid), a1 = FDT pointer.
 *
 * Linker symbols (board linker script, docs/04-development.md):
 * __bss_start, __bss_end, __stack_top, __payload_start, __payload_end
 *
 * Entry state: interrupts per M-mode reset (mstatus.MIE clear), MMU off —
 * inherit, don't init.
*/

    .section .text.boot
    .globl _start
_start:
    /* park non-BSP harts: only hartid 0 proceeds (AP-7, docs/01-architecture.md) */
    bnez    a0, 2f
    /* remember the FDT pointer (a1 on the QEMU virt -kernel path) */
    mv      s0, a1

    /* zero BSS via linker-provided symbols */
    la      t0, __bss_start
    la      t1, __bss_end
1:  bgeu    t0, t1, 3f
    sd      zero, 0(t0)
    addi    t0, t0, 8
    j       1b
3:
    /* set the stack */
    la      sp, __stack_top
    andi    sp, sp, -16

    /* call the Rust entry: a0 = DTB pointer (the bin's gl_runtime_kmain) */
    mv      a0, s0
    call    gl_runtime_kmain
    /* never returns (fail-safe loop in kmain) */
2:  wfi
    j       2b
