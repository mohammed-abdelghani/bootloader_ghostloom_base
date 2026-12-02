/*
 * conf_probe.S — entry trampoline for the conformance guest (C-05/C-06).
 *
 * Same contract as ghost_kernel.S / qemu_dump.S: the 64-byte Linux arm64
 * Image header doubles as entry code (`b` at offset 0), `_dump_entry` is
 * the linker ENTRY, stack is PC-relative .bss (position-independent — the
 * image runs wherever image_addrs.kernel placed it). x0 = guest DTB.
 */

    .section .image.header, "ax"
    .global _dump_entry
_dump_entry:
    b       conf_start                /* 0x00: code0 */
    .word   0                         /* 0x04: code1 */
    .quad   0                         /* 0x08: text_offset = 0 */
    .quad   0x10000                   /* 0x10: image_size — safe overstatement */
    .quad   0                         /* 0x18: flags */
    .quad   0                         /* 0x20 */
    .quad   0                         /* 0x28 */
    .quad   0                         /* 0x30 */
    .word   0x644d5241                /* 0x38: magic "ARM\x64" */
    .word   0                         /* 0x3C */

    .section .text.confentry, "ax"
    .global conf_start
conf_start:
    /* x0 = DTB pointer per the arm64 boot protocol — keep it for kmain. */
    mov     x19, x0
    adrp    x0, conf_stack_end
    add     x0, x0, :lo12:conf_stack_end
    mov     sp, x0
    mov     x0, x19
    bl      conf_kmain
conf_park:
    wfe
    b       conf_park

    .section .bss
    .balign 16
    .globl  conf_stack_buf
conf_stack_buf:
    .space  16384
    .globl  conf_stack_end
conf_stack_end:
