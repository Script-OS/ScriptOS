# ScriptOS sos-kernel 进入点与 VU/VS trap 入口（Task C1）。
#
# 运行形态（D29）：内核运行在 VS 模式（hivebase 的 guest），进程运行在 VU。
# trap 入口保存当前进程上下文（sscratch = 当前进程 ctx 指针），在内核栈上
# 调用 Rust 分发；切换后按 CURRENT_CTX 恢复新进程并 sret 回 VU。
#
# ProcessContext 布局（与 proc.rs 一致）：
#   ctx->regs[x1]  @ 0x008
#   ctx->regs[x31] @ 0x0F8
#   ctx->sepc      @ 0x100
#   ctx->satp      @ 0x108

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
# 内核 trap 入口（stvec 指向这里）：VU 来源 trap 与 VS 级定时器中断。
#
# 两种来源（按 sepc 地址区间区分，**不用 sstatus.SPP**——SPP 会被 HS trap
# 往返的 hypervisor 寄存器 swap 污染为脏值，不可依赖；实测 QEMU 11 中
# VSTI 在 VU 交付后 mstatus.SPP 仍为 1）：
# - sepc < 0x80000000（用户区）：保存当前进程上下文（sscratch = 当前进程
#   ctx 指针），handler 处理后 resume_proc 清 SPP 回 VU。
# - sepc >= 0x80000000（内核区）：内核态被中断/异常打断，不保存进程上下文
#   （外层 from-U trap 已保存），直接调 handler，返回后 sret 回 S 断点。
# 若 sscratch 未初始化（内核自身异常且无外层 trap）→ kernel_panic 诊断停机。
# **W2 修复（2026-08-17，coder 定位）**：进程 t1 的保存移到 sepc 暂存判定
# 之前（原实现先 csrr t1,sepc 覆盖 t1 再保存——FS-1 已入档的「内核 trap
# 入口先覆盖 t1 再保存」既存缺陷；VU 进程的 t1 在每次陷阱后变 0/1，
# 编译器把循环不变量放 t1 的代码被 VSTI 打断即用 0 值继续——W2 实测
# B workspace 的 store 的 FastCDC GEAR 表基址在 t1，VSTI 落入循环 →
# ld 0 → scause=13 sepc=0x40005774 stval=0 死亡）。
# ---------------------------------------------------------------------------
    .balign 4
    .globl _kernel_trap
    .option push
    .option norelax
_kernel_trap:
    csrrw   t0, sscratch, t0    # t0 = 当前进程 ctx，sscratch = 进程 t0
    beqz    t0, 3f

    # 进程 t1 先保存——修复 FS-1 已入档的既存缺陷（「内核 trap 入口先覆盖
    # t1 再保存」）：原实现先 csrr t1,sepc 覆盖 t1 再 sd 保存，VU 进程的
    # t1 在每次陷阱后变 0/1——编译器把循环不变量放 t1 的代码被 VSTI 打断
    # 即用 0 值继续（W2 实测：B workspace 的 store 的 FastCDC GEAR 表基址
    # 在 t1，VSTI 落入循环 → ld 0 → scause=13 sepc=0x40005774 stval=0
    # 死亡）。保存必须在任何 t1 暂存之前。from-S 路径（下方 sepc 判定）对
    # 本 ctx[x6] 的写入为内核 t1 残值——该路径按 C2 纪律不可达（内核态
    # SIE=0 屏蔽，仅纵深防御），外层 from-U 恢复路径不受影响。
    sd      x6, 0x030(t0)        # 进程 t1 先保存（t1 随后要作暂存）

    csrr    t1, sepc
    srli    t1, t1, 31         # sepc >= 0x80000000（内核区）→ 1；用户区 → 0
    bnez    t1, trap_from_s

    # 保存进程通用寄存器（x0 恒 0 不保存；x6/t1 已在上方保存）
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
    sd      t1, 0x028(t0)        # 进程 t0

    csrr    t1, sepc
    sd      t1, 0x100(t0)        # ctx->sepc
    csrr    t1, satp
    sd      t1, 0x108(t0)        # ctx->satp

    # 时序缺陷修复（C2 review 根因闭环 2026-08-13，纵深防御）：内核态全程
    # 屏蔽 VS 定时器中断。根因在 HS 侧（hivebase resume_guest 的 sret 前
    # SIE=1 窗口，见 hs_entry.S 根因注释），本侧屏蔽消除同一链条的第二环：
    # QEMU 11 的 VS↔HS 往返对 guest sstatus 有交换污染——trap 交付清 SIE
    # 但 SPIE 保持 1，handler 内任何 SBI ecall 往返后内核态 SIE 被恢复为
    # 1，VSTIP 一旦 pending 即在内核态交付（from-S 路径），打断 handler
    # 半成品并破坏其 t 寄存器临时值。这里清 SPIE=0：此后每次 HS 往返恢复
    # SIE←SPIE=0，内核态 SIE 恒 0，VSTI 只能等到 sret 回 VU 后交付
    # （from-U 路径，状态完整）。
    li      t2, 0x20
    csrc    sstatus, t2

    # 切到内核栈，调用 Rust 分发：a0=scause, a1=sepc, a2=stval
    la      sp, _stack_top
    csrr    a0, scause
    csrr    a1, sepc
    csrr    a2, stval
    call    kernel_trap_handle
    # 返回 0/1 都恢复 CURRENT_CTX 指向的进程（可能已被 handler 切换）。
    # sret 前最终 sstatus 显式写死（不依赖 HS 往返保留值）：
    #   SPP=0 回 VU；SIE=0 内核态不接中断；SPIE=1 → sret 后 VU 恢复 SIE=1。
    li      t2, 0x102           # SPP | SIE（csrc 立即数仅 5 位，寄存器形式）
    csrc    sstatus, t2
    li      t2, 0x20            # SPIE
    csrs    sstatus, t2

resume_proc:
    la      t0, CURRENT_CTX
    ld      t0, 0(t0)            # t0 = 当前进程 ctx
    ld      t1, 0x100(t0)
    csrw    sepc, t1
    ld      t1, 0x108(t0)
    csrw    satp, t1
    sfence.vma                   # satp 写后刷新（含同值写入）
    csrw    sscratch, t0         # 下次 trap 需要 ctx 指针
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
    ld      x5, 0x028(t0)        # 进程 t0 最后恢复（t0 作基址）
    sret
    .option pop

# 内核态（S）被 VS 级中断/异常打断：不交换 sscratch、不保存进程上下文
# （外层 from-U trap 已保存）；handler 处理后 sret 回 S 断点。
# 时序缺陷修复（C2 review 根因闭环 2026-08-13，纵深防御）：入口清
# SIE+SPIE——本路径内的任何 SBI ecall 往返后 SIE 保持 0（HS 往返按
# SIE←SPIE 恢复），sret 回内核断点后不被重入。VSTI 分支见 trap.rs：
# 内核态交付只应答定时器、不做轮转（防御，SIE 屏蔽后该分支不可达）。
trap_from_s:
    # 诊断：设内核栈（S 态被中断时 sp 是打断点的 sp，可能是进程 sp=0）
    la      sp, _stack_top
    li      t2, 0x22            # SIE | SPIE
    csrc    sstatus, t2
    csrr    a0, scause
    csrr    a1, sepc
    csrr    a2, stval
    call    kernel_trap_handle
    sret

# 内核自身 trap（sscratch 未初始化）：确定性诊断停机
3:
    la      sp, _stack_top
    csrr    a0, scause
    csrr    a1, sepc
    call    kernel_panic
    j       .

# ---------------------------------------------------------------------------
# 首次进入进程：Rust 调用 _enter_user(ctx)（extern "C"，a0 = ctx），不返回。
# 前置：sstatus.SPP=0（由 Rust 侧清）、SPIE=1（sret 恢复 SIE）。
# ---------------------------------------------------------------------------
    .globl _enter_user
    .option push
    .option norelax
_enter_user:
    la      t1, CURRENT_CTX
    sd      a0, 0(t1)
    mv      t0, a0
    ld      t1, 0x100(t0)
    csrw    sepc, t1
    ld      t1, 0x108(t0)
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
