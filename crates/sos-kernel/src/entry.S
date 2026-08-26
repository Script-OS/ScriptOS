# ScriptOS sos-kernel 进入点与 VU/VS trap 入口（Task C1）。
#
# 运行形态（D29）：内核运行在 VS 模式（hivebase 的 guest），进程运行在 VU。
# trap 入口保存当前 Thread 的 TrapFrame（sscratch = 当前 frame 指针），在该
# Thread 独占的 kernel stack 上调用 Rust 分发；切换后按三个独立 current
# projections 恢复 TrapFrame、AddressSpace 与 kernel stack 并 sret 回 VU。
#
# TrapFrame 布局（与 proc.rs 编译期断言一致）：
#   frame->regs[x1]  @ 0x008
#   frame->regs[x31] @ 0x0F8
#   frame->sepc      @ 0x100
# satp 不属于 TrapFrame，只从 CURRENT_ADDRESS_SPACE_SATP 读取。

# Formal Native ABI 编译期常量。数值由 main.rs 的 global_asm `const` operand
# 直接取自 shared::kernel_abi；这里不允许写字面编号。当前只建立 Rust/assembly
# 单一来源，旧 dispatcher 完成纵向切换前不按这些 `.equ` 分发。
    .equ SOS_KERNEL_ABI_REVISION,        {sos_kernel_abi_revision}
    .equ SOS_NATIVE_TRAP_ABI,            {sos_native_trap_abi}
    .equ SOS_CALL_CAP_INVOKE,             {sos_call_cap_invoke}
    .equ SOS_CALL_WAIT_CONTROL,           {sos_call_wait_control}
    .equ SOS_CALL_CURRENT_EXECUTION,       {sos_call_current_execution}
    .equ SOS_HANDLE_SLOT_BITS,             {sos_handle_slot_bits}
    .equ SOS_HANDLE_GENERATION_BITS,       {sos_handle_generation_bits}
    .equ SOS_HANDLE_BOOT_MEMORY_HANDOFF,   {sos_handle_boot_memory_handoff}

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
# 内核 trap 入口（stvec 指向这里）只接受 VU 来源 trap。用户运行时 sscratch
# 是当前 TrapFrame 指针；进入内核并保存 frame 后立即清零 sscratch。因而：
# - sscratch = 对齐的 TrapFrame：来自 VU，保存完整整数 frame，切到
#   per-Thread kernel stack；
# - sscratch = 1：只允许 uaccess.S 的 exact faulting instruction 进入窄 fixup；
# - sscratch = 0：其它内核 trap 或错误重入，确定性 kernel_panic。
#
# 不再按 sepc 地址区间猜测来源，也不保留 from-S 恢复支路。内核态始终
# SIE=0；若该不变量失效，失败必须可见，不能在半保存状态继续执行。
# ---------------------------------------------------------------------------
    .balign 4
    .globl _kernel_trap
    .option push
    .option norelax
_kernel_trap:
    csrrw   t0, sscratch, t0    # t0 = 当前 TrapFrame，sscratch = 用户 t0
    addi    t0, t0, -1
    beqz    t0, _uaccess_fault_trap
    addi    t0, t0, 1
    beqz    t0, 3f

    # t1 必须在任何暂存使用之前保存；W2 曾因先覆盖 t1 导致用户循环状态损坏。
    sd      x6, 0x030(t0)

    # 保存用户整数寄存器（x0 恒 0 不保存；x6/t1 已保存）。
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
    sd      t1, 0x028(t0)        # 用户 t0

    csrr    t1, sepc
    sd      t1, 0x100(t0)        # frame->sepc
    csrw    sscratch, zero       # kernel-domain marker；嵌套 trap 必须 panic

    # SPIE 清零确保 handler 内 SBI 往返后内核态 SIE 仍为 0。
    li      t2, 0x20
    csrc    sstatus, t2

    # 切到当前 Thread 独占 kernel stack，调用 Rust 分发。
    la      t2, CURRENT_KERNEL_STACK_TOP
    ld      sp, 0(t2)
    beqz    sp, 3f
    csrr    a0, scause
    csrr    a1, sepc
    csrr    a2, stval
    call    kernel_trap_handle
    # 返回 0/1 都恢复 CURRENT_CTX 指向的 Thread。返回边界强制整数 execution
    # class：清 SPP/SIE/VS/FS/SUM/MXR，仅置 SPIE，sret 后 VU SIE=1。
    li      t2, 0xC6702         # SPP|SIE|VS|FS|SUM|MXR
    csrc    sstatus, t2
    li      t2, 0x20
    csrs    sstatus, t2

resume_proc:
    la      t0, CURRENT_CTX
    ld      t0, 0(t0)            # t0 = 当前 Thread TrapFrame
    ld      t1, 0x100(t0)
    csrw    sepc, t1
    la      t1, CURRENT_ADDRESS_SPACE_SATP
    ld      t1, 0(t1)
    csrw    satp, t1
    sfence.vma
    csrw    sscratch, t0         # user-domain marker + 下次 trap 的 frame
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
    ld      x5, 0x028(t0)        # 用户 t0 最后恢复（t0 作基址）
    sret
    .option pop

# 内核自身 trap / 错误重入：确定性诊断停机。
3:
    csrw    sscratch, zero
    la      sp, _stack_top
    csrr    a0, scause
    csrr    a1, sepc
    call    kernel_panic
    j       .

# ---------------------------------------------------------------------------
# 首次进入 Thread：Rust 已经通过 switch_to_thread 发布三个 current
# projections；复用唯一恢复尾段，不接受第二份 ctx 参数。
# ---------------------------------------------------------------------------
    .globl _enter_user
    .option push
    .option norelax
_enter_user:
    j       resume_proc
    .option pop

# ---------------------------------------------------------------------------
# kernel-owned idle context（docs/architecture/kernel/process-thread-and-scheduling.md §2.21.8，D102 首次落地）。ready queue 为空是事件驱动系统的正常状态：内核在提交
# 阻塞/轮转后发现无 Ready Thread 时，离开 trap 临界区（放弃被阻塞
# Thread 的 kernel stack--其 frame 已完整保存），切到本独立 idle 栈执行
# idle_main（WFI 等待定时器/外部中断唤醒）。禁止在 trap handler 内直接
# WFI：kernel domain sscratch=0，错误重入确定性 panic，且 indefinite 等待
# 不得钉住任一 Thread 的 kernel stack。
# ---------------------------------------------------------------------------
    .section .bss
    .balign 16
_idle_stack:
    .space 16384
    .globl _idle_stack_top
_idle_stack_top:

    .section .text.entry
    .globl _kernel_idle_enter
_kernel_idle_enter:
    la      sp, _idle_stack_top
    call    idle_main             # 不返回（有 Ready 时经 _enter_user 回用户态）
    j       3f                    # 防御：不可达
