# ScriptOS service-shell 进程进入点（Task J，D49）。
#
# 运行形态：VU 进程，映像（.text/.rodata）位于共享包 cache 区（G 阶段 R|X
# 只读、VS 段 R|X——进程对映像区**零写入**；本进程零可变 static，.bss/.data
# 为空）。可写状态（栈 + 读行缓冲 + IPC 消息缓冲）位于独立 MM 区块
# （VA 0x40400000..0x40600000，pm 经 map_block 在本进程创建后立即映射；
# 时序纪律见 service_pm j_scenario）。
#
# **FS-1（D51）栈搬迁（架构裁决 2026-08-16）**：栈顶从 0x40404000 迁至
# 0x4040C000（块内 offset 0xC000，向下生长 16KiB 至 0x40408000）。原因：
# 旧栈区 [0x40400000, 0x40404000) 与 vfs 协议的 store-IO 独占区（客户端
# 区块 [0, 0x4000)）重叠——vfs 处理 lorefs 操作会破坏 shell 栈。新栈区与
# 行缓冲/消息缓冲 [0x40404000, 0x40404200)（块内 offset 0x4000..0x4200）、
# vfs 协议 PATH_OFF（0x14000）/DATA_OFF（0x18000）、blk 缓冲（0x10000）
# 均不冲突。
#
# 进入时：satp 已指向本进程独立根、SPP=0（VU）。本侧不装 stvec（同 entry.S）。
#
# 职责：gp 初始化、sp → 可写区块、**yield 首片（竞态防护）**、call rust_main。
# - gp 指向映像内 0x40000800（.rodata 只读——gp 仅作符号基址，无写）。
# - 首片 yield：process_create 与 pm 的 map_block 之间存在 ~200ns 真实时间
#   窗口（CLINT 定时器中断可在两 syscall 之间交付）；若本进程恰在该窗口被
#   调度，0x40400000 尚未映射，任何栈写都会 store page fault 死亡。yield
#   为纯寄存器 syscall（无内存访问），未映射也安全；yield 后本进程被切换
#   走，下次被调度时映射必已就位（单 hart 顺序执行 + pm 的创建/映射为连续
#   syscall 序列）。（与 exec_entry.S 同款纪律，D46。）
    .section .text.entry
    .globl _start
_start:
    .option push
    .option norelax
    la      gp, __global_pointer$
    .option pop
    li      sp, 0x4040c000        # 可写区块内栈顶（16KiB，向下生长；FS-1 搬迁见头注释）
    li      a7, 2                 # SYSCALL_YIELD（纯寄存器，无内存访问）
    ecall
    call    rust_main
    j       .
