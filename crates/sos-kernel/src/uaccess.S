# ScriptOS current-AddressSpace fault-safe uaccess leaf copy。
#
# a0 = kernel buffer pointer
# a1 = current user VA
# a2 = exact byte count
# a3 = direction（0: user -> kernel，1: kernel -> user）
# return a0 = 0 success / 1 user access fault
#
# 调用方已经用 CurrentUserRangePermit 证明完整 range。这里仍必须处理验证后
# 的同步 access/page fault，但不能把 kernel buffer fault 误报成用户错误：
# sscratch=1 只包围两个带全局 label 的用户访存指令，kernel 访存时恒为 0。

    .section .text.uaccess, "ax"
    .balign 4
    .option push
    .option norvc
    .option norelax

    .globl __scriptos_uaccess_copy
    .type __scriptos_uaccess_copy, @function
__scriptos_uaccess_copy:
    addi    sp, sp, -32
    csrr    t0, sepc
    sd      t0, 0(sp)
    csrr    t0, scause
    sd      t0, 8(sp)
    csrr    t0, stval
    sd      t0, 16(sp)
    beqz    a2, .Luaccess_invalid
    beqz    a3, .Luaccess_from_user
    li      t0, 1
    beq     a3, t0, .Luaccess_to_user
    j       .Luaccess_invalid

.Luaccess_from_user:
    li      t0, 0x40000         # sstatus.SUM
    csrs    sstatus, t0
.Luaccess_from_loop:
    li      t0, 1
    csrw    sscratch, t0
    .globl __scriptos_uaccess_load_byte
__scriptos_uaccess_load_byte:
    lbu     t1, 0(a1)
    csrw    sscratch, zero
    sb      t1, 0(a0)           # kernel fault remains fatal（marker 已清）
    addi    a0, a0, 1
    addi    a1, a1, 1
    addi    a2, a2, -1
    bnez    a2, .Luaccess_from_loop
    j       .Luaccess_success

.Luaccess_to_user:
    li      t0, 0x40000         # sstatus.SUM
    csrs    sstatus, t0
.Luaccess_to_loop:
    lbu     t1, 0(a0)           # kernel fault remains fatal（marker = 0）
    li      t0, 1
    csrw    sscratch, t0
    .globl __scriptos_uaccess_store_byte
__scriptos_uaccess_store_byte:
    sb      t1, 0(a1)
    csrw    sscratch, zero
    addi    a0, a0, 1
    addi    a1, a1, 1
    addi    a2, a2, -1
    bnez    a2, .Luaccess_to_loop

.Luaccess_success:
    csrw    sscratch, zero
    li      t0, 0x40000
    csrc    sstatus, t0
    li      a0, 0
    j       .Luaccess_restore_outer

    # entry.S 的窄 handler 只会把 exact 用户访存 fault 重定向到这里。
    .globl __scriptos_uaccess_fault_resume
__scriptos_uaccess_fault_resume:
    csrw    sscratch, zero
    li      t0, 0x40000
    csrc    sstatus, t0
    li      t0, 0x20
    csrc    sstatus, t0       # keep the kernel-domain SPIE/SIE gate closed after sret
    li      a0, 1
    j       .Luaccess_restore_outer

.Luaccess_invalid:
    csrw    sscratch, zero
    li      a0, 1
    j       .Luaccess_restore_outer

.Luaccess_restore_outer:
    ld      t0, 0(sp)
    csrw    sepc, t0
    ld      t0, 8(sp)
    csrw    scause, t0
    ld      t0, 16(sp)
    csrw    stval, t0
    addi    sp, sp, 32
    ret
    .size __scriptos_uaccess_copy, .-__scriptos_uaccess_copy

    # entry.S 在任何用户 TrapFrame 保存前识别 exact sscratch=1 后跳到这里。
    # 此时外层 kernel stack/ra/sp 仍完整；t0/t1/a0/a1 都是 caller-saved，失败
    # 尾段只需保留 ra/sp 即可返回原 Rust 调用点。
    .globl _uaccess_fault_trap
    .globl __scriptos_uaccess_fault_check
    .type _uaccess_fault_trap, @function
_uaccess_fault_trap:
__scriptos_uaccess_fault_check:
    # Only a nested supervisor trap from this uaccess leaf may use the fixup path. A
    # user-domain trap must take the artifact fatal hook, never reinterpret user state here.
    csrr    t0, sstatus
    andi    t0, t0, 0x100         # sstatus.SPP
    beqz    t0, .Luaccess_unexpected_kernel_trap
    csrr    t0, scause
    li      t1, 5               # load access fault
    beq     t0, t1, .Luaccess_check_load_pc
    li      t1, 13              # load page fault
    beq     t0, t1, .Luaccess_check_load_pc
    li      t1, 7               # store/AMO access fault
    beq     t0, t1, .Luaccess_check_store_pc
    li      t1, 15              # store/AMO page fault
    beq     t0, t1, .Luaccess_check_store_pc
    j       .Luaccess_unexpected_kernel_trap

.Luaccess_check_load_pc:
    csrr    t0, sepc
    lla     t1, __scriptos_uaccess_load_byte
    bne     t0, t1, .Luaccess_unexpected_kernel_trap
    j       .Luaccess_recover

.Luaccess_check_store_pc:
    csrr    t0, sepc
    lla     t1, __scriptos_uaccess_store_byte
    bne     t0, t1, .Luaccess_unexpected_kernel_trap

.Luaccess_recover:
    lla     t0, __scriptos_uaccess_fault_resume
    csrw    sepc, t0
    csrw    sscratch, zero
    sret

.Luaccess_unexpected_kernel_trap:
    csrw    sscratch, zero
    csrr    a0, scause
    csrr    a1, sepc
    j       uaccess_fatal_hook
    .size _uaccess_fault_trap, .-_uaccess_fault_trap

    .option pop
