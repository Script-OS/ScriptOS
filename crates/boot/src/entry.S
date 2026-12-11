# ScriptOS boot 进入点（Task A）。
#
# rustsbi-qemu 固件（M 态）mret 到 0x80200000（SUPERVISOR_ENTRY）后执行 _start，
# 调用约定：a0 = hartid，a1 = opaque（本 crate 不使用，原样传给 rust_main）。
#
# S0/S2-1 boot 契约（R6）：.bss 清零只由固件 boot hart 走 `_start`。
# 副 hart 经 SBI HSM `hart_start` 落到 `_start_secondary`——不二次清 .bss
# （K210「停靠 = .bss 屏障」）。栈 = `_stack_top + (hartid+1)*64KiB`。
# S2-2：`tp = hartid`（host 侧恒持；进 guest 前写入 HOST_FRAMES，陷阱恢复）。

    .section .text.entry
    .globl _start
    .type _start, @function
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
    mv      tp, a0              # S2-2：host tp = hartid
    call    rust_main
    j       .

    .size _start, . - _start

# S2-1：副 hart HSM 入口。a0=hartid、a1=opaque。satp=0、SIE=0（SBI HSM）。
# 不碰 .bss。sp 落在 hart 0 已清零的副栈区（每 hart 64 KiB，支持全核对称执行交互工作区）。
    .globl _start_secondary
_start_secondary:
    .option push
    .option norelax
    la      gp, __global_pointer$
    la      t0, _stack_top
    addi    t1, a0, 1           # hart id → 槽 1..4（槽 0 不用，避开 128KiB 主栈）
    slli    t1, t1, 16          # * 64 KiB
    add     sp, t0, t1
    .option pop
    mv      tp, a0              # S2-2：host tp = hartid
    call    rust_main
    j       .

# 最小 HS trap 诊断入口：仅用于验证阶段（例如 hgatp 读取若发生 trap 时给出
# 可诊断输出），不做任何 trap 委派（委派是 Task B 的范围）。
# 注意：在 VS/M 模式下读取 hgatp 会触发 illegal instruction trap，
# 本入口打印 cause/epc 后停机，使「未进入 HS」可被确定性地观察到。
    .section .text.trap
    .globl _trap_handler
_trap_handler:
    csrr    a0, scause
    csrr    a1, sepc
    call    trap_report
    j       .
