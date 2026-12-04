/*
 * qemu-virt-aarch64 linker script (docs/04-development.md). The load address comes from
 * the board profile entry.load_addr; the QEMU virt common -kernel load
 * address 0x40080000 is UNVERIFIED until measured against QEMU's generated
 * DTB examples/profile-qemu-virt-aarch64.yaml).
 *
 * This script is passed to the linker by `cargo xtask build --board
 * qemu-virt-aarch64` (the linker script lives in the board directory,
 * docs/04-development.md).
*/

ENTRY(_entry)

MEMORY
{
    /* base/size mirror profile memory.ram — UNVERIFIED until measured */
    RAM (rwx) : ORIGIN = 0x40080000, LENGTH = 0x3f000000
}

SECTIONS
{
    . = ORIGIN(RAM);
    __payload_start = .;

    .text : {
        KEEP(*(.text.boot))
        *(.text .text.*)
    } > RAM

    .rodata : ALIGN(8) {
        *(.rodata .rodata.*)
    } > RAM

    .data : ALIGN(8) {
        *(.data .data.*)
    } > RAM

    .bss (NOLOAD) : ALIGN(8) {
        __bss_start = .;
        *(.bss .bss.*)
        *(COMMON)
        __bss_end = .;
    } > RAM

    __payload_end = .;

    /* stack grows down from the top of the payload region (1 MiB) */
    .stack (NOLOAD) : ALIGN(16) {
        . += 0x100000;
        __stack_top = .;
    } > RAM
}
