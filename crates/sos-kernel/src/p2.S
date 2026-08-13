# ScriptOS sos-kernel 进程 P2（Task C1）：打印 '2' 后长 spin，循环。
# 约束与 p1.S 相同；VA 0x40200000 → HPA 0x86A00000。

    .section .text.p2, "ax"
    .globl p2_start
    .globl p2_end
    .option norvc            # 同 p1.S：保证 4 字节指令、sepc+4 语义正确
p2_start:
    li      a7, 1
    li      a0, '2'
    ecall
    li      a0, '2'
    ecall
    li      a0, '2'
    ecall
    li      a0, '2'
    ecall
    li      t0, 5000000       # 长 spin：跨时间片的空转段
1:
    addi    t0, t0, -1
    bnez    t0, 1b
    j       p2_start
p2_end:
