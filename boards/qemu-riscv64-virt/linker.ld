/*
 * qemu-riscv64-virt linker script (docs/10-design-decisions.md, docs/04-development.md). Load base mirrors
 * profile.yaml entry.load_addr (UNVERIFIED until the first QEMU boot).
 * Passed to the linker by `cargo xtask build --device qemu-riscv64-virt`.
*/

ENTRY(_start)

MEMORY
{
    /* base/size mirror profile memory.ram minus a small firmware headroom —
 UNVERIFIED until measured */
    RAM (rwx) : ORIGIN = 0x80200000, LENGTH = 0x7e00000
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
