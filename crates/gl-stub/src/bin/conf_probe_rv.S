/*
 * conf_probe_rv.S — entry trampoline + RISC-V Linux Image header for the
 * conformance guest on riscv64 (C-05/C-06, Device B).
 *
 * Header layout follows the public RISC-V boot image header v0.2
 * (arch/riscv/include/asm/image.h): code0 jumps over the 64-byte header,
 * text_offset/image_size/flags little-endian, magic "RISCV\0\0\0" @0x30,
 * magic2 "RSC\x05" @0x38 — the offset gl-loader::parse_image checks.
 *
 * Handoff contract (our S-mode same-privilege jump): a0 = hartid (0),
 * a1 = DTB.
 * The image is linked at the board's profile image_addrs.kernel, so all
 * addressing is absolute (medlow); `j`/`call` stay PC-relative anyway.
 */

    .section .text.entry, "ax"
    .globl  _start
_start:
    j       conf_hdr_end              /* code0: jump over the header */
    j       conf_hdr_end              /* code1: executable, same target */
    .balign 8
    .quad   0                         /* text_offset */
    .quad   __image_end - _start      /* image_size (linker-computed) */
    .quad   0                         /* flags: little-endian image */
    .word   0x00020000                /* version 0.2 */
    .word   0                         /* res1 */
    .quad   0                         /* res2 */
    .byte   'R','I','S','C','V',0,0,0  /* magic "RISCV\0\0\0" @0x30 */
    .word   0x05435352                /* magic2 "RSC\x05" @0x38 (LE) */
    .word   0                         /* res3 @0x3c */
conf_hdr_end:
    /* a1 = guest DTB per the handoff contract; a0 = hartid (ignored). */
    mv      s0, a1
    la      sp, conf_stack_end
    mv      a0, s0
    call    conf_kmain
conf_park:
    wfi
    j       conf_park

    .section .bss
    .balign 16
    .globl  conf_stack_buf
conf_stack_buf:
    .space  16384
    .globl  conf_stack_end
conf_stack_end:
