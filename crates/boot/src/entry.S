# ScriptOS boot 进入点（Task A）。
#
# rustsbi-qemu 固件（M 态）mret 到 0x80200000（SUPERVISOR_ENTRY）后执行 _start，
# 调用约定：a0 = hartid，a1 = opaque（本 crate 不使用，原样传给 rust_main）。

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
