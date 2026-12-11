# ScriptOS sos-kernel 启动入口、VU Trap 保存/恢复与最小 VU idle 桩。
#
# TrapFrame 布局（与 proc.rs 静态断言一致）：
#   frame->regs[x1..x31] @ 0x008..0x0F8
#   frame->sepc          @ 0x100

    .section .text.entry
    .globl _start
_start:
    .option push
    .option norelax
    la      gp, __global_pointer$
    la      sp, _stack_top
    la      t0, _bss_start
    la      t1, _bss_end
    .option pop
1:
    bge     t0, t1, 2f
    sd      zero, 0(t0)
    addi    t0, t0, 8
    j       1b
2:
    call    rust_main
    j       .

# ---------------------------------------------------------------------------
# VU -> VS Trap 入口：用户态运行时 sscratch 指向当前进程 TrapFrame；
# 进入内核后立即将 sscratch 清零作为内核域哨兵，若内核自身异常重入则确定性 panic。
# ---------------------------------------------------------------------------
    .balign 4
    .globl _kernel_trap
    .option push
    .option norelax
_kernel_trap:
    csrrw   t0, sscratch, t0
    beqz    t0, 3f

    sd      x6, 0x030(t0)
    sd      x1, 0x008(t0)
    sd      x2, 0x010(t0)
    sd      x3, 0x018(t0)
    sd      x4, 0x020(t0)
    sd      x7, 0x038(t0)
    sd      x8, 0x040(t0)
    sd      x9, 0x048(t0)
    sd      x10, 0x050(t0)
    sd      x11, 0x058(t0)
    sd      x12, 0x060(t0)
    sd      x13, 0x068(t0)
    sd      x14, 0x070(t0)
    sd      x15, 0x078(t0)
    sd      x16, 0x080(t0)
    sd      x17, 0x088(t0)
    sd      x18, 0x090(t0)
    sd      x19, 0x098(t0)
    sd      x20, 0x0A0(t0)
    sd      x21, 0x0A8(t0)
    sd      x22, 0x0B0(t0)
    sd      x23, 0x0B8(t0)
    sd      x24, 0x0C0(t0)
    sd      x25, 0x0C8(t0)
    sd      x26, 0x0D0(t0)
    sd      x27, 0x0D8(t0)
    sd      x28, 0x0E0(t0)
    sd      x29, 0x0E8(t0)
    sd      x30, 0x0F0(t0)
    sd      x31, 0x0F8(t0)
    csrr    t1, sscratch
    sd      t1, 0x028(t0)

    csrr    t1, sepc
    sd      t1, 0x100(t0)
    csrw    sscratch, zero

    # 清 SPIE，防止内核内 SBI ecall 返回后误开 SIE
    li      t2, 0x20
    csrc    sstatus, t2

    la      t2, CURRENT_KERNEL_STACK_TOP
    ld      sp, 0(t2)
    beqz    sp, 3f
    csrr    a0, scause
    csrr    a1, sepc
    csrr    a2, stval
    call    kernel_trap_handle

    # 返回 VU：清 SPP/SIE/VS/FS/SUM/MXR，置 SPIE
    li      t2, 0xC6702
    csrc    sstatus, t2
    li      t2, 0x20
    csrs    sstatus, t2

resume_proc:
    la      t0, CURRENT_CTX
    ld      t0, 0(t0)
    ld      t1, 0x100(t0)
    csrw    sepc, t1
    la      t1, CURRENT_ADDRESS_SPACE_SATP
    ld      t1, 0(t1)
    csrw    satp, t1
    sfence.vma
    csrw    sscratch, t0
    ld      x1, 0x008(t0)
    ld      x2, 0x010(t0)
    ld      x3, 0x018(t0)
    ld      x4, 0x020(t0)
    ld      x6, 0x030(t0)
    ld      x7, 0x038(t0)
    ld      x8, 0x040(t0)
    ld      x9, 0x048(t0)
    ld      x10, 0x050(t0)
    ld      x11, 0x058(t0)
    ld      x12, 0x060(t0)
    ld      x13, 0x068(t0)
    ld      x14, 0x070(t0)
    ld      x15, 0x078(t0)
    ld      x16, 0x080(t0)
    ld      x17, 0x088(t0)
    ld      x18, 0x090(t0)
    ld      x19, 0x098(t0)
    ld      x20, 0x0A0(t0)
    ld      x21, 0x0A8(t0)
    ld      x22, 0x0B0(t0)
    ld      x23, 0x0B8(t0)
    ld      x24, 0x0C0(t0)
    ld      x25, 0x0C8(t0)
    ld      x26, 0x0D0(t0)
    ld      x27, 0x0D8(t0)
    ld      x28, 0x0E0(t0)
    ld      x29, 0x0E8(t0)
    ld      x30, 0x0F0(t0)
    ld      x31, 0x0F8(t0)
    ld      x5, 0x028(t0)
    sret
    .option pop

3:
    csrw    sscratch, zero
    la      sp, _stack_top
    csrr    a0, scause
    csrr    a1, sepc
    call    kernel_panic
    j       .

    .globl _enter_user
    .option push
    .option norelax
_enter_user:
    j       resume_proc
    .option pop

# ---------------------------------------------------------------------------
# Slot 0（idle）最小位置无关 VU 循环：当全部用户进程都在等待 IPC 时承载 CPU 空转，
# 允许 VS 定时器中断与 HS Guest 轮转自然推进。
# ---------------------------------------------------------------------------
    .section .rodata
    .balign 4
    .globl _idle_user_start
_idle_user_start:
    li      a0, 50000000 # 5s 显式空闲等待（无其他更早睡眠进程时进入长周期 VS wfi，硬件中断瞬时唤醒）
    li      a7, 2        # SYSCALL_YIELD
    ecall
    j       _idle_user_start
    .globl _idle_user_end
_idle_user_end:
