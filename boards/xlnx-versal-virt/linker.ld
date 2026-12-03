/*
 * xlnx-versal-virt linker script (docs/13 §6). ORIGIN mirrors the shared
 * guest-image window used across aarch64 boards — inside this machine's
 * RAM (0x0..0x80000000 at -m 2048M, MEASURED QEMU 10.0.13).
 *
 * ENTRY is `gl_boot_stub` (src/lib.rs): MEASURED on QEMU 10.0.13 the
 * xlnx-versal-virt -kernel path enters at EL3h with x0 = 0 — the BSP stub
 * drops to EL1h and hands the staged machine DTB (0x48000000) to `_entry`,
 * reproducing the qemu-virt-aarch64 ELF-path contract.
 */

ENTRY(gl_boot_stub)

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
        /* BSP EL3→EL1 boot stub first: owns the .text start so both the
           ELF e_entry and any load-base entry convention land here. */
        KEEP(*(.text.el3boot))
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
