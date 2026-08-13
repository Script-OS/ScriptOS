# ScriptOS hivebase guest A（Task B1）：打印 4 字符 → 非法指令（崩溃隔离被隔离方）。
#
# 约束（Required Invariants 5）：
# - 代码与数据全部 pc-relative，无绝对重定位；
# - 不用栈（纯寄存器 + ecall）；
# - HS 启动时把本节内容 memcpy 到 guest A 区域（0x82000000），
#   在 VS 模式经 G 阶段（hgatp 恒等映射）执行，不用 QEMU loader 装载。
#
# ecall 约定（B1）：
#   a7 = 1      → SBI legacy console_putchar(a0)：VS ecall → HS trap → HS 转发 M 态
#   a7 = 0x5941 → yield-done（本 guest 不使用；B1 私有约定，Task C 正式 ABI 取代）

    .section .text.guest_a, "ax"
    .globl guest_a_start
    .globl guest_a_end
guest_a_start:
    li      a7, 1
    li      a0, 'A'
    ecall
    li      a0, '1'
    ecall
    li      a0, '2'
    ecall
    li      a0, '3'
    ecall
    .word   0                   # 非法指令（opcode=0）：期望 VS→HS trap，scause=2
guest_a_end:
    j       .                   # 不应到达（HS 标记 Dead 后不再恢复）；防御性停机
