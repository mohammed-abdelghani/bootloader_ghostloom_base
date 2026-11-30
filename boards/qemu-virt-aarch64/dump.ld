/*
 * Linker script for the qemu-dump PT-8 test guest (docs/13 §6, P0-17).
 *
 * The dump is a tiny position-independent "kernel" used by `cargo xtask
 * qemu --stub`: booted directly AND passed through by the stub, then the two
 * console dumps are compared (docs/18 §5 PT-8, docs/14 §7).
 *
 * ORIGIN is the RAM base (0x40000000): the dump's Image header declares
 * text_offset = 0, so a protocol-honoring loader places it at a 2 MiB
 * aligned base with no offset — the stub copies it to the profile's
 * image_addrs.kernel (0x48000000) and it must run there unchanged (PIC).
 * UNVERIFIED until the first QEMU run (P0-09).
 */

ENTRY(_dump_entry)

MEMORY
{
    RAM (rwx) : ORIGIN = 0x40000000, LENGTH = 0x3f000000
}

SECTIONS
{
    . = ORIGIN(RAM);

    .image.header : {
        KEEP(*(.image.header))
    } > RAM

    .text : {
        KEEP(*(.text.dump))
        *(.text .text.*)
    } > RAM

    .rodata : ALIGN(8) {
        *(.rodata .rodata.*)
    } > RAM

    /* File-backed stack (8 KiB) — the dump has no BSS and no relocatable
       symbols, everything is adr-relative. The section size is 16-aligned
       by construction and the content anchor (BYTE) sits exactly at the
       top-of-stack label, so SP starts 16-aligned (AArch64 requirement —
       measured on the first QEMU run, P0-17) and the raw file ends there. */
    .dump_stack : ALIGN(16) {
        . = ALIGN(16);
        . += 0x2010;
        __dump_stack_top = .;
        BYTE(0);
    } > RAM
}
