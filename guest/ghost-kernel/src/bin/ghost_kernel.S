/*
 * ghost_kernel.S — entry trampoline for the ghost-kernel guest.
 *
 * Same contract as ghost_probe.S / qemu-dump: the 64-byte Linux arm64
 * Image header doubles as the entry code (`b` at offset 0), `_dump_entry`
 * is the linker ENTRY, and `__dump_stack_top` comes from dump.ld. After
 * switching to the file-backed stack we call the Rust `kmain` and park on
 * return. Everything else (console, driver, FS) is Rust.
 */

    .section .image.header, "ax"
    .global _dump_entry
_dump_entry:
    /* Linux arm64 Image header: 64 bytes, magic at 0x38 */
    b       gk_start                  /* 0x00: code0 */
    .word   0                         /* 0x04: code1 */
    .quad   0                         /* 0x08: text_offset = 0 */
    .quad   0x10000                   /* 0x10: image_size — safe overstatement */
    .quad   0                         /* 0x18: flags */
    .quad   0                         /* 0x20 */
    .quad   0                         /* 0x28 */
    .quad   0                         /* 0x30 */
    .word   0x644d5241                /* 0x38: magic "ARM\x64" */
    .word   0                         /* 0x3C */

    .section .text.gkentry, "ax"
    .global gk_start
gk_start:
    /* Dedicated 64 KiB kernel stack in .bss below. MUST be addressed
       PC-relative (adrp/add): the ELF links at 0x40000000 but the loader
       places the image at 0x4a000000, so any link-time absolute address
       (e.g. addr_of_mut! on a static) points 160 MiB low — inside the
       device firmware. That bug hung gl-fs's fmt path once the stack
       grew into firmware memory. */
    adrp    x0, kstack_end
    add     x0, x0, :lo12:kstack_end
    mov     sp, x0
    bl      kmain
    /* kmain returns only on failure — park fail-safe */
gk_park:
    wfe
    b       gk_park

    /* Dedicated 64 KiB kernel stack — orphan .bss, addressed PC-relative
       only (see gk_start comment). `kstack_end` is the 16-aligned top. */
    .section .bss
    .balign 16
    .globl  kstack_buf
kstack_buf:
    .space  65536
    .globl  kstack_end
kstack_end:
