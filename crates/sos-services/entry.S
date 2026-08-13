# ScriptOS sos-services 进程进入点（Task D1，service-pm 与 client-test 共用）。
#
# 运行形态（D33）：VU 模式进程，每进程独立 Sv39 根（内核区 U=0 共享、
# 用户区 U=1 独立），统一链接 VA 0x40000000；镜像由 QEMU -device loader
# 装配期装入固定 HPA，内核经 process_create 映射 VA → HPA。
#
# 本侧不装 stvec：VU trap 一律落入 sos-kernel（hivebase hedeleg bit8 =
# ecall-from-U → VS 内核分发；页错误 bit12/13/15 → 内核诊断停机）。
# 进入时：satp 已指向本进程独立根（内核 resume_proc 恢复）、SIE=1
# （sret 由 SPIE 恢复）、SPP=0（VU）。
#
# 职责：gp/sp 初始化、清 bss、call rust_main（服务逻辑入口，不返回）。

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
