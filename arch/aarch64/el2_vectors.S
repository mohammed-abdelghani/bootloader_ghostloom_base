/*
 * arch/aarch64/el2_vectors.S — EL2 exception vectors for the G3/GRM
 * stage-2 monitor (docs/06 §4). All 16 slots branch to one stub that
 * saves the interrupted context on the dedicated monitor stack
 * (GL_EL2_STACK, installed as SP_EL2 by stage2_qemu before the drop),
 * calls the Rust classifier `gl_grm_fault` (gl-runtime::grm_qemu), and
 * dispatches on its action:
 *
 *   0 RESUME — eret to ELR_EL2 unchanged
 *   1 SKIP   — ELR_EL2 += 4 (skip a denied store / HVC), eret
 *   2 PARK   — wfi forever (fail-safe, docs/06 §8)
 *
 * Frame layout (offsets in bytes, passed to Rust as x0):
 *   x0..x29 @ 0..232  (15 stp pairs)
 *   x30      @ 240
 *   esr_el2  @ 248    elr_el2 @ 256    far_el2 @ 264    spsr_el2 @ 272
 *   action   @ 280    (written by the stub after the Rust call)
 *
 * NOTE: gl_grm_fault is a normal Rust fn — `bl` is correct here; the
 * clobbered x30 is restored from the frame before dispatch. No other
 * calls may be made after the frame is torn down.
 */

    .section .text.el2vec
    .p2align 11                   /* VBAR_EL2 alignment = 2 KiB */
    .global gl_el2_vectors
    .type gl_el2_vectors, %function
gl_el2_vectors:
    .rept 16
    b   gl_el2_common
    .space 124                    /* pad each slot to 0x80 bytes */
    .endr
    .size gl_el2_vectors, .-gl_el2_vectors

    .global gl_el2_common
    .type gl_el2_common, %function
gl_el2_common:
    /* Save the interrupted context on SP_EL2 (monitor stack). */
    sub     sp, sp, #288
    stp     x0,  x1,  [sp, #0]
    stp     x2,  x3,  [sp, #16]
    stp     x4,  x5,  [sp, #32]
    stp     x6,  x7,  [sp, #48]
    stp     x8,  x9,  [sp, #64]
    stp     x10, x11, [sp, #80]
    stp     x12, x13, [sp, #96]
    stp     x14, x15, [sp, #112]
    stp     x16, x17, [sp, #128]
    stp     x18, x19, [sp, #144]
    stp     x20, x21, [sp, #160]
    stp     x22, x23, [sp, #176]
    stp     x24, x25, [sp, #192]
    stp     x26, x27, [sp, #208]
    stp     x28, x29, [sp, #224]
    str     x30, [sp, #240]
    mrs     x9, esr_el2
    str     x9, [sp, #248]
    mrs     x9, elr_el2
    str     x9, [sp, #256]
    mrs     x9, far_el2
    str     x9, [sp, #264]
    mrs     x9, spsr_el2
    str     x9, [sp, #272]
    /* Rust classifier: returns action in w0; may rewrite guest x0. */
    mov     x0, sp
    bl      gl_grm_fault
    /* Dispatch BEFORE restoring: x9/x10 are scratch here — every guest
       register is still live in the frame and gets restored below, so
       nothing the guest owned is clobbered (measured bug: using x9
       post-restore corrupted the guest's x9 across a skipped store). */
    mov     w9, w0                  /* action */
    cbz     w9, 1f                   /* RESUME: eret unchanged */
    cmp     w9, #1
    b.ne    3f                      /* PARK */
    /* SKIP: ELR += 4 while the frame (and sp) are still valid. */
    mrs     x10, elr_el2
    add     x10, x10, #4
    msr     elr_el2, x10
    isb
1:  /* Restore the interrupted context. */
    ldp     x0,  x1,  [sp, #0]
    ldp     x2,  x3,  [sp, #16]
    ldp     x4,  x5,  [sp, #32]
    ldp     x6,  x7,  [sp, #48]
    ldp     x8,  x9,  [sp, #64]
    ldp     x10, x11, [sp, #80]
    ldp     x12, x13, [sp, #96]
    ldp     x14, x15, [sp, #112]
    ldp     x16, x17, [sp, #128]
    ldp     x18, x19, [sp, #144]
    ldp     x20, x21, [sp, #160]
    ldp     x22, x23, [sp, #176]
    ldp     x24, x25, [sp, #192]
    ldp     x26, x27, [sp, #208]
    ldp     x28, x29, [sp, #224]
    ldr     x30, [sp, #240]
    add     sp, sp, #288
    isb
    eret
3:  /* PARK: fail-safe halt — the frame is abandoned on the monitor stack. */
    wfi
    b       3b
    .size gl_el2_common, .-gl_el2_common
