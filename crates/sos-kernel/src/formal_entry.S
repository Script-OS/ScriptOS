# ScriptOS formal SoS v1 position-independent VS-Bare entry.
# Gate-2 linker layout keeps each writable load page-disjoint from the preceding read-only load.
#
# The first block validates every integer register that D126 requires to be zero before using any
# of them as scratch. sp and a0..a7 are the only nonzero entry registers. The snapshot below is an
# internal Rust-call boundary, not a second machine ABI and not an extension descriptor.

    .section .text.formal_entry, "ax"
    .balign 4
    .option push
    .option norelax

    .globl _start
    .globl __formal_image_start
    .hidden __formal_image_start
__formal_image_start:
    .globl __formal_rela_dyn_start
    .hidden __formal_rela_dyn_start
    .globl __formal_rela_dyn_end
    .hidden __formal_rela_dyn_end
    .globl __formal_got_start
    .hidden __formal_got_start
    .globl __formal_got_end
    .hidden __formal_got_end
    .globl __formal_data_start
    .hidden __formal_data_start
    .globl __formal_data_end
    .hidden __formal_data_end
    .globl __formal_image_end
    .hidden __formal_image_end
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
    bnez    t1, .Lformal_entry_fail
    csrr    t1, sstatus
    sd      t1, {status_offset}(sp)
    # RV64 UXL may be read-only 2; reject every deviation from the exact v1 status.
    li      t2, {entry_vsstatus}
    bne     t1, t2, .Lformal_entry_fail
    csrr    t1, sie
    sd      t1, {sie_offset}(sp)
    bnez    t1, .Lformal_entry_fail
    csrr    t1, stvec
    sd      t1, {stvec_offset}(sp)
    bnez    t1, .Lformal_entry_fail
    csrr    t1, sscratch
    sd      t1, {sscratch_offset}(sp)
    bnez    t1, .Lformal_entry_fail

    # Validate the complete sealed RELA table before writing any target. The linker bounds are
    # PC-relative labels, so this path does not depend on gp, Rust statics, or a dynamic loader.
    # Pass two is intentionally infallible: pass one proves every add and target before a store.
    lla     t1, __formal_rela_dyn_start
    lla     t2, __formal_rela_dyn_end
    lla     t3, _start
    lla     s2, __formal_got_start
    lla     s3, __formal_got_end
    lla     s4, __formal_data_start
    lla     s5, __formal_data_end
    lla     s6, __formal_image_start
    lla     s7, __formal_image_end
    andi    a0, t1, 7
    bnez    a0, .Lformal_entry_fail
    andi    a0, t2, 7
    bnez    a0, .Lformal_entry_fail
    andi    a0, s2, 7
    bnez    a0, .Lformal_entry_fail
    andi    a0, s3, 7
    bnez    a0, .Lformal_entry_fail
    andi    a0, s4, 7
    bnez    a0, .Lformal_entry_fail
    andi    a0, s5, 7
    bnez    a0, .Lformal_entry_fail
    andi    a0, s6, 7
    bnez    a0, .Lformal_entry_fail
    andi    a0, s7, 7
    bnez    a0, .Lformal_entry_fail
    bltu    t2, t1, .Lformal_entry_fail
    bltu    t1, s6, .Lformal_entry_fail
    bltu    s7, t2, .Lformal_entry_fail
    bltu    s3, s2, .Lformal_entry_fail
    bltu    s5, s4, .Lformal_entry_fail
    bltu    s7, s6, .Lformal_entry_fail
    bltu    s2, s6, .Lformal_entry_fail
    bltu    s3, s2, .Lformal_entry_fail
    bltu    s7, s3, .Lformal_entry_fail
    bltu    s4, s6, .Lformal_entry_fail
    bltu    s5, s4, .Lformal_entry_fail
    bltu    s7, s5, .Lformal_entry_fail
    li      s0, 0
    li      s1, 0
    li      s8, 0
.Lformal_rela_validate:
    beq     t1, t2, .Lformal_rela_apply_init
    sub     a0, t2, t1
    li      a1, 24
    bltu    a0, a1, .Lformal_entry_fail
    li      a1, 4096
    bgeu    s8, a1, .Lformal_entry_fail
    ld      t4, 0(t1)                 # r_offset
    ld      t5, 8(t1)                 # r_info
    ld      t6, 16(t1)                # r_addend
    andi    a0, t4, 7
    bnez    a0, .Lformal_entry_fail
    beqz    s1, .Lformal_rela_first
    bleu    t4, s0, .Lformal_entry_fail
.Lformal_rela_first:
    mv      s0, t4
    li      s1, 1

    srli    a0, t5, 32                # symbol index must be zero
    bnez    a0, .Lformal_entry_fail
    slli    a0, t5, 32                # retain only relocation type
    srli    a0, a0, 32
    li      a1, 3                      # R_RISCV_RELATIVE
    bne     a0, a1, .Lformal_entry_fail

    add     a0, t3, t4                 # runtime target = base + r_offset
    bltu    a0, t3, .Lformal_entry_fail
    beq     a0, s2, .Lformal_entry_fail  # .got[0] is inert metadata, never a relocation target
    bltu    a0, s2, .Lformal_rela_data_target
    bltu    a0, s3, .Lformal_rela_got_candidate
    j       .Lformal_rela_data_target
.Lformal_rela_got_candidate:
    addi    a1, a0, 8
    bltu    a1, a0, .Lformal_entry_fail
    bltu    s3, a1, .Lformal_rela_data_target
    j       .Lformal_rela_target_ok
.Lformal_rela_data_target:
    bltu    a0, s4, .Lformal_entry_fail
    bltu    a0, s5, .Lformal_rela_data_candidate
    j       .Lformal_entry_fail
.Lformal_rela_data_candidate:
    addi    a1, a0, 8
    bltu    a1, a0, .Lformal_entry_fail
    bltu    s5, a1, .Lformal_entry_fail
.Lformal_rela_target_ok:
    add     a1, t3, t6                 # runtime addend = base + r_addend
    bltu    a1, t3, .Lformal_entry_fail
    bltu    a1, s6, .Lformal_entry_fail
    bgeu    a1, s7, .Lformal_entry_fail
    addi    t1, t1, 24
    addi    s8, s8, 1
    j       .Lformal_rela_validate

.Lformal_rela_apply_init:
    lla     t1, __formal_rela_dyn_start
.Lformal_rela_apply:
    beq     t1, t2, .Lformal_rela_done
    ld      t4, 0(t1)                 # validated r_offset
    ld      t6, 16(t1)                # validated r_addend
    add     a0, t3, t4
    add     a1, t3, t6
    sd      a1, 0(a0)
    addi    t1, t1, 24
    j       .Lformal_rela_apply
    .Lformal_rela_done:
    fence   rw, rw

    # Carry the values proven by the assembly pass into Rust. Rust must not independently take
    # addresses of the linker bounds: that would create a second entry-time GOT bootstrap path.
    lla     t0, __formal_rela_dyn_start
    sd      t0, {rela_start_offset}(sp)
    sd      t2, {rela_end_offset}(sp)
    sd      s2, {got_start_offset}(sp)
    sd      s3, {got_end_offset}(sp)
    sd      s4, {data_start_offset}(sp)
    sd      s5, {data_end_offset}(sp)
    sd      s6, {image_start_offset}(sp)
    sd      s7, {image_end_offset}(sp)

    lla     t1, FORMAL_BOOTSTRAP_ROOT_FACT
    sd      t1, {fact_slot_offset}(sp)
    sd      zero, {reserved_offset}(sp)

    lla     gp, __global_pointer$
    mv      a0, sp
    call    formal_rust_entry

    .size _start, .-_start

    .globl formal_entry_fail
    .type formal_entry_fail, @function
formal_entry_fail:
.Lformal_entry_fail:
    j       .Lformal_entry_fail

    .size formal_entry_fail, .-formal_entry_fail
    .option pop

    .section .bss.formal_bootstrap_root_fact, "aw", @nobits
    .balign 16
    .globl FORMAL_BOOTSTRAP_ROOT_FACT
FORMAL_BOOTSTRAP_ROOT_FACT:
    .space {fact_slot_bytes}
