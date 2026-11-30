/*
 * arch/aarch64/stub_tramp.S — GLB stub trampoline (docs/18 §2–5, P0-17).
 *
 * The stock bootloader loads this image as "the kernel" (it starts with a
 * valid arm64 Image header) and enters at its first byte. The trampoline:
 *   1. saves the handoff registers (PT-2),
 *   2. parks secondary cores + zeroes BSS + sets the stack (own state only),
 *   3. calls the Rust decision (`gl_stub_decide`: key window + placement),
 *   4. PassThrough → cleans the copied range to PoC (PT-4), restores x0–x3
 *      exactly as received, and branches to the kernel (same EL, MMU/cache
 *      state untouched — PT-2),
 *   5. GlbMode/Fatal → the Rust side printed its marker; park (fail-safe).
 *
 * Register-state assumptions (docs/20 §2): entered per the arm64 boot
 * protocol — x0 = DTB (physical), x1–x3 as handed over, interrupts masked,
 * MMU/D-cache state per protocol, other cores parked (docs/04 §2). Nothing
 * here enables the MMU, caches, or any peripheral (INV-2: inherit, don't
 * init). No allocator is ever linked (PT-1).
 *
 * Position independence: every image-relative access uses `adr` (PC-relative,
 * ±1 MiB), so the image runs wherever the bootloader loads the kernel field.
 * Constants like the UART base in qemu-dump.S are physical MMIO addresses,
 * not load addresses, and need no relocation.
 *
 * x19–x22 hold the handoff x0–x3 across the Rust call (callee-saved per the
 * Rust ABI); x23 holds the kernel target across the cache clean.
 */

    .section .image.header, "ax"
    .global _stub_entry
_stub_entry:
    /* Linux arm64 Image header (docs/04 §4.1): 64 bytes, magic at 0x38. */
    b       stub_code               /* 0x00: code0 — branch to the first byte of code */
    .word   0                       /* 0x04: code1 (unused) */
    .quad   0x80000                 /* 0x08: text_offset — board load address, UNVERIFIED until the QEMU run (P0-09) */
    .quad   0                       /* 0x10: image_size — patched by assemble-stub */
    .quad   0                       /* 0x18: flags */
    .quad   0                       /* 0x20: res2 */
    .quad   0                       /* 0x28: res3 */
    .quad   0                       /* 0x30: res4 */
    .word   0x644d5241              /* 0x38: magic "ARM\x64" */
    .word   0                       /* 0x3C: res5 */

    .section .image.target, "aw"
    .global __stub_target
__stub_target:
    .quad   0                       /* 0x40: kernel target — patched by assemble-stub (structural, CRC-free: PT-5) */
    .global __stub_kernel_size
__stub_kernel_size:
    .quad   0                       /* 0x48: kernel blob size — patched by assemble-stub */

    .section .text.stub, "ax"
stub_code:
    /* save the handoff registers before anything clobbers them (PT-2) */
    mov     x19, x0
    mov     x20, x1
    mov     x21, x2
    mov     x22, x3

    /* park secondary cores: only CPU0 proceeds (entry contract, docs/04 §2) */
    mrs     x1, mpidr_el1
    and     x1, x1, #0xff
    cmp     x1, #0
    b.eq    1f
2:  wfe
    b       2b
1:
    /* zero BSS via linker symbols (own state only — the guest is untouched) */
    adr     x0, __stub_bss_start
    adr     x1, __stub_bss_end
3:  cmp     x0, x1
    b.hs    4f
    str     xzr, [x0], #8
    b       3b
4:
    /* stack inside our own image (file-backed in stub.ld) */
    adr     x28, __stub_stack_top
    mov     sp, x28

    /* Rust decision: x0 = image base, x1 = config/blob start, x2 = &slot.
       Returns x0 = action (0 = PassThrough, 1 = GlbMode, 2 = fatal); for
       PassThrough the target address is written through x2. */
    adr     x0, __stub_image_start
    adr     x1, __stub_blob_start
    sub     sp, sp, #16
    mov     x2, sp
    bl      gl_stub_decide
    cbz     x0, 5f

    /* GlbMode / FatalHalt: the Rust side already printed its marker. Park
       fail-safe (INV-5): the stock bootloader is untouched, so hardware
       fastboot/recovery keys remain available. */
    add     sp, sp, #16
6:  wfe
    b       6b

5:  /* PassThrough (PT-2…PT-4) */
    ldr     x23, [sp]               /* kernel target from the stack slot */
    add     sp, sp, #16
    /* clean the copied range to PoC: [target, target + size) */
    mov     x0, x23
    adr     x1, __stub_kernel_size
    ldr     x1, [x1]
    bl      stub_clean_range_poc    /* clobbers x9–x15 only; x19–x23 callee-saved */
    /* restore the handoff registers exactly as received and jump. The
       same-EL branch leaves PSTATE (EL, DAIF, MMU, caches) untouched (PT-2). */
    mov     x0, x19
    mov     x1, x20
    mov     x2, x21
    mov     x3, x22
    br      x23

/*
 * stub_clean_range_poc — clean [x0, x0 + x1) to the point of coherency and
 * invalidate the I-cache (PT-4). Surgical: only the bytes we just copied
 * need coherency. With D-cache off at entry (boot protocol) the DC CVAC
 * loop is a no-op; with a cache-on previous stage it is required.
 * Clobbers x9–x15.
 */
stub_clean_range_poc:
    cbz     x1, 8f                  /* nothing copied — nothing to clean */
    mrs     x10, ctr_el0
    ubfx    x11, x10, #16, #4       /* CTR_EL0.DminLine: log2(words) */
    add     x11, x11, #2            /* → log2(bytes) */
    mov     x12, #1
    lsl     x12, x12, x11           /* cache line size in bytes */
    add     x13, x0, x1             /* end (exclusive) */
1:  cmp     x0, x13
    b.hs    2f
    dc      cvac, x0                /* clean by VA — the line containing x0 */
    add     x0, x0, x12
    b       1b
2:  dsb     sy
    ic      iallu                   /* copied bytes may be fetched as code */
    dsb     sy
    isb
8:  ret
