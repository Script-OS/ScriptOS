# Formal C3 first-VU trap path. This is intentionally separate from the legacy dispatcher.
# sscratch contains the exact supervisor-owned kernel-stack top while VU is running.

    .section .text.formal_trap, "ax"
    .balign 4
    .option push
    .option norelax

    # Link-visible layout witnesses. These absolute symbols expose no runtime storage or
    # authority; the artifact gate uses them to bind the Rust-derived offsets to each direct
    # PC-relative field address below.
    .globl FORMAL_CURRENT_CONTEXT_OFFSET_ANCHOR
    .set FORMAL_CURRENT_CONTEXT_OFFSET_ANCHOR, {context_offset}
    .globl FORMAL_CURRENT_KERNEL_STACK_TOP_OFFSET_ANCHOR
    .set FORMAL_CURRENT_KERNEL_STACK_TOP_OFFSET_ANCHOR, {stack_top_offset}
    .globl FORMAL_KERNEL_IDLE_STACK_TOP_OFFSET_ANCHOR
    .set FORMAL_KERNEL_IDLE_STACK_TOP_OFFSET_ANCHOR, {idle_stack_top_offset}
    .globl FORMAL_TERMINAL_SCRATCH_OFFSET_ANCHOR
    .set FORMAL_TERMINAL_SCRATCH_OFFSET_ANCHOR, {terminal_scratch_offset}
    .globl FORMAL_TERMINAL_SCRATCH_STATE_OFFSET_ANCHOR
    .set FORMAL_TERMINAL_SCRATCH_STATE_OFFSET_ANCHOR, {terminal_scratch_state_offset}
    .globl FORMAL_TERMINAL_SCRATCH_BYTES_ANCHOR
    .set FORMAL_TERMINAL_SCRATCH_BYTES_ANCHOR, {terminal_scratch_bytes}
    .globl FORMAL_TERMINAL_SCRATCH_ALIGN_ANCHOR
    .set FORMAL_TERMINAL_SCRATCH_ALIGN_ANCHOR, {terminal_scratch_align}
    .globl FORMAL_TERMINAL_SCRATCH_ARMED_STATE_ANCHOR
    .set FORMAL_TERMINAL_SCRATCH_ARMED_STATE_ANCHOR, {terminal_scratch_armed_state}
    # These ABS witnesses describe the formal runtime profile only.  They are not
    # bootstrap inputs or runtime authority; the ELF gate uses them to distinguish
    # the per-Thread stack/token budget from the independent 64KiB bootstrap stack.
    .globl FORMAL_RUNTIME_KERNEL_STACK_BYTES_ANCHOR
    .set FORMAL_RUNTIME_KERNEL_STACK_BYTES_ANCHOR, {runtime_stack_bytes}
    .globl FORMAL_IPC_LIVE_TOKEN_LIMIT_BYTES_ANCHOR
    .set FORMAL_IPC_LIVE_TOKEN_LIMIT_BYTES_ANCHOR, {ipc_live_token_limit_bytes}
    .globl FORMAL_NON_IPC_STACK_RESERVE_BYTES_ANCHOR
    .set FORMAL_NON_IPC_STACK_RESERVE_BYTES_ANCHOR, {non_ipc_stack_reserve_bytes}
    .globl FORMAL_TERMINAL_PHASE_A_LIVE_TOKEN_BYTES_ANCHOR
    .set FORMAL_TERMINAL_PHASE_A_LIVE_TOKEN_BYTES_ANCHOR, {terminal_phase_a_live_token_bytes}
    .globl FORMAL_TERMINAL_PHASE_B_LIVE_TOKEN_BYTES_ANCHOR
    .set FORMAL_TERMINAL_PHASE_B_LIVE_TOKEN_BYTES_ANCHOR, {terminal_phase_b_live_token_bytes}

    .globl formal_trap_entry
    .globl formal_trap_entry_end
    .type formal_trap_entry, @function
formal_trap_entry:
    # While VU runs, sscratch contains only the supervisor-owned exact kernel-stack top.
    # uaccess uses the exact marker value 1. Test it before touching memory; the temporary
    # arithmetic is on sp itself so every user GPR remains intact on the normal path.
    csrrw   sp, sscratch, sp
    beqz    sp, .Lformal_resumable_idle_trap
    addi    sp, sp, -1
    beqz    sp, .Lformal_uaccess_fault
    addi    sp, sp, 1
    beqz    sp, .Lformal_trap_fail
    j       .Lformal_trap_normal

.Lformal_uaccess_fault:
    # Restore the exact marker before the second exchange. The first exchange made sp=1;
    # the probe made it zero only for this branch. No memory access occurs on this path.
    ori     sp, sp, 1
    # csrrw restores the outer kernel sp and deliberately leaves sscratch=1 as the shared
    # checker marker. The checker performs the cause/PC match, clears SUM/marker/SPIE, and
    # returns InvalidUserBuffer; all other faults use the artifact fatal hook.
    csrrw   sp, sscratch, sp
    j       __scriptos_uaccess_fault_check

.Lformal_resumable_idle_trap:
    # Resumable idle has no NativeTrapFrame: sscratch=0 makes the exchanged sp zero.  Use the
    # derived idle stack and admit only supervisor channel/timer/external interrupts. Rust validates the
    # exact dynamic SIE projection before clearing it and before consuming any authority.
    lla     sp, FORMAL_RUNTIME_STORAGE + {idle_stack_top_offset}
    csrr    t0, scause
    li      t1, 0x8000000000000001
    beq     t0, t1, .Lformal_resumable_idle_dispatch
    li      t1, 0x8000000000000005
    beq     t0, t1, .Lformal_resumable_idle_dispatch
    li      t1, 0x8000000000000009
    bne     t0, t1, .Lformal_trap_fail
.Lformal_resumable_idle_dispatch:
    call    formal_resumable_idle_trap_rust
    j       .Lformal_trap_fail

.Lformal_trap_normal:
    addi    sp, sp, -16
    sd      t0, 0(sp)
    csrr    t0, sscratch
    sd      t0, 8(sp)
    csrw    sscratch, zero

    csrr    t0, sstatus
    andi    t0, t0, 0x100
    bnez    t0, .Lformal_trap_fail
    lla     t0, FORMAL_RUNTIME_STORAGE + {stack_top_offset}
    ld      t0, 0(t0)
    addi    t0, t0, -16
    bne     sp, t0, .Lformal_trap_fail
    lla     t0, FORMAL_RUNTIME_STORAGE + {context_offset}
    ld      t0, 0(t0)
    beqz    t0, .Lformal_trap_fail
    andi    t0, t0, 7
    bnez    t0, .Lformal_trap_fail
    lla     t0, FORMAL_RUNTIME_STORAGE + {context_offset}
    ld      t0, 0(t0)

    sd      t1, {x6_offset}(t0)
    sd      t2, {x7_offset}(t0)
    ld      t1, 0(sp)
    sd      t1, {x5_offset}(t0)
    ld      t1, 8(sp)
    sd      t1, {x2_offset}(t0)
    sd      ra, {x1_offset}(t0)
    sd      gp, {x3_offset}(t0)
    sd      tp, {x4_offset}(t0)
    sd      s0, {x8_offset}(t0)
    sd      s1, {x9_offset}(t0)
    sd      a0, {x10_offset}(t0)
    sd      a1, {x11_offset}(t0)
    sd      a2, {x12_offset}(t0)
    sd      a3, {x13_offset}(t0)
    sd      a4, {x14_offset}(t0)
    sd      a5, {x15_offset}(t0)
    sd      a6, {x16_offset}(t0)
    sd      a7, {x17_offset}(t0)
    sd      s2, {x18_offset}(t0)
    sd      s3, {x19_offset}(t0)
    sd      s4, {x20_offset}(t0)
    sd      s5, {x21_offset}(t0)
    sd      s6, {x22_offset}(t0)
    sd      s7, {x23_offset}(t0)
    sd      s8, {x24_offset}(t0)
    sd      s9, {x25_offset}(t0)
    sd      s10, {x26_offset}(t0)
    sd      s11, {x27_offset}(t0)
    sd      t3, {x28_offset}(t0)
    sd      t4, {x29_offset}(t0)
    sd      t5, {x30_offset}(t0)
    sd      t6, {x31_offset}(t0)
    csrr    t1, sepc
    sd      t1, {sepc_offset}(t0)
    csrr    t1, scause
    sd      t1, {scause_offset}(t0)
    csrr    t1, stval
    sd      t1, {stval_offset}(t0)
    csrw    sscratch, zero
    # Trap hardware clears sstatus.SIE but retains sie.SEIE. Handler code executes only with all
    # sources masked; the restore leaf later projects the exact post-commit mask from Device truth.
    csrw    sie, zero
    csrr    t1, sstatus
    li      t2, 0x20
    not     t2, t2
    and     t1, t1, t2              # SPIE is cleared while terminal handler runs
    csrw    sstatus, t1

    # The sole publication truth supplies the Thread-owned kernel stack top.
    lla     t1, FORMAL_RUNTIME_STORAGE + {stack_top_offset}
    ld      sp, 0(t1)
    beqz    sp, .Lformal_trap_fail
    andi    t2, sp, 15
    bnez    t2, .Lformal_trap_fail
    call    formal_dispatch_entry
    j       .Lformal_trap_fail

    .size formal_trap_entry, .-formal_trap_entry
    .balign 4
formal_trap_entry_end:

    # Hardware-visible dispatcher entry. Rust function alignment follows the compiler's RVC
    # choices and therefore cannot satisfy the lifecycle gate by convention alone.
    .balign 4
    .globl formal_dispatch_entry
    .globl formal_dispatch_entry_end
    .type formal_dispatch_entry, @function
formal_dispatch_entry:
    call    formal_runtime_dispatch_rust
    j       .Lformal_trap_fail
    .size formal_dispatch_entry, .-formal_dispatch_entry
    .balign 4
formal_dispatch_entry_end:

    # Ordinary terminal continuation entry.  The only argument is the singleton scratch pointer;
    # all payload remains in-place and the first Rust instruction runs on the kernel idle stack.
    .balign 4
    .globl formal_terminal_entry
    .globl formal_terminal_entry_end
    .type formal_terminal_entry, @function
formal_terminal_entry:
    csrr    t0, sscratch
    bnez    t0, .Lformal_trap_fail
    csrw    sie, zero
    csrci   sstatus, 0x2
    csrr    t0, sstatus
    andi    t0, t0, 0x2
    bnez    t0, .Lformal_trap_fail
    lla     a0, FORMAL_RUNTIME_STORAGE + {terminal_scratch_offset}
    lla     t0, FORMAL_RUNTIME_STORAGE + {terminal_scratch_state_offset}
    lbu     t1, 0(t0)
    li      t0, {terminal_scratch_armed_state}
    bne     t1, t0, .Lformal_trap_fail
    lla     sp, FORMAL_RUNTIME_STORAGE + {idle_stack_top_offset}
    call    formal_terminal_continue_rust
    j       .Lformal_trap_fail
    .size formal_terminal_entry, .-formal_terminal_entry
formal_terminal_entry_end:

    # PM passes a transaction on its suspended source stack. Preserve a0; switch stacks
    # before any Rust commit and retain the source backing until the transaction is consumed.
    .balign 4
    .globl formal_pm_terminal_entry
    .globl formal_pm_terminal_entry_end
    .type formal_pm_terminal_entry, @function
formal_pm_terminal_entry:
    csrr    t0, sscratch
    bnez    t0, .Lformal_trap_fail
    csrw    sie, zero
    csrci   sstatus, 0x2
    csrr    t0, sstatus
    andi    t0, t0, 0x2
    bnez    t0, .Lformal_trap_fail
    beqz    a0, .Lformal_trap_fail
    andi    t0, a0, 15
    bnez    t0, .Lformal_trap_fail
    lla     sp, FORMAL_RUNTIME_STORAGE + {idle_stack_top_offset}
    call    formal_pm_terminal_continue_rust
    j       .Lformal_trap_fail
    .size formal_pm_terminal_entry, .-formal_pm_terminal_entry
    .balign 4
formal_pm_terminal_entry_end:

    .globl formal_restore_leaf
    .globl formal_restore_leaf_end
    .type formal_restore_leaf, @function
formal_restore_leaf:
    # a0 and all other user caller-saved registers are restored from the frame below, so this
    # short Rust projection cannot leak a kernel value into VU state.
    call    formal_active_sie_mask_rust
    csrw    sie, a0
    lla     t0, FORMAL_RUNTIME_STORAGE + {context_offset}
    ld      t0, 0(t0)
    beqz    t0, .Lformal_trap_fail
    # t0 currently holds frame; load sepc from the exact frame before final restore.
    ld      t1, {sepc_offset}(t0)
    csrw    sepc, t1
    csrr    t1, sstatus
    li      t2, 0x000c6702
    not     t2, t2
    and     t1, t1, t2
    ori     t1, t1, 0x20
    csrw    sstatus, t1
    lla     t1, FORMAL_RUNTIME_STORAGE + {stack_top_offset}
    ld      t1, 0(t1)
    beqz    t1, .Lformal_trap_fail
    andi    t2, t1, 15
    bnez    t2, .Lformal_trap_fail
    csrw    sscratch, t1
    ld      ra, {x1_offset}(t0)
    ld      sp, {x2_offset}(t0)
    ld      gp, {x3_offset}(t0)
    ld      tp, {x4_offset}(t0)
    ld      t1, {x6_offset}(t0)
    ld      t2, {x7_offset}(t0)
    ld      s0, {x8_offset}(t0)
    ld      s1, {x9_offset}(t0)
    ld      a0, {x10_offset}(t0)
    ld      a1, {x11_offset}(t0)
    ld      a2, {x12_offset}(t0)
    ld      a3, {x13_offset}(t0)
    ld      a4, {x14_offset}(t0)
    ld      a5, {x15_offset}(t0)
    ld      a6, {x16_offset}(t0)
    ld      a7, {x17_offset}(t0)
    ld      s2, {x18_offset}(t0)
    ld      s3, {x19_offset}(t0)
    ld      s4, {x20_offset}(t0)
    ld      s5, {x21_offset}(t0)
    ld      s6, {x22_offset}(t0)
    ld      s7, {x23_offset}(t0)
    ld      s8, {x24_offset}(t0)
    ld      s9, {x25_offset}(t0)
    ld      s10, {x26_offset}(t0)
    ld      s11, {x27_offset}(t0)
    ld      t3, {x28_offset}(t0)
    ld      t4, {x29_offset}(t0)
    ld      t5, {x30_offset}(t0)
    ld      t6, {x31_offset}(t0)
    .balign 4
    ld      t0, {x5_offset}(t0)      # x5/t0 last
    sret
    .size formal_restore_leaf, .-formal_restore_leaf
formal_restore_leaf_end:

    # Successful PM-fatal D90 continuation. This entry is deliberately distinct from resumable
    # idle: interrupts stay disabled and every committed root returns here to abandon its consumed
    # transaction frame before preparing the next root on a freshly reset kernel idle stack.
    .balign 4
    .globl formal_kernel_idle_entry
    .globl formal_kernel_idle_entry_end
    .type formal_kernel_idle_entry, @function
formal_kernel_idle_entry:
    csrw    sscratch, zero
    csrw    sie, zero
    csrci   sstatus, 0x2
.Lformal_kernel_exit_progress:
    lla     sp, FORMAL_RUNTIME_STORAGE + {idle_stack_top_offset}
    call    formal_progress_generation_exit_rust
    bnez    a0, .Lformal_kernel_exit_progress
.Lformal_kernel_idle_wait:
    wfi
    j       .Lformal_kernel_idle_wait
    .size formal_kernel_idle_entry, .-formal_kernel_idle_entry
    .balign 4
formal_kernel_idle_entry_end:

    # Resumable idle is a separate entry: timer interrupts are enabled and the idle trap branch
    # above is the only legal return path. It never reuses terminal idle's interrupts-off loop.
    .balign 4
    .globl formal_resumable_idle_entry
    .globl formal_resumable_idle_entry_end
    .type formal_resumable_idle_entry, @function
formal_resumable_idle_entry:
    csrw    sscratch, zero
    csrw    sie, zero
    csrci   sstatus, 0x2
    lla     sp, FORMAL_RUNTIME_STORAGE + {idle_stack_top_offset}
    call    formal_resumable_idle_arm_rust
    csrw    sie, a0
    csrsi   sstatus, 0x2
.Lformal_resumable_idle_wait:
    wfi
    j       .Lformal_resumable_idle_wait
    .size formal_resumable_idle_entry, .-formal_resumable_idle_entry
    .balign 4
formal_resumable_idle_entry_end:

.Lformal_trap_fail:
    j       .Lformal_trap_fail
    .option pop
