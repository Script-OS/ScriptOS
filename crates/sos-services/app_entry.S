# ScriptOS net-test app 进程进入点（Task H，D16/R7）。
#
# 运行形态：VU 进程，映像（.text/.rodata）位于共享包 cache 区
# （HPA 0x89E00000，G 阶段 R|X 只读、VS 段 R|X——进程对映像区**零写入**；
# 本进程零可变 static，.bss/.data 为空）。可写状态位于独立 MM 区块
# （VA 0x40400000..0x40600000，栈 + 消息缓冲 + 帧发送/接收区）。
# pm 在 GO 前经 map_block 映射（R7；同一 app 块两轮复用——app1 退出后
# pm 保留块，app2 创建后重新 map_block 进 app2 根）。
#
# 进入时：satp 已指向本进程独立根、SPP=0（VU）。本侧不装 stvec（同 entry.S）。
#
# 职责：gp 初始化、sp → 可写区块、**yield 首片（竞态防护）**、call rust_main。
# - gp 指向映像内 0x40000800（.rodata 只读——gp 仅作符号基址，无写）。
# - 首片 yield：process_create 与 pm 的 map_block 之间的真实时间窗口防护
#   （与 exec/shell/blk/net entry 同款纪律，D46/D49/D50/D16）。
    .section .text.entry
    .globl _start
_start:
    .option push
    .option norelax
    la      gp, __global_pointer$
    .option pop
    li      sp, 0x40404000        # 可写区块内栈顶（16KiB，向下生长）
    li      a7, 2                 # SYSCALL_YIELD（纯寄存器，无内存访问）
    ecall
    call    rust_main
    j       .
