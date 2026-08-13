# ScriptOS hivebase guest B（Task B1）：打印 6 字符 → yield-done。
#
# 约束与 guest_a.S 相同：全 pc-relative、不用栈、HS memcpy 到 guest B 区域
# （0x83000000）后在 VS 模式经 G 阶段执行。
#
# ecall 约定（B1）：
#   a7 = 1      → SBI legacy console_putchar(a0)（VS ecall → HS → M 转发）
#   a7 = 0x5941 → yield-done：B1 私有约定（HS 标记 Done）；
#                 Task C 定义正式 syscall ABI 前保持局部。

    .section .text.guest_b, "ax"
    .globl guest_b_start
    .globl guest_b_end
guest_b_start:
    li      a7, 1
    li      a0, 'B'
    ecall
    li      a0, '1'
    ecall
    li      a0, '2'
    ecall
    li      a0, '3'
    ecall
    li      a0, '4'
    ecall
    li      a0, '5'
    ecall
    li      a7, 0x5941          # B1 私有约定：yield-done（HS 标记 Done）
    li      a0, 0
    ecall
guest_b_end:
    j       .                   # 不应到达（HS 标记 Done 后不再恢复）；防御性停机
