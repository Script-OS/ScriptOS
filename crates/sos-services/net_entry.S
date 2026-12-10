# ScriptOS service-net 进程进入点（Task H，D16/R7）。
#
# 运行形态：VU 进程，映像（.text/.rodata）位于共享包 cache 区
# （HPA 0x89C00000，G 阶段 R|X 只读、VS 段 R|X——进程对映像区**零写入**；
# 本进程零可变 static，.bss/.data 为空）。可写状态位于独立 MM 区块
# （VA 0x40400000..0x40600000，栈 + 消息缓冲 + 驱动状态区）；DMA 块
# （VA 0x40A00000..0x40C00000，virtio 环/缓冲 + simulated 回环缓冲）。
# pm 在 GO 前经 map_block 三块映射（R7 阶段 1 分配 + 创建后映射；时序
# 纪律见 service_pm h_scenario）。
#
# 进入时：satp 已指向本进程独立根、SPP=0（VU）。本侧不装 stvec（同 entry.S）。
#
# 职责：gp 初始化、sp → 可写区块、**yield 首片（竞态防护）**、call rust_main。
# - gp 指向映像内 0x40000800（.rodata 只读——gp 仅作符号基址，无写）。
# - 首片 yield：process_create 与 pm 的 map_block 之间存在 ~200ns 真实时间
#   窗口；yield 为纯寄存器 syscall（无内存访问），未映射也安全；下次被
#   调度时映射必已就位（与 exec/shell/blk entry 同款纪律，D46/D49/D50）。
    .section .text.entry
    .globl _start
_start:
    .option push
    .option norelax
    la      gp, __global_pointer$
    .option pop
    li      sp, 0x40404000        # 可写区块内栈顶（16KiB，向下生长）
    li      a0, 0                 # 立即轮转，不休眠
    li      a7, 2                 # SYSCALL_YIELD（纯寄存器，无内存访问）
    ecall
    call    rust_main
    j       .
