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
#   ctx->trap_priv  @ 0x130   （FIX-HS：陷阱来源特权 VU=0/VS=1，入口从 hstatus.SPVP
#                               保存，resume/_enter_guest 据此恢复 HS SPP）
#   ctx->vsepc      @ 0x138   （FIX-HS：guest 陷阱时的活动 sepc，入口从 vsepc 保存
#                               （swap 后 env->vsepc = 陷阱瞬间 guest 的活动 sepc），
#                               resume/_enter_guest 写回 vsepc）
#   ctx->host_hart  @ 0x140   （S2-2：进入本 guest 的宿主 hart。陷阱入口 tp
#                               是 guest x4，用本字段索引 HOST_FRAMES）
#
# HOST_FRAMES（context.rs 的 #[no_mangle] static，stride 256）：
#   每 hart 17 字：sp, ra, gp, tp, s0..s11, sstatus
# CURRENT_GUESTS（stride 8）：每 hart 当前 ctx 指针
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
    # FIX-HS：保存 guest 陷阱时的活动 sepc（V=1 陷阱的 swap 已把陷阱瞬间
    # guest 的活动 sepc 存入 env->vsepc——不是陷阱 PC，而是 guest 上一次
    # sret/csrw sepc 留下的值；见文件头根因注释）。
    csrr    t1, vsepc
    sd      t1, 0x138(t0)
    # FIX-HS：保存陷阱来源特权（hstatus.SPVP = 陷阱时的虚拟特权级 VU=0/VS=1；
    # 入口运行于 V=0，hstatus 为 HS 视角、未被 swap，SPVP 即本次陷阱来源）。
    csrr    t1, hstatus
    srli    t1, t1, 8
    andi    t1, t1, 1
    sd      t1, 0x130(t0)

    # 恢复 HS 运行环境（HOST_FRAMES[ctx->host_hart]）
    # 陷阱入口 tp 是 guest x4，必须从 ctx 取宿主 hart。
    ld      t2, 0x140(t0)
    la      t1, HOST_FRAMES
    slli    t2, t2, 8
    add     t1, t1, t2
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
    # a0 = 0 → 恢复 guest（sret 回 VS/VU——SPP 按陷阱来源恢复）；非 0 → 终止，返回 HS 运行循环
    bnez    a0, 1f
    j       resume_guest
1:
    csrw    sscratch, zero     # 之后 HS 自身异常可被确定性诊断（见 2:）
    la      t0, HOST_FRAMES    # tp 已从 host frame 恢复 = hartid
    slli    t1, tp, 8
    add     t0, t0, t1
    ld      ra, 0x008(t0)
    ret

# 恢复 guest 并 sret 回 VS/VU：
# - hstatus.SPV=1 → 虚拟化 trap 出口（V=1）
# - sstatus.SPP → sret 目标特权级（配合 SPV=1 即 VS/VU）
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
# 当时尚未拆分的 kernel execution record（历史实测指纹：P2.sepc=0x802010a2、P2.satp=vsstatus=
# 0x200000000、P2.state=vsatp 低字节=7、P2.regs[6]=0x122），resume_proc
# 以垃圾 sepc/satp sret 回 VU → G 阶段指令取指 fault（scause=20）。
# 修复：只置 SPIE=1，SIE 保持 0 直到 sret 完成（SIE←SPIE=1）——中断只能
# 在 guest 运行期间（V=1）交付，HS trap 入口此时保存的是真实的 guest 状态，
# 路径正确；D30「HS 在 guest 运行期间可收 STIP」不受影响（sret 后 SIE=1）。
#
# FIX-HS 根因修复（2026-08-16，flake 归零）：
# （一）SPP 必须跟随陷阱来源特权，不得无条件置 1。QEMU 11 平台事实
# （helper_sret 行级实证）：sret 的 prev_priv = HS 级 sstatus.SPP；而 STIP
# 在 V=1 交付时**不区分 VS/VU**（cpu_helper.c riscv_cpu_local_irq_pending：
# virt_enabled 时 hsie=1 无条件，门控 = HS 级 sie.STIE）——guest 运行在
# VU 时 STIP 照常直达 HS。旧实现强制 SPP=1 → 陷阱来自 VU 时 sret 把
# guest 落到 VS、PC=进程 VU PC、satp=进程根 → 内核以 S 特权执行用户代码
# （进程页 U=1，S 模式指令取指恒被拒）→ 第一条取指即 scause=0xc
# （sepc=0x400142c8/0x40000068 等实测指纹）或经数据指针跳转
# （0x85e00090 实测指纹）→ sos-kernel「PANIC: unhandled trap」。修复：
# 陷阱入口把 hstatus.SPVP（陷阱来源特权）保存进 ctx->trap_priv，
# resume/_enter_guest 以之恢复 HS SPP（VU 陷阱 → SPP=0 → sret 回 VU；
# VS 陷阱 → SPP=1 → sret 回 VS）。陷阱来源特权必须按 guest 落盘：轮转
# 循环在 _enter_guest 前运行另一 guest 时其陷阱/恢复会覆写全局
# hstatus.SPVP，无法跨轮转携带。注意不得以「保存的 vsstatus.SPP=0 且
# SIE=1」判别 VU——反例：B2 探针合法地以 VS+SIE=1+SPP=0 运行（fresh 上下文
# SPP=0 + 探针 csrsi SIE），其陷阱的 vsstatus.SPP=0 与 VU 陷阱同值
# （VERIFY 实测：误判把探针 sret 进 VU，boot 行仅打出首字节）。
# （二）vsepc 必须按 guest 保存/恢复（陷阱入口存 ctx->vsepc、两条 sret 尾
# 写回 vsepc，行级注释见下）。sret 的 swap（QEMU 11
# riscv_cpu_swap_hypervisor_regs V=0→V=1 方向）把 env->vsepc 装回活动 sepc：
# guest 眼中的 sepc 进入时刻 = 陷阱瞬间它自己留下的活动 sepc（上一次 sret/
# csrw sepc 的值，swap 在 V=1→V=0 方向把它存入 env->vsepc）。旧实现完全不
# 恢复 vsepc：该值跨 guest 轮转携带（B2 的 VS 级陷阱/死亡在 vsepc 留下其
# PC——实测 B2 探针 spin 0x85e00090）且经 trap-into-HS 往返自我永续（每次
# trap-into-HS 的 swap 把 stale 活动 sepc 存回 vsepc；VS 级陷阱 vsmode_exc
# 路径不 swap、不刷新 vsepc），内核侧消费 sepc 的 sret（trap_from_s 裸
# sret / 恢复路径）最终以残留值恢复 PC → 取指 fault。修复前取证（TRAP_RING
# 环形记录 + PANIC 签名触发 dump，零 console I/O）：B2 死亡 → A 再入后全部
# trap-into-HS 条目 vsepc=0x85e00090 恒定（含 set_timer ecall 0x85007632
# 与 PANIC 行 putchar 0x850077b2..），PANIC 指纹 scause=0xc,
# sepc=stval=0x85e00090, satp=0x85018。
# 注意不得用「ctx->sepc（陷阱 PC）」同步 vsepc——反例（实测指纹 scause=0xc,
# sepc=stval=0x85000134）：STIP 打断内核 resume_proc 中途（其 csrw sepc 已
# 执行、sret 未执行）时，guest 活动 sepc = resume_proc 刚写入的进程 PC
# （≠ 陷阱 PC 0x85000134）；若把 vsepc 覆写为陷阱 PC，内核续跑 resume_proc
# 的 sret 即把进程送上内核代码地址 0x85000134 → VU 取指 U=0 页 fault。
# 必须保存/恢复 sepc-at-trap 原值——与 QEMU swap 的 sepc/vsepc 成对语义
# 完全一致。
resume_guest:
    la      t0, CURRENT_GUESTS # tp 已从 host frame 恢复 = hartid
    slli    t1, tp, 3
    add     t0, t0, t1
    ld      t0, 0(t0)
    li      t1, 0x180           # hstatus.SPV(bit7) | hstatus.SPVP(bit8)
    csrw    hstatus, t1
    li      t1, 0x20            # sstatus：SPIE(bit5)=1（SIE 保持 0——C2 修复；
    csrs    sstatus, t1         # sret 后 HS SIE←SPIE=1；SPP 按 trap_priv 恢复）
    li      t1, 0x100           # SPP(bit8)
    csrc    sstatus, t1         # 先清 SPP
    # 先用 t1 恢复控制寄存器（t1 = guest x6 尚未加载）
    ld      t1, 0x100(t0)
    csrw    sepc, t1
    # FIX-HS：vsepc ← ctx->vsepc（guest 陷阱时的活动 sepc 原值）。sret 的
    # swap（V=0→V=1）把 env->vsepc 装回活动 sepc——guest 眼中的 sepc 必须
    # 是它自己陷阱时留下的值（QEMU swap 的 sepc/vsepc 成对 round-trip），
    # 不得用陷阱 PC（ctx->sepc）同步——反例与机制见文件头根因注释。
    ld      t1, 0x138(t0)
    csrw    vsepc, t1
    ld      t1, 0x108(t0)
    csrw    vsstatus, t1
    # FIX-HS：SPP ← ctx->trap_priv（陷阱来源特权；见文件头根因注释）
    ld      t2, 0x130(t0)
    slli    t2, t2, 8           # → bit8
    csrs    sstatus, t2         # VU 陷阱 → SPP 保持 0 → sret 回 VU；VS → SPP=1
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
    # 保存 HS 运行环境（HOST_FRAMES[tp]，此时 tp = hartid）
    la      t1, HOST_FRAMES
    slli    t2, tp, 8
    add     t1, t1, t2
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

    # ctx->host_hart = tp（陷阱入口用；tp 此时仍是 hartid）
    sd      tp, 0x140(a0)

    # CURRENT_GUESTS[tp] = ctx
    la      t1, CURRENT_GUESTS
    slli    t2, tp, 3
    add     t1, t1, t2
    sd      a0, 0(t1)

    # 恢复 guest 上下文（t0 = ctx 基址）
    mv      t0, a0
    li      t1, 0x180           # hstatus.SPV | hstatus.SPVP
    csrw    hstatus, t1
    li      t1, 0x20            # sstatus：SPIE=1（SIE 保持 0：sret 前屏蔽中断
    csrs    sstatus, t1         # 窗口，见 resume_guest 根因注释）
    li      t1, 0x100           # SPP(bit8)
    csrc    sstatus, t1         # 先清 SPP（VU 陷阱的缺省）
    ld      t1, 0x100(t0)
    csrw    sepc, t1
    # FIX-HS：vsepc ← ctx->vsepc（按 guest 恢复 sepc-at-trap 原值；轮转再入
    # 与 resume 同机制，见 resume_guest 同名注释与文件头根因注释）。
    ld      t1, 0x138(t0)
    csrw    vsepc, t1
    ld      t1, 0x108(t0)
    csrw    vsstatus, t1
    # FIX-HS：SPP ← ctx->trap_priv（陷阱来源特权；轮转再入 = 恢复该 guest
    # 最后一次陷阱时的特权——同一机制，见 resume_guest 根因注释）。
    ld      t2, 0x130(t0)
    slli    t2, t2, 8           # → bit8
    csrs    sstatus, t2         # VU 陷阱 → SPP 保持 0 → sret 回 VU；VS → SPP=1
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
