# ScriptOS apps 命令应用进入点（Task M1，D52；sos-services/entry.S 同构）。
#
# 运行形态（D52 第三层 ABI 的进程启动契约）：VU 模式进程，独立 Sv39 根
# （内核区 U=0 共享、用户区 U=1 独立），统一链接 VA 0x40000000；平铺镜像
# 由 run.sh 装入 RAM disk 0x8A400000，assembler j_prep 提交 store，launch
# 时 checkout 物化到 MM 区块（RWX）→ process_create(VA 0x40000000)。
#
# 本侧不装 stvec：VU trap 一律落入 sos-kernel（hedeleg bit8 = ecall-from-U
# → VS 内核分发；页错误 → 内核诊断/F1b 死亡转换）。
# 进入时：satp 已指向本进程独立根、SPP=0（VU）。
#
# 职责：gp/sp 初始化、清 bss（含栈——栈在 .bss 段内，linker.ld）、
# call rust_main（命令逻辑入口，不返回）。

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
