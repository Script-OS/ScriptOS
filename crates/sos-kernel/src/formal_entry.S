# ScriptOS formal SoS v1 position-independent VS-Bare entry.
#
# The first block validates every integer register that D126 requires to be zero before using any
# of them as scratch. sp and a0..a7 are the only nonzero entry registers. The snapshot below is an
# internal Rust-call boundary, not a second machine ABI and not an extension descriptor.

    .section .text.formal_entry, "ax"
    .balign 4
    .option push
    .option norelax

    .globl _start
    .type _start, @function
_start:
    or      t0, t0, t1
    or      t0, t0, t2
    or      t0, t0, t3
    or      t0, t0, t4
    or      t0, t0, t5
    or      t0, t0, t6
    or      t0, t0, ra
    or      t0, t0, gp
    or      t0, t0, tp
    or      t0, t0, s0
    or      t0, t0, s1
    or      t0, t0, s2
    or      t0, t0, s3
    or      t0, t0, s4
    or      t0, t0, s5
    or      t0, t0, s6
    or      t0, t0, s7
    or      t0, t0, s8
    or      t0, t0, s9
    or      t0, t0, s10
    or      t0, t0, s11
    bnez    t0, .Lformal_entry_fail

    mv      t0, sp
    addi    sp, sp, -{snapshot_bytes}
    sd      a0, {words_offset}(sp)
    sd      a1, {words_offset}+8(sp)
    sd      a2, {words_offset}+16(sp)
    sd      a3, {words_offset}+24(sp)
    sd      a4, {words_offset}+32(sp)
    sd      a5, {words_offset}+40(sp)
    sd      a6, {words_offset}+48(sp)
    sd      a7, {words_offset}+56(sp)
    lla     t1, _start
    sd      t1, {pc_offset}(sp)
    sd      t0, {sp_offset}(sp)
    csrr    t1, satp
    sd      t1, {satp_offset}(sp)
    csrr    t1, sstatus
    sd      t1, {status_offset}(sp)
    csrr    t1, sie
    sd      t1, {sie_offset}(sp)
    csrr    t1, stvec
    sd      t1, {stvec_offset}(sp)
    csrr    t1, sscratch
    sd      t1, {sscratch_offset}(sp)
    lla     t1, FORMAL_BOOTSTRAP_ROOT_FACT
    sd      t1, {fact_slot_offset}(sp)
    sd      zero, {reserved_offset}(sp)

    lla     gp, __global_pointer$
    mv      a0, sp
    call    formal_rust_entry

    .globl formal_entry_fail
formal_entry_fail:
.Lformal_entry_fail:
    j       .Lformal_entry_fail

    .size _start, .-_start
    .option pop

    .section .bss.formal_bootstrap_root_fact, "aw", @nobits
    .balign 16
    .globl FORMAL_BOOTSTRAP_ROOT_FACT
FORMAL_BOOTSTRAP_ROOT_FACT:
    .space {fact_slot_bytes}
