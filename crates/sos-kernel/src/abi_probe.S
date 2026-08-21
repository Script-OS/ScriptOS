# ScriptOS S1 new-ABI 自测锚点程序（docs/roadmap/milestones/closed-world-cutover.md §15.1 S1 / D112 双 dispatcher 窗口）。
#
# 装载：旧路径哑载体（内核镜像内嵌 .text.abi_probe -> copy_image 到
# ABI_PROBE_HPA -> 旧 create_process 原语经 create_process_native 创建）；
# 'A' 模式（模式字节 0x89000020 = 'A'）由 main.rs boot 装载，不启动任何
# 旧世界服务/演示进程。flat binary、PIC（la = pc-relative）、无栈、
# 只做 raw ecall：a7=0 cap_invoke / 1 wait_control / 2 current_execution
#（编译期无旧 syscall 面--不引用 a7=1..12 任何编号）。
#
# 断言纪律：每步校验 a0（KernelStatus）与 a1..a3 清零；失败 = 死循环
# （后续内核锚点行不再出现，harness 外部 timeout -> 判定失败可见）。
# KernelStatus 数值（shared::kernel_abi / docs/interfaces/kernel-abi/native-abi-v1.md §7，互指不复制
# 语义）：Success=0、UnknownKernelCall=1、InvalidHandle=2、
# UnsupportedOperation=5、DeadlineExceeded=8、ClockEpochMismatch=19。
#
# 时间来源：new-ABI 进程无 time 视图 handle（空 handle table），内核在
# 本镜像固定 slot（abi_probe_time）写入 boot 时刻 mtime 快照（main.rs）；
# 绝对 deadline = snapshot + delta（10MHz CLINT：1_000_000 ticks = 100ms）。
# ClockEpoch 从 main.rs global_asm 注入（sos_probe_clock_epoch = const
# proc::PRODUCTION_CLOCK_EPOCH 的单一来源），不在汇编里手抄第二份。

    .equ SOS_PROBE_CLOCK_EPOCH, {sos_probe_clock_epoch}

    .section .text.abi_probe, "ax"
    .globl abi_probe_start
    .globl abi_probe_end
    .globl abi_probe_time
    .option norvc            # 保证 4 字节指令、sepc+4 语义正确
abi_probe_start:
    # ---- 1) cap_invoke raw 0 -> InvalidHandle（无副作用结构化失败）----
    li      a0, 0                 # target = raw 0（永不合法）
    li      a1, 1                 # CapInvokeControl: operation=1, Blocking, counts=0
    li      a2, 0
    li      a3, 0
    li      a4, 0
    li      a5, 0
    li      a6, 0                 # 无 descriptor
    li      a7, 0                 # cap_invoke
    ecall
    li      t0, 2                 # InvalidHandle
    bne     a0, t0, fail
    or      t1, a1, a2
    or      t1, t1, a3
    bnez    t1, fail              # 失败时 a1..a3 必须清零

    # ---- 2) cap_invoke well-formed raw（Buffer tag/slot0/gen1）空表 ->
    #         InvalidHandle（知道数值不构成引用）----
    li      t0, 6                 # HandleType::Buffer = 6（type tag @ bits 48..）
    slli    t0, t0, 48
    li      t1, 1                 # generation = 1 @ bits 24..
    slli    t1, t1, 24
    or      a0, t1, t0            # 0x0006_0000_0000_0001
    li      a7, 0
    ecall
    li      t0, 2
    bne     a0, t0, fail
    or      t1, a1, a2
    or      t1, t1, a3
    bnez    t1, fail

    # ---- 3) 未知 a7=99 -> UnknownKernelCall（无副作用，不杀进程）----
    li      a0, 0
    li      a1, 0
    li      a2, 0
    li      a3, 0
    li      a4, 0
    li      a5, 0
    li      a6, 0
    li      a7, 99
    ecall
    li      t0, 1                 # UnknownKernelCall
    bne     a0, t0, fail
    or      t1, a1, a2
    or      t1, t1, a3
    bnez    t1, fail

    # ---- 4) current_execution(ThreadExit) -> UnsupportedOperation
    #         （S1b 未接线：结构化失败，不杀进程；能继续执行即证明）----
    li      a0, 1                 # ThreadExit
    li      a1, 0
    li      a2, 0
    li      a3, 0
    li      a4, 0
    li      a5, 0
    li      a6, 0
    li      a7, 2                 # current_execution
    ecall
    li      t0, 5                 # UnsupportedOperation
    bne     a0, t0, fail
    or      t1, a1, a2
    or      t1, t1, a3
    bnez    t1, fail

    # ---- 5) current_execution(Yield) -> Success（真实调度往返）----
    li      a0, 0                 # Yield
    li      a1, 0
    li      a2, 0
    li      a3, 0
    li      a4, 0
    li      a5, 0
    li      a6, 0
    li      a7, 2
    ecall
    bnez    a0, fail
    or      t1, a1, a2
    or      t1, t1, a3
    bnez    t1, fail

    # ---- 6) wait_control 负向：ClockEpoch 不匹配 -> 结构化拒绝 ----
    la      t0, abi_probe_time
    ld      t1, 0(t0)             # boot 时刻 mtime 快照
    addi    t2, t1, 0x186A0       # +100_000 ticks（远未到期，保证失败因 epoch）
    mv      a1, t2                # deadline ticks
    li      a0, 0                 # WaitControlWord: WaitMany, spec_count=0
    li      a2, 0                 # ClockEpoch = 0（!= 生产 epoch）
    li      a3, 0
    li      a4, 0
    li      a5, 0
    li      a6, 0                 # 无 spec buffer
    li      a7, 1                 # wait_control
    ecall
    li      t0, 19                # ClockEpochMismatch
    bne     a0, t0, fail
    or      t1, a1, a2
    or      t1, t1, a3
    bnez    t1, fail

    # ---- 7) wait_control 空 specs + 绝对 deadline：睡眠-唤醒往返 ----
    # sleep-until 到期唤醒的终态 = DeadlineExceeded（空 specs 无 readiness
    # 来源；deadline 终态即正常睡醒结果）。
    la      t0, abi_probe_time
    ld      t1, 0(t0)
    li      t2, 1000000           # +100ms @ 10MHz（SLEEP_DELTA）
    add     a1, t1, t2            # 绝对 deadline ticks
    li      a0, 0                 # WaitControlWord: WaitMany, spec_count=0
    li      a2, SOS_PROBE_CLOCK_EPOCH
    li      a3, 0
    li      a4, 0
    li      a5, 0
    li      a6, 0
    li      a7, 1
    ecall
    li      t0, 8                 # DeadlineExceeded（到期唤醒）
    bne     a0, t0, fail
    or      t1, a1, a2
    or      t1, t1, a3
    bnez    t1, fail

    # ---- 8) 终态：远期 deadline 无限睡眠（ready-empty idle WFI 常驻；
    #         无日志洪水；harness 外部 timeout + pkill 退出）----
    la      t0, abi_probe_time
    ld      t1, 0(t0)
    li      t2, 0x100000000       # 远期 delta（约 1.1 年 @ 10MHz）
    add     a1, t1, t2
    li      a0, 0
    li      a2, SOS_PROBE_CLOCK_EPOCH
    li      a3, 0
    li      a4, 0
    li      a5, 0
    li      a6, 0
    li      a7, 1
    ecall
    # 到达这里 = 远期睡眠被立即唤醒（异常）；死循环可见失败
fail:
    j       fail

    .balign 8
abi_probe_time:
    .space  8                     # 内核写 boot mtime 快照（main.rs）
abi_probe_end:
