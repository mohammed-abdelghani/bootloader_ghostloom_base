/*
 * grm_probe.S — GRM/G3 stage-2 probe guest (docs/06 §4).
 *
 * A tiny position-independent aarch64 "kernel" for `gl run --kernel`:
 * prints markers on the PL011, then exercises the EL2 GRM monitor:
 *
 *   1. "GRM1"        — guest alive under stage-2 translation
 *   2. hvc #0        — PSCI passthrough → expect x0 = -1 (NOT_SUPPORTED)
 *   3. "HVC=" hex    — proof the monitor skipped the call and resumed
 *   4. str → 0x0a003e00 — write into the protected vblk0 MMIO window
 *                      (profile guard.mmio_ranges → stage-2 NoAccess)
 *                      → expect "GRM.blk" from EL2 + store skipped
 *   5. "GRM2"        — guest survived the denied write
 *   6. second poke   — repeated blocked attempts are all logged
 *   7. "GRM3-END"    — done
 *
 * Reuses the qemu-dump linker contract: ENTRY(_dump_entry), stack symbol
 * __dump_stack_top from boards/qemu-virt-aarch64/dump.ld. PIC via adr;
 * PL011 base is an immediate (0x09000000, QEMU virt MEASURED).
 */

    .section .image.header, "ax"
    .global _dump_entry
_dump_entry:
    /* Linux arm64 Image header: 64 bytes, magic at 0x38 */
    b       grm_code                  /* 0x00: code0 */
    .word   0                         /* 0x04: code1 */
    .quad   0                         /* 0x08: text_offset = 0 */
    .quad   0x10000                   /* 0x10: image_size — safe overstatement */
    .quad   0                         /* 0x18: flags */
    .quad   0                         /* 0x20 */
    .quad   0                         /* 0x28 */
    .quad   0                         /* 0x30 */
    .word   0x644d5241                /* 0x38: magic "ARM\x64" */
    .word   0                         /* 0x3C */

    .section .text.grmprobe, "ax"
grm_code:
    adr     x28, __dump_stack_top
    mov     sp, x28

    adr     x0, str_g1
    bl      uart_puts_z

    /* PSCI passthrough: hvc #0 with x0 = 0 (PSCI_VERSION slot) → the GRM
       monitor must skip the call and return NOT_SUPPORTED (-1). */
    mov     x0, #0
    hvc     #0
    mov     x20, x0                  /* save the PSCI result before x0 reuse */
    adr     x0, str_hvc
    bl      uart_puts_z
    bl      print_hex64
    adr     x0, str_crlf
    bl      uart_puts_z

    /* Denied store into the protected vblk0 MMIO page (0x0a003000–
       0x0a004000). The GRM monitor logs GRM.blk and skips the store —
       the guest must continue to the next instruction. */
    movz    x9, #0x0a00, lsl #16      /* 0x0a000000 */
    movk    x9, #0x3e00               /* 0x0a003e00 — inside protected page */
    mov     w10, #0x1234
    str     w10, [x9]                 /* → GRM.blk + ELR+=4 skip */
    adr     x0, str_g2
    bl      uart_puts_z

    /* Second poke: every blocked attempt must be logged. */
    str     w10, [x9]
    adr     x0, str_g3
    bl      uart_puts_z

4:  wfe
    b       4b

/*
 * print_hex64 — x20 → "0x" + 16 lowercase hex digits. Same contract as
 * qemu_dump.S (x30 saved/restored around uart_putc).
 */
print_hex64:
    str     x30, [sp, #-16]!
    mov     w13, #'0'
    bl      uart_putc
    mov     w13, #'x'
    bl      uart_putc
    adr     x11, hex_table
    mov     x9, #16
1:  lsr     x10, x20, #60
    ldrb    w12, [x11, x10]
    mov     w13, w12
    bl      uart_putc
    lsl     x20, x20, #4
    subs    x9, x9, #1
    b.ne    1b
    ldr     x30, [sp], #16
    ret

/* uart_putc — w13 = byte → PL011 DR (0x09000000, QEMU virt MEASURED).
 * Polls FR.TXFF (bit 5); no UART configuration (inherit, INV-2). */
uart_putc:
    movz    x14, #0x900, lsl #16
1:  ldr     w15, [x14, #0x18]
    tbnz    w15, #5, 1b
    str     w13, [x14, #0]
    ret

/* uart_puts_z — x0 = NUL-terminated string; x30 saved/restored. */
uart_puts_z:
    str     x30, [sp, #-16]!
    mov     x16, x0
1:  ldrb    w13, [x16], #1
    cbz     x13, 2f
    bl      uart_putc
    b       1b
2:  ldr     x30, [sp], #16
    ret

    .section .rodata.grmprobe, "a"
str_g1:     .asciz "GRM1: guest alive under stage-2\r\n"
str_hvc:    .asciz "HVC="
str_g2:     .asciz "GRM2: survived denied store\r\n"
str_g3:     .asciz "GRM3-END\r\n"
str_crlf:   .asciz "\r\n"
hex_table:  .ascii "0123456789abcdef"
