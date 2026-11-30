/*
 * qemu_dump.S — PT-8 test guest (docs/18 §5, P0-17).
 *
 * A tiny position-independent aarch64 "kernel" that prints the boot-protocol
 * state it was entered with, then parks. `cargo xtask qemu --stub` boots it
 * twice — directly and passed through by the stub — and requires the two
 * dumps to match (PT-2/PT-8: same x0–x3, EL, MMU/cache bits, DAIF).
 *
 * Assumptions (docs/20 §2): entered per the arm64 boot protocol; -smp 1 in
 * the harness, so no secondary-core parking here. Nothing is enabled or
 * reconfigured — the dump only READS state (INV-2/T0).
 *
 * PIC: every symbol access is `adr` (PC-relative) because the guest runs
 * from the RAM base when booted directly and from the profile kernel
 * address (0x48000000) after the stub copies it. The PL011 base is a
 * physical MMIO address (profile console.primary, UNVERIFIED until P0-09),
 * built with movz — no relocation, no literal pool.
 */

    .section .image.header, "ax"
    .global _dump_entry
_dump_entry:
    /* Linux arm64 Image header: 64 bytes, magic at 0x38 */
    b       dump_code               /* 0x00: code0 */
    .word   0                       /* 0x04: code1 */
    .quad   0                       /* 0x08: text_offset = 0 → 2 MiB-aligned base */
    .quad   0x10000                 /* 0x10: image_size — safe overstatement (actual < 16 KiB) */
    .quad   0                       /* 0x18: flags */
    .quad   0                       /* 0x20 */
    .quad   0                       /* 0x28 */
    .quad   0                       /* 0x30 */
    .word   0x644d5241              /* 0x38: magic "ARM\x64" */
    .word   0                       /* 0x3C */

    .section .text.dump, "ax"
dump_code:
    /* save the handoff registers before anything clobbers them */
    mov     x19, x0
    mov     x20, x1
    mov     x21, x2
    mov     x22, x3

    adr     x28, __dump_stack_top
    mov     sp, x28

    adr     x0, str_banner
    bl      uart_puts_z

    /* x0–x3 as received from the previous stage (PT-2 observable state) */
    adr     x0, str_x0
    bl      uart_puts_z
    mov     x20, x19
    bl      print_hex64
    adr     x0, str_crlf
    bl      uart_puts_z

    adr     x0, str_x1
    bl      uart_puts_z
    bl      print_hex64             /* x20 already holds x1 */
    adr     x0, str_crlf
    bl      uart_puts_z

    adr     x0, str_x2
    bl      uart_puts_z
    mov     x20, x21
    bl      print_hex64
    adr     x0, str_crlf
    bl      uart_puts_z

    adr     x0, str_x3
    bl      uart_puts_z
    mov     x20, x22
    bl      print_hex64
    adr     x0, str_crlf
    bl      uart_puts_z

    /* exception level: el=<digit> (CurrentEL >> 2) */
    adr     x0, str_el
    bl      uart_puts_z
    mrs     x23, CurrentEL
    lsr     x23, x23, #2
    and     x23, x23, #3
    add     x23, x23, #'0'
    mov     w13, w23
    bl      uart_putc
    adr     x0, str_crlf
    bl      uart_puts_z

    /* sctlr: read the register of the EL we are at (MMU/cache bits, PT-2) */
    adr     x0, str_sctlr
    bl      uart_puts_z
    mrs     x23, CurrentEL
    lsr     x23, x23, #2
    and     x23, x23, #3
    cmp     x23, #1
    b.ne    1f
    mrs     x20, sctlr_el1
    b       2f
1:  cmp     x23, #2
    b.ne    3f
    mrs     x20, sctlr_el2
    b       2f
3:  mov     x20, xzr
2:  bl      print_hex64
    adr     x0, str_crlf
    bl      uart_puts_z

    /* daif: interrupt mask state at entry (PT-2) */
    adr     x0, str_daif
    bl      uart_puts_z
    mrs     x20, daif
    bl      print_hex64
    adr     x0, str_crlf
    bl      uart_puts_z

    adr     x0, str_end
    bl      uart_puts_z

    /* park: the harness kills us once the end marker is seen */
4:  wfe
    b       4b

/*
 * print_hex64 — x20 → "0x" + 16 lowercase hex digits. Clobbers x9–x12,
 * calls uart_putc (which clobbers x13–x15). x19–x23 preserved.
 * LR (x30) is saved/restored: uart_putc is entered via bl, which clobbers
 * x30 — without the save, this ret would return into the middle of the
 * loop (found on the first QEMU run, P0-17).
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

/*
 * uart_putc — w13 = byte → PL011 DR. Base from the board profile
 * console.primary (UNVERIFIED until P0-09). Polls FR.TXFF (bit 5) only —
 * no UART configuration (INV-2: inherit, don't init).
 */
uart_putc:
    movz    x14, #0x900, lsl #16    /* 0x09000000 */
1:  ldr     w15, [x14, #0x18]       /* FR */
    tbnz    w15, #5, 1b
    str     w13, [x14, #0]          /* DR */
    ret

/* uart_puts_z — x0 = NUL-terminated string address (adr by the caller).
 * LR saved/restored like print_hex64: the bl uart_putc inside the loop
 * clobbers x30, and without the save this ret would resume AFTER the last
 * call and print memory until a NUL (found on the first QEMU run, P0-17). */
uart_puts_z:
    str     x30, [sp, #-16]!
    mov     x16, x0
1:  ldrb    w13, [x16], #1
    cbz     x13, 2f
    bl      uart_putc
    b       1b
2:  ldr     x30, [sp], #16
    ret

    .section .rodata.dump, "a"
str_banner: .asciz "GLB-DUMP v1\r\n"
str_x0:     .asciz "x0="
str_x1:     .asciz "x1="
str_x2:     .asciz "x2="
str_x3:     .asciz "x3="
str_el:     .asciz "el="
str_sctlr:  .asciz "sctlr="
str_daif:   .asciz "daif="
str_crlf:   .asciz "\r\n"
str_end:    .asciz "GLB-DUMP-END\r\n"
hex_table:  .ascii "0123456789abcdef"

/* The stack is reserved purely by the linker script (boards/qemu-virt-
   aarch64/dump.ld, content-backed __dump_stack_top) — no input section here,
   so nothing is orphaned and the label has exactly one definition. */
