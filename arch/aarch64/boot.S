/*
 * arch/aarch64/boot.S — S1 entry (docs/01-architecture.md). Tiny and documented per
 * docs/03-building.md: park secondary cores, remember the DTB pointer, zero BSS,
 * set the stack, call the Rust entry with x0 = DTB.
 *
 * Linker symbols (board linker script, docs/04-development.md):
 * __bss_start, __bss_end, __stack_top, __payload_start, __payload_end
 *
 * Entry state (docs/01-architecture.md): interrupts masked, DTB in x0 (profile
 * entry.dtb_in_x0), MMU/cache state not assumed — nothing is enabled here
 * (inherit, don't init;).
*/

    .section .text.boot
    .global _entry
_entry:
    /* park secondary cores: only CPU0 proceeds (AP-7, docs/01-architecture.md) */
    mrs     x1, mpidr_el1
    and     x1, x1, #0xff
    cmp     x1, #0
    b.eq    1f
2:  wfe
    b       2b
1:
    /* remember the DTB pointer handed over by the previous stage */
    mov     x19, x0

    /* zero BSS via linker-provided symbols (literal pool, not adr: range) */
    ldr     x0, =__bss_start
    ldr     x1, =__bss_end
4:  cmp     x0, x1
    b.hs    3f
    str     xzr, [x0], #8
    b       4b
3:
    /* set the stack */
    ldr     x28, =__stack_top
    mov     sp, x28

    /* call the Rust entry: x0 = DTB (docs/01-architecture.md) */
    mov     x0, x19
    bl      gl_runtime_kmain
    /* never returns (fail-safe loop in kmain) */
    b       .
