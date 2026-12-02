/*
 * arch/aarch64/el2_vectors.S — EL2 exception vectors for the G3/GRM
 * stage-2 path (docs/06 §4). All 16 slots branch to one handler that
 * dumps ESR_EL2/ELR_EL2/FAR_EL2 as hex to the board UART and parks —
 * a stage-2 fault must never fall into the VBAR=0 crash loop again.
 *
 * VBAR_EL2 is installed by gl_runtime::stage2_qemu before HCR_EL2.VM is
 * enabled; the UART base comes from the Rust global `gl_el2_uart_base`
 * (QEMU virt PL011 = 0x09000000; real boards set their own).
 *
 * Runs at EL2h on SP_EL2 (exceptions to EL2 always select SP_EL2).
 * NOTE: no `bl` inside the print helpers — a nested `bl` would clobber
 * x30 and turn `ret` into a runaway jump (measured on QEMU). UART writes
 * are inlined via the PUTC macro instead.
 */

    .macro PUTC char_reg
    ldr     x0, =gl_el2_uart_base
    ldr     x0, [x0]
    add     x1, x0, #0x18        /* FR: TXFF = bit 5 */
990:    ldr     w2, [x1]
    tbnz    w2, #5, 990b
    strb    \char_reg, [x0]
    .endm

    .section .text.el2vec
    .p2align 11                   /* VBAR_EL2 alignment = 2 KiB */
    .global gl_el2_vectors
    .type gl_el2_vectors, %function
gl_el2_vectors:
    .rept 16
    b   gl_el2_common
    .space 124                    /* pad each slot to 0x80 bytes */
    .endr
    .size gl_el2_vectors, .-gl_el2_vectors

    .global gl_el2_common
gl_el2_common:
    mrs     x20, esr_el2
    mrs     x21, elr_el2
    mrs     x22, far_el2
    adr     x13, Lmsg_esr
    bl      gl_el2_puts
    mov     x9, x20
    bl      gl_el2_puthex
    adr     x13, Lnl
    bl      gl_el2_puts
    adr     x13, Lmsg_elr
    bl      gl_el2_puts
    mov     x9, x21
    bl      gl_el2_puthex
    adr     x13, Lnl
    bl      gl_el2_puts
    adr     x13, Lmsg_far
    bl      gl_el2_puts
    mov     x9, x22
    bl      gl_el2_puthex
    adr     x13, Lnl
    bl      gl_el2_puts
1:  wfi
    b       1b

/* x13 → NUL-terminated string; clobbers w14/w15/x0-x2. No inner `bl`. */
gl_el2_puts:
    ldrb    w14, [x13], #1
    cbz     w14, 2f
    PUTC    w14
    b       gl_el2_puts
2:  ret

/* x9 → exactly 16 hex digits; clobbers x14/x15/x0-x2. No inner `bl`. */
gl_el2_puthex:
    mov     x14, #60
1:  lsr     x15, x9, x14
    and     x15, x15, #0xf
    cmp     x15, #10
    b.lo    2f
    add     x15, x15, #39        /* 'a' - '0' */
2:  add     x15, x15, #'0'
    PUTC    w15
    subs    x14, x14, #4
    b.pl    1b
    ret

    .section .rodata.el2vec
Lmsg_esr:   .asciz "G3FLT esr="
Lmsg_elr:   .asciz " elr="
Lmsg_far:   .asciz " far="
Lnl:        .asciz "\r\n"
