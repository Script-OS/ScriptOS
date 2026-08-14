# ScriptOS hivebase HS trap 入口/出口（Task B1，HS 模式）。
#
# 上下文布局契约（与 context.rs 的 GuestContext 一致，Rust 侧 offset_of! 静态断言守护）：
#   ctx->regs[x1]   @ 0x008
#   ctx->regs[x31]  @ 0x0F8
#   ctx->sepc       @ 0x100
#   ctx->vsstatus   @ 0x108
#   ctx->vsatp      @ 0x110
#   ctx->vstvec     @ 0x118   （F2：guest 可写 CSR，轮转按 guest 保存/恢复）
#   ctx->vsie       @ 0x120   （F2：同上）
#   ctx->vsscratch  @ 0x128   （F2：同上）
#
# HOST_FRAME（context.rs 的 #[no_mangle] static，17 字）：
#   sp, ra, gp, tp, s0..s11, sstatus
#
# sscratch 约定：非 0 = 当前 guest 上下文指针（进入 guest 前写入，终止路径清零）。
# 若 trap 落入本入口而 sscratch 为 0（HS 自身异常），走 hs_unexpected_trap 诊断停机。
#
# 寄存器使用顺序注意：t1 = x6（guest t1）、t0 = x5（guest t0）都必须在
# 作为暂存器使用之前完成保存；恢复时 x5 最后加载（t0 要作基址）。

    .section .text.hs_entry, "ax"

# ---------------------------------------------------------------------------
# HS trap 入口（stvec 指向这里）：所有已委派的 VS 来源 trap 落入。
# ---------------------------------------------------------------------------
    .balign 4
    .globl _hs_trap_entry
    .option push
    .option norelax
_hs_trap_entry:
    # 交换：t0 = sscratch（ctx 指针），sscratch = guest t0（暂存，稍后写入 ctx）
    csrrw   t0, sscratch, t0
    beqz    t0, 2f

    # 保存 guest 通用寄存器（x0 恒 0 不保存）
    sd      x1, 0x008(t0)
    sd      x2, 0x010(t0)
    sd      x3, 0x018(t0)
    sd      x4, 0x020(t0)
    sd      x6, 0x030(t0)      # guest t1：先保存，之后 t1 作暂存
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
    csrr    t1, sscratch        # t1 = guest t0
    sd      t1, 0x028(t0)

    # 保存 guest 控制寄存器（F2：vstvec/vsie/vsscratch 为 guest 可写 CSR，
    # 全 guest 共享——轮转按 guest 保存/恢复，见 context.rs 字段注释）
    csrr    t1, sepc
    sd      t1, 0x100(t0)
    csrr    t1, vsstatus
    sd      t1, 0x108(t0)
    csrr    t1, vsatp
    sd      t1, 0x110(t0)
    csrr    t1, vstvec
    sd      t1, 0x118(t0)
    csrr    t1, vsie
    sd      t1, 0x120(t0)
    csrr    t1, vsscratch
    sd      t1, 0x128(t0)

    # 恢复 HS 运行环境（host frame）
    la      t1, HOST_FRAME
    ld      sp, 0x000(t1)
    ld      ra, 0x008(t1)
    ld      gp, 0x010(t1)
    ld      tp, 0x018(t1)
    ld      s0, 0x020(t1)
    ld      s1, 0x028(t1)
    ld      s2, 0x030(t1)
    ld      s3, 0x038(t1)
    ld      s4, 0x040(t1)
    ld      s5, 0x048(t1)
    ld      s6, 0x050(t1)
    ld      s7, 0x058(t1)
    ld      s8, 0x060(t1)
    ld      s9, 0x068(t1)
    ld      s10, 0x070(t1)
    ld      s11, 0x078(t1)
    ld      t2, 0x080(t1)
    csrw    sstatus, t2
    # handler 运行期间清 SIE：host frame 保存的 sstatus 是 SIE=1 状态，
    # 若保持会使 STIP 等中断在 handler 内嵌套交付（sscratch 此时是 guest t0
    # 暂存，嵌套 trap 会破坏上下文）。resume 路径 sret 前会重新置
    # SPIE/SIE（SIE 由 sret 从 SPIE 恢复）。
    li      t2, 0x2
    csrc    sstatus, t2

    # Rust trap 分类：a0=ctx, a1=scause, a2=sepc, a3=stval, a4=htval
    mv      a0, t0
    csrr    a1, scause
    csrr    a2, sepc
    csrr    a3, stval
    csrr    a4, htval
    call    hs_trap_handle
    # a0 = 0 → 恢复 guest（sret 回 VS）；非 0 → 终止，返回 HS 运行循环
    bnez    a0, 1f
    j       resume_guest
1:
    csrw    sscratch, zero     # 之后 HS 自身异常可被确定性诊断（见 2:）
    la      t0, HOST_FRAME
    ld      ra, 0x008(t0)
    ret

# 恢复 guest 并 sret 回 VS：
# - hstatus.SPV=1 → 虚拟化 trap 出口（V=1）
# - sstatus.SPP=1 → sret 目标特权级 = S（配合 SPV=1 即 VS 模式）
#   注意：SPVP 不参与 sret（只影响 HLV/HLVX/HSV）；SPP 才是名义特权级来源
#   （特权规范 v1.12 + QEMU 11 helper_sret 实测，B1 平台事实②）。
#   用寄存器形式置位：csrsi 的立即数只有 5 位，SPP=bit8 放不下。
#
# 时序缺陷修复（C2 review，根因闭环 2026-08-13）：本处不得置 SIE=1——
# 0x122 的 SIE=1 会制造 sret 前约 28 条指令的中断窗口。S-timer 中断
# （STIP）若在该窗口 pending，HS trap 入口会把「resume 尾部的寄存器与
# HS PC（如 0x802010a2 处的 csrw sepc）」当作 guest 状态保存进
# GuestContext（V=0 陷阱 SPV←0、不做寄存器 swap），随后本函数重跑并用
# 被污染的 GuestContext sret——guest 以 HS 的寄存器残值进入 HS 代码段，
# 后续在 V=0 泄露态下经真实 sscratch 把 HS 状态写进 sos-kernel 的
# ProcessContext（实测指纹：P2.sepc=0x802010a2、P2.satp=vsstatus=
# 0x200000000、P2.state=vsatp 低字节=7、P2.regs[6]=0x122），resume_proc
# 以垃圾 sepc/satp sret 回 VU → G 阶段指令取指 fault（scause=20）。
# 修复：只置 SPP|SPIE=1（0x120），SIE 保持 0 直到 sret 完成
# （SIE←SPIE=1）——中断只能在 guest 运行期间（V=1）交付，HS trap 入口
# 此时保存的是真实的 guest 状态，路径正确；D30「HS 在 guest 运行期间
# 可收 STIP」不受影响（sret 后 SIE=1）。
resume_guest:
    la      t0, CURRENT_GUEST
    ld      t0, 0(t0)
    li      t1, 0x180           # hstatus.SPV(bit7) | hstatus.SPVP(bit8)
    csrw    hstatus, t1
    li      t1, 0x120           # sstatus：SPP(bit8)=1 进 VS、SPIE(bit5)=1、
    csrs    sstatus, t1         # SIE 保持 0（sret 后 SIE←SPIE=1，见上方根因注释）
    # 先用 t1 恢复控制寄存器（t1 = guest x6 尚未加载）
    ld      t1, 0x100(t0)
    csrw    sepc, t1
    ld      t1, 0x108(t0)
    csrw    vsstatus, t1
    ld      t1, 0x110(t0)
    csrw    vsatp, t1
    ld      t1, 0x118(t0)
    csrw    vstvec, t1
    ld      t1, 0x120(t0)
    csrw    vsie, t1
    ld      t1, 0x128(t0)
    csrw    vsscratch, t1
    csrw    sscratch, t0        # 下次 trap 需要 ctx 指针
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
    ld      x5, 0x028(t0)       # guest t0 最后恢复（t0 作基址）
    sret

# HS 自身异常（sscratch 未初始化）：确定性诊断停机
2:
    csrr    a0, scause
    csrr    a1, sepc
    call    hs_unexpected_trap
    j       .
    .option pop

# ---------------------------------------------------------------------------
# 进入 guest：Rust 调用 _enter_guest(ctx)（extern "C"，a0 = ctx），不返回
# （guest trap 由 _hs_trap_entry 接管；终止路径经 host frame 返回调用者）。
# ---------------------------------------------------------------------------
    .globl _enter_guest
    .option push
    .option norelax
_enter_guest:
    # 保存 HS 运行环境（host frame）
    la      t1, HOST_FRAME
    sd      sp, 0x000(t1)
    sd      ra, 0x008(t1)
    sd      gp, 0x010(t1)
    sd      tp, 0x018(t1)
    sd      s0, 0x020(t1)
    sd      s1, 0x028(t1)
    sd      s2, 0x030(t1)
    sd      s3, 0x038(t1)
    sd      s4, 0x040(t1)
    sd      s5, 0x048(t1)
    sd      s6, 0x050(t1)
    sd      s7, 0x058(t1)
    sd      s8, 0x060(t1)
    sd      s9, 0x068(t1)
    sd      s10, 0x070(t1)
    sd      s11, 0x078(t1)
    csrr    t2, sstatus
    sd      t2, 0x080(t1)

    # CURRENT_GUEST = ctx
    la      t1, CURRENT_GUEST
    sd      a0, 0(t1)

    # 恢复 guest 上下文（t0 = ctx 基址）
    mv      t0, a0
    li      t1, 0x180           # hstatus.SPV | hstatus.SPVP
    csrw    hstatus, t1
    li      t1, 0x120           # sstatus：SPP=1 进 VS、SPIE=1（SIE 保持 0：
    csrs    sstatus, t1         # sret 前屏蔽中断窗口，见 resume_guest 根因注释）
    ld      t1, 0x100(t0)
    csrw    sepc, t1
    ld      t1, 0x108(t0)
    csrw    vsstatus, t1
    ld      t1, 0x110(t0)
    csrw    vsatp, t1
    ld      t1, 0x118(t0)
    csrw    vstvec, t1
    ld      t1, 0x120(t0)
    csrw    vsie, t1
    ld      t1, 0x128(t0)
    csrw    vsscratch, t1
    csrw    sscratch, t0        # 下次 trap 需要 ctx 指针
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
    ld      x5, 0x028(t0)       # guest t0 最后恢复
    sret
    .option pop
