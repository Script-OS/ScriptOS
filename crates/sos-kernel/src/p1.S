# ScriptOS sos-kernel 进程 P1（Task C1）：打印 '1' 后长 spin，循环。
#
# 约束：PIC（无绝对重定位）、不用栈、纯寄存器 + ecall；内核复制到用户 HPA
# （0x86800000），在 VU 模式经 VS 级页表（VA 0x40000000，U=1）执行。
#
# syscall（内核↔进程私有约定，C2 迁入 shared/）：a7=1 print(a0)。
# 进程不含 yield：轮转由真实 VS 定时器中断驱动（D30），spin 段保证打印
# 与打印之间有时间间隔，使 P1/P2 输出交替可观察。

    .section .text.p1, "ax"
    .globl p1_start
    .globl p1_end
    .option norvc            # 禁用压缩指令：内核 trap 分发按 sepc+4 推进，
                             # 压缩指令（c.li 等）会让 ecall 落在非 4 对齐地址
p1_start:
    li      a7, 1
    li      a0, '1'
    ecall
    li      a0, '1'
    ecall
    li      a0, '1'
    ecall
    li      a0, '1'
    ecall
    li      t0, 5000000       # 长 spin：跨时间片的空转段
1:
    addi    t0, t0, -1
    bnez    t0, 1b
    j       p1_start
p1_end:
