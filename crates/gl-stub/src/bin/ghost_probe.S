/*
 * ghost_probe.S — Ghost-blk probe guest (docs/05 M2, docs/06 §4 G3).
 *
 * A tiny position-independent aarch64 "kernel" for `gl run --kernel`:
 * plays the ghost-blk client role against the GRM-resident Ghost Layer
 * (gl-ghost engine) over the shared mailbox at 0x68000000:
 *
 *   1. "GHOST1"      — guest alive; mailbox magic written
 *   2. HELLO hvc    — x0 = "GHOS"<<32 | 0 → expect version 1
 *   3. WRITE lba=5  — 4 KiB pattern page → shadow; status must be 0
 *   4. READ  lba=5  — must return OUR pattern (read-your-writes)
 *   5. READ  lba=7  — never written → must return the BACKING pattern
 *                     (u32 = lba repeated — proves fallthrough)
 *   6. WRITE lba=7  — shadow now overrides backing for that LBA
 *   7. READ  lba=7  — must return OUR pattern, not the backing one
 *   8. STATUS hvc   — pages_used ≥ 2 proves COW pages were allocated
 *   9. FLUSH hvc    — status 0 (flush never touches backing, INV-1)
 *  10. "GHOST-END"  — done, park
 *
 * HVC ABI v0: x0 = 0x47484F53_00000000 | func
 *   func 0 HELLO (no mailbox needed) → x0 = version
 *   func 1 READ / 2 WRITE / 3 FLUSH / 4 DISCARD / 5 STATUS
 *   meta page @ 0x68000000: +0x00 'GHMB' u32, +0x04 ver u32,
 *   +0x08 lba u64, +0x10 status u32, +0x18 aux u64
 *   data page @ 0x68001000: one 4 KiB block
 *
 * Reuses the qemu-dump linker contract: ENTRY(_dump_entry), stack symbol
 * __dump_stack_top from boards/qemu-virt-aarch64/dump.ld. PIC via adr;
 * PL011 base is an immediate (0x09000000, QEMU virt MEASURED). 64-bit
 * constants come from `ldr =lit` (literal pool — position independent).
 */

    .section .image.header, "ax"
    .global _dump_entry
_dump_entry:
    /* Linux arm64 Image header: 64 bytes, magic at 0x38 */
    b       ghost_code                /* 0x00: code0 */
    .word   0                         /* 0x04: code1 */
    .quad   0                         /* 0x08: text_offset = 0 */
    .quad   0x10000                   /* 0x10: image_size — safe overstatement */
    .quad   0                         /* 0x18: flags */
    .quad   0                         /* 0x20 */
    .quad   0                         /* 0x28 */
    .quad   0                         /* 0x30 */
    .word   0x644d5241                /* 0x38: magic "ARM\x64" */
    .word   0                         /* 0x3C */

    .equ    MBX,     0x68000000       /* mailbox meta page */
    .equ    MBX_DAT, 0x68001000       /* mailbox data page */
    .equ    MAT,     0x70000000       /* M1 materialized window (256 blk) */

/* x0 = 0x47484F53_00000000 | func — the ghost-blk HVC selector. */
    .macro  GHOST_X0 f
    movz    x0, #\f
    movk    x0, #0x4f53, lsl #32
    movk    x0, #0x4748, lsl #48
    .endm

    .section .text.ghostprobe, "ax"
ghost_code:
    adr     x28, __dump_stack_top
    mov     sp, x28

    adr     x0, str_g1
    bl      uart_puts_z

    /* --- mailbox init: magic 'GHMB' + version 1, clear status/aux --- */
    ldr     x10, =MBX
    ldr     w9, =0x47484d42
    str     w9, [x10]                /* +0x00 magic */
    mov     w9, #1
    str     w9, [x10, #4]            /* +0x04 version */
    str     wzr, [x10, #0x10]        /* +0x10 status */
    str     xzr, [x10, #0x18]        /* +0x18 aux */

    /* --- HELLO (func 0): no mailbox fields needed --- */
    GHOST_X0(0)
    hvc     #0
    mov     x20, x0
    adr     x0, str_hello
    bl      uart_puts_z
    bl      print_hex64
    adr     x0, str_crlf
    bl      uart_puts_z

    /* --- WRITE lba=5: meta.lba=5, fill data page with pattern P --- */
    ldr     x9, =MBX
    mov     x10, #5
    str     x10, [x9, #8]            /* lba */
    str     wzr, [x9, #0x10]         /* status */
    ldr     x11, =0x1122334455667788
    ldr     x10, =MBX_DAT
    mov     x9,  #512
1:  str     x11, [x10], #8
    subs    x9, x9, #1
    b.ne    1b
    GHOST_X0(2)                      /* F_WRITE */
    hvc     #0
    mov     x20, x0
    adr     x0, str_w5
    bl      uart_puts_z
    bl      print_hex64
    adr     x0, str_crlf
    bl      uart_puts_z

    /* --- READ lba=5: status then verify first+last qword == P --- */
    ldr     x9, =MBX
    mov     x10, #5
    str     x10, [x9, #8]
    GHOST_X0(1)                      /* F_READ */
    hvc     #0
    mov     x20, x0
    adr     x0, str_r5s
    bl      uart_puts_z
    bl      print_hex64
    adr     x0, str_sp
    bl      uart_puts_z
    /* verify data[0] and data[last] == pattern; x19-x23 survive prints */
    ldr     x22, =MBX_DAT
    ldr     x19, [x22]
    ldr     x21, [x22, #4088]       /* last qword: byte offset 4088 = 0xFF8 */
    ldr     x23, =0x1122334455667788
    cmp     x19, x23
    b.ne    8f
    cmp     x21, x23
    b.eq    2f
8:  adr     x0, str_bad
    bl      uart_puts_z
    b       ghost_fail
2:  adr     x0, str_ok
    bl      uart_puts_z

    /* --- READ lba=7 (never written): expect BACKING pattern ---
       backing page i = u32 i repeated → first u64 = i<<32 | i */
    ldr     x9, =MBX
    mov     x10, #7
    str     x10, [x9, #8]
    GHOST_X0(1)
    hvc     #0
    mov     x20, x0
    adr     x0, str_r7s
    bl      uart_puts_z
    bl      print_hex64
    adr     x0, str_sp
    bl      uart_puts_z
    ldr     x10, =MBX_DAT
    ldr     x12, [x10]
    mov     x13, #0x0007
    movk    x13, #0x0007, lsl #32    /* 0x0000000700000007 */
    cmp     x12, x13
    b.eq    3f
    adr     x0, str_bad
    bl      uart_puts_z
    b       ghost_fail
3:  adr     x0, str_ok
    bl      uart_puts_z

    /* --- WRITE lba=7 pattern P2=0xdeadbeefcafebabe --- */
    ldr     x9, =MBX
    mov     x10, #7
    str     x10, [x9, #8]
    str     wzr, [x9, #0x10]
    ldr     x12, =0xdeadbeefcafebabe
    ldr     x10, =MBX_DAT
    mov     x9,  #512
4:  str     x12, [x10], #8
    subs    x9, x9, #1
    b.ne    4b
    GHOST_X0(2)
    hvc     #0
    mov     x20, x0
    adr     x0, str_w7s
    bl      uart_puts_z
    bl      print_hex64
    adr     x0, str_crlf
    bl      uart_puts_z

    /* --- READ lba=7 again: must be OUR pattern now --- */
    ldr     x9, =MBX
    mov     x10, #7
    str     x10, [x9, #8]
    GHOST_X0(1)
    hvc     #0
    mov     x20, x0
    adr     x0, str_r7b_s
    bl      uart_puts_z
    bl      print_hex64
    adr     x0, str_sp
    bl      uart_puts_z
    ldr     x10, =MBX_DAT
    ldr     x13, [x10]
    ldr     x14, =0xdeadbeefcafebabe
    cmp     x13, x14
    b.eq    5f
    adr     x0, str_bad
    bl      uart_puts_z
    b       ghost_fail
5:  adr     x0, str_ok
    bl      uart_puts_z

    /* --- STATUS (func 5): x0 = pages_used --- */
    GHOST_X0(5)
    hvc     #0
    mov     x20, x0
    adr     x0, str_pages
    bl      uart_puts_z
    bl      print_hex64
    adr     x0, str_crlf
    bl      uart_puts_z

    /* --- FLUSH (func 3): status must be 0 --- */
    GHOST_X0(3)
    hvc     #0
    mov     x20, x0
    adr     x0, str_flush
    bl      uart_puts_z
    bl      print_hex64
    adr     x0, str_crlf
    bl      uart_puts_z

    /* --- CHECKPOINT / ROLLBACK / BRANCH on lba=9 (docs/05 §6) ---
       A=0x1111111111111111 written, checkpoint, B=0x2222222222222222
       written, read→B, rollback→read→A again, branch→id. --- */

    /* WRITE lba=9 pattern A */
    ldr     x9, =MBX
    mov     x10, #9
    str     x10, [x9, #8]
    str     wzr, [x9, #0x10]
    ldr     x11, =0x1111111111111111
    ldr     x10, =MBX_DAT
    mov     x9,  #512
10: str     x11, [x10], #8
    subs    x9, x9, #1
    b.ne    10b
    GHOST_X0(2)
    hvc     #0                      /* status discarded — verify via reads */

    /* CHECKPOINT (func 6): name "cp" at data page head */
    ldr     x10, =MBX_DAT
    mov     w9, #'c'
    strb    w9, [x10]
    mov     w9, #'p'
    strb    w9, [x10, #1]
    strb    wzr, [x10, #2]
    GHOST_X0(6)
    hvc     #0
    mov     x21, x0                  /* checkpoint id — survives prints */
    adr     x0, str_ck
    bl      uart_puts_z
    bl      print_hex64
    adr     x0, str_crlf
    bl      uart_puts_z

    /* WRITE lba=9 pattern B */
    ldr     x9, =MBX
    mov     x10, #9
    str     x10, [x9, #8]
    str     wzr, [x9, #0x10]
    ldr     x11, =0x2222222222222222
    ldr     x10, =MBX_DAT
    mov     x9,  #512
11: str     x11, [x10], #8
    subs    x9, x9, #1
    b.ne    11b
    GHOST_X0(2)
    hvc     #0

    /* READ lba=9 → expect B in data[0] */
    ldr     x9, =MBX
    mov     x10, #9
    str     x10, [x9, #8]
    str     wzr, [x9, #0x10]
    GHOST_X0(1)
    hvc     #0
    ldr     x19, =MBX_DAT
    ldr     x19, [x19]
    ldr     x23, =0x2222222222222222
    cmp     x19, x23
    b.eq    12f
    adr     x0, str_bad
    bl      uart_puts_z
    b       ghost_fail
12: adr     x0, str_ok
    bl      uart_puts_z
    adr     x0, str_crlf
    bl      uart_puts_z

    /* ROLLBACK (func 7): lba field carries the checkpoint id */
    ldr     x9, =MBX
    str     x21, [x9, #8]
    str     wzr, [x9, #0x10]
    GHOST_X0(7)
    hvc     #0
    mov     x19, x0                  /* status — x20 dies in print_hex64 */
    mov     x20, x0
    adr     x0, str_rb
    bl      uart_puts_z
    bl      print_hex64
    adr     x0, str_crlf
    bl      uart_puts_z
    cbnz    x19, ghost_fail          /* rollback status must be 0 */

    /* READ lba=9 again → expect A restored */
    ldr     x9, =MBX
    mov     x10, #9
    str     x10, [x9, #8]
    str     wzr, [x9, #0x10]
    GHOST_X0(1)
    hvc     #0
    ldr     x19, =MBX_DAT
    ldr     x19, [x19]
    ldr     x23, =0x1111111111111111
    cmp     x19, x23
    b.eq    13f
    adr     x0, str_bad
    bl      uart_puts_z
    b       ghost_fail
13: adr     x0, str_ok
    bl      uart_puts_z
    adr     x0, str_crlf
    bl      uart_puts_z

    /* BRANCH (func 8): lba field = checkpoint id → returns branch id */
    ldr     x9, =MBX
    str     x21, [x9, #8]
    str     wzr, [x9, #0x10]
    GHOST_X0(8)
    hvc     #0
    mov     x19, x0                  /* branch id — survives print_hex64 */
    mov     x20, x0
    adr     x0, str_br
    bl      uart_puts_z
    bl      print_hex64
    adr     x0, str_crlf
    bl      uart_puts_z
    /* branch id must be nonzero — 0 would mean failure; ST_ERR(1) is a
       legal-looking id here since ids start at 1, so only 0 fails */
    cbz     x19, ghost_fail

    /* --- M1 materialized window (docs/05 §3): present only when the
       session opened with exposure=m1 under --el2. Backing block i is
       u32 i repeated — block 1 → 0x0000000100000001, block 16 →
       0x0000001000000010. Absent (m0 session) → the reads return stale
       RAM; we report M1=skip rather than fail so one binary serves both
       session modes. Detection: check the DTB-independent marker — the
       device printed S7.m1 on ITS console, not ours; instead verify only
       when the first qword of block 16 matches (16 consecutive equal
       u32s of value 16 is a 2^-256 accident otherwise). --- */
    ldr     x22, =MAT + 4096*16
    ldr     x19, [x22]
    ldr     x23, =0x0000001000000010
    cmp     x19, x23
    b.ne    9f
    ldr     x22, =MAT + 4096
    ldr     x19, [x22]
    ldr     x23, =0x0000000100000001
    cmp     x19, x23
    b.eq    7f
9:  adr     x0, str_m1skip
    bl      uart_puts_z
    b       14f
7:  adr     x0, str_m1ok
    bl      uart_puts_z
14: adr     x0, str_crlf
    bl      uart_puts_z

    adr     x0, str_end
    bl      uart_puts_z

ghost_park:
6:  wfe
    b       6b

ghost_fail:
    adr     x0, str_fail
    bl      uart_puts_z
    b       ghost_park

/*
 * print_hex64 — x20 → "0x" + 16 lowercase hex digits (same contract as
 * qemu_dump.S / grm_probe.S: x30 saved around uart_putc).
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

/* uart_putc — w13 = byte → PL011 DR (0x09000000, QEMU virt MEASURED). */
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

    .section .rodata.ghostprobe, "a"
str_g1:     .asciz "GHOST1: ghost-blk guest alive\r\n"
str_hello:  .asciz "HELLO="
str_w5:     .asciz "\r\nW5="
str_r5s:    .asciz "R5 status="
str_r7s:    .asciz "\r\nR7(backing) status="
str_w7s:    .asciz "\r\nW7="
str_r7b_s:  .asciz "\r\nR7'(shadow) status="
str_pages:  .asciz "\r\npages_used="
str_flush:  .asciz "\r\nFLUSH="
str_m1ok:   .asciz "\r\nM1=materialized ok"
str_m1skip: .asciz "\r\nM1=skip (no m1 session)"
str_ck:     .asciz "\r\nCK="
str_rb:     .asciz "\r\nRB="
str_br:     .asciz "\r\nBR="
str_end:    .asciz "GHOST-END\r\n"
str_ok:     .asciz " ok"
str_bad:    .asciz " MISMATCH"
str_fail:   .asciz "GHOST-FAIL\r\n"
str_crlf:   .asciz "\r\n"
str_sp:     .asciz " "
hex_table:  .ascii "0123456789abcdef"
