/*
 * conf-probe guest linker script for qemu-riscv64-virt (C-05/C-06).
 * ORIGIN must equal profile.yaml memory.image_addrs.kernel — the firmware
 * jumps to that address with a1 = prepared DTB (RISC-V boot contract).
 * Passed via `-C link-arg=-T…` by `cargo xtask conformance`.
 */

ENTRY(_start)

SECTIONS
{
    . = 0x84000000;               /* image_addrs.kernel — keep in sync */
    __image_base = .;

    /* header + entry code MUST be first: the flat .bin starts here */
    .text.entry : {
        *(.text.entry)
    } > RAM

    .text : {
        *(.text .text.*)
    } > RAM

    .rodata : ALIGN(8) {
        *(.rodata .rodata.*)
    } > RAM

    .data : ALIGN(8) {
        *(.data .data.*)
    } > RAM

    /* end of loadable image — referenced by the RISC-V Image header's
       image_size field (`__image_end - _start` in conf_probe_rv.S) */
    __image_end = .;

    .bss (NOLOAD) : ALIGN(16) {
        *(.bss .bss.*)
        *(COMMON)
    } > RAM
}

MEMORY
{
    RAM (rwx) : ORIGIN = 0x84000000, LENGTH = 0x400000
}
