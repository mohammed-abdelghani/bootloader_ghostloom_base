/*
 * GLB stub linker script for qemu-virt-aarch64 (docs/13 §6, P0-17).
 *
 * The load address mirrors the payload linker.ld (RAM base 0x40000000 +
 * Image text_offset 0x80000 = 0x40080000) — UNVERIFIED until measured
 * against QEMU's Image handling (P0-09). The stub is PIC: its own sections
 * may land anywhere; only this ORIGIN must match where the loader places
 * the image, and it is patched as the header text_offset at build time.
 *
 * Section order is load-bearing (docs/18 §2 layout, gl-stub/src/layout.rs):
 *   header(64B) → target/size(16B) → code/rodata/data → bss → stack → blob.
 * The stack section is FILE-BACKED (BYTE trick) so that the appended config
 * + kernel blob (at __stub_blob_start = end of file) never lands where the
 * stack grows.
 */

ENTRY(_stub_entry)

MEMORY
{
    RAM (rwx) : ORIGIN = 0x40080000, LENGTH = 0x3f000000
}

SECTIONS
{
    . = ORIGIN(RAM);
    __stub_image_start = .;

    .image.header : {
        KEEP(*(.image.header))
    } > RAM

    .image.target : {
        KEEP(*(.image.target))
    } > RAM

    .text : {
        KEEP(*(.text.stub))
        *(.text .text.*)
    } > RAM

    .rodata : ALIGN(8) {
        *(.rodata .rodata.*)
    } > RAM

    .data : ALIGN(8) {
        *(.data .data.*)
    } > RAM

    .bss (NOLOAD) : ALIGN(8) {
        __stub_bss_start = .;
        *(.bss .bss.*)
        *(COMMON)
        __stub_bss_end = .;
    } > RAM

    /* File-backed stack (32 KiB): 16-aligned size, content anchor exactly at
       the top-of-stack label — SP starts 16-aligned (AArch64 requirement)
       and the appended config+blob (at __stub_blob_start = align8(end of
       file)) never collides with the stack. The explicit dot alignment is
       required: the section header's ALIGN(16) constrains the VMA but the
       dot after .bss is not necessarily 16-aligned (measured, P0-17). */
    .stub_stack : ALIGN(16) {
        . = ALIGN(16);
        . += 0x8010;
        __stub_stack_top = .;
        BYTE(0);
    } > RAM

    /* The assembler appends [config(64B)][kernel blob] exactly here:
       end-of-file == this address (QEMU maps the file contiguously). */
    __stub_blob_start = ALIGN(., 8);
}
