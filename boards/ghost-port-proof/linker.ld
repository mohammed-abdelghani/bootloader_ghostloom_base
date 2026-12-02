/* ghost-port-proof linker script — QEMU `raspi4b` (Raspberry Pi 4B).
   MEASURED values (QEMU 10.0.13 `info mtree`, INV-9): RAM is one
   contiguous region 0x00000000..0x7fffffff (2048 MiB, -m fixed).
   The payload loads at entry.load_addr inside that region; the BSP's
   machine FDT rides in `.machine_dtb` and is handed to `_entry` in x0
   by the EL3→EL1 boot stub (src/lib.rs).
   xtask passes -T boards/ghost-port-proof/linker.ld. */

ENTRY(gl_boot_stub)

MEMORY
{
    /* base/size mirror profile memory.ram: 0x0 + 2 GiB */
    RAM (rwx) : ORIGIN = 0x40080000, LENGTH = 0x3f000000
}

SECTIONS
{
    . = ORIGIN(RAM);
    __payload_start = .;

    .text : {
        /* BSP EL3→EL1 boot stub first: raspi4b -kernel enters at the load
           base (.text start), not necessarily e_entry — MEASURED. */
        KEEP(*(.text.el3boot))
        KEEP(*(.text.boot))
        *(.text .text.*)
    } > RAM

    .rodata : ALIGN(8) {
        *(.rodata .rodata.*)
    } > RAM

    /* BSP machine FDT (build.rs): the stub loads its address into x0. */
    .machine_dtb : ALIGN(8) {
        KEEP(*(.machine_dtb))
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
