# ScriptOS sos-kernel 进程 P2（Task C2）：recv 校验 + 回发唤醒 + C1 交替打印。
#
# 约束与 p1.S 相同（PIC、无栈、ecall；VA 0x40200000 → HPA 0x86A00000）。
# syscall 编号与 Message 布局按 shared/ 契约硬编码（与 p1.S 注释互指）。
#
# P2 前导：recv（得 P1 发来的消息）→ 校验 0xC0DEC0DE → 'K'/'X' → 回发
# （载荷魔数 0xC1C1C1C1，投递时唤醒 Blocked 的 P1）→ recv×3 清空队列
# → C1 交替打印循环。

    .section .text.p2, "ax"
    .globl p2_start
    .globl p2_end
    .option norvc            # 同 p1.S：保证 4 字节指令、sepc+4 语义正确
p2_start:
    # ---- Task K（2026-08-15）+ 三模式 debug 分级（2026-08-17）：
    # 启动模式字节检查（与 p1.S 同款）----
    # 'N'/'D' 下跳过 C2 前导（P1 不发消息，recv 会永久 Blocked）与 '2222'
    # 交替打印，静默 yield 循环——演示进程输出不影响系统正常运行。
    # 'V' 及其它任何值 → VERIFY 流程（防御性默认，与 p1.S/mmu.rs 同纪律）。
    lui     t0, 0x89000
    slli    t0, t0, 32
    srli    t0, t0, 32          # 规范地址 0x89000000
    lbu     t1, 0x20(t0)
    li      t2, 'N'
    beq     t1, t2, p2_normal_silent
    li      t2, 'D'
    beq     t1, t2, p2_normal_silent
    j       p2_verify_start
p2_normal_silent:
    li      a7, 2               # SYSCALL_YIELD
    ecall
    j       p2_normal_silent
p2_verify_start:
    # ---- recv 第一条（P1 发来的消息）----
    la      s1, p2_msg2            # 保存缓冲指针
    mv      a0, s1
    li      a7, 4               # SYSCALL_IPC_RECV
    ecall
    # ---- 校验魔数 0xC0DEC0DE（payload @ offset 8）----
    # lwu（零扩展）与 li 0xC0DEC0DE 的零扩展 64 位常量对齐；lw 符号扩展
    # 会恒不相等（C2 review 实测往返校验恒 FAIL → 'X'，与 p1.S 互指）。
    lwu     t0, 8(s1)
    li      t1, 0xC0DEC0DE
    bne     t0, t1, 2f
    li      a0, 'K'             # IPC roundtrip OK（P2 侧）
    li      a7, 1
    ecall
    j       3f
2:
    # 区分失败类型：读到 0（回填未生效）→ 'Z'；读到其他值 → 'X'
    beqz    t0, 21f
    li      a0, 'X'             # 魔数不匹配（失败可见）
    li      a7, 1
    ecall
    j       3f
21:
    li      a0, 'Z'             # 读到 0（诊断）
    li      a7, 1
    ecall
3:
    # ---- 回发（载荷魔数 0xC1C1C1C1；唤醒 Blocked 的 P1）----
    li      a0, 0               # recver pid = P1
    la      a1, p2_msg1
    li      a7, 3               # SYSCALL_IPC_SEND
    ecall
    # ---- recv ×3 清空剩余队列 ----
    la      s1, p2_msg3
    li      s2, 3
4:
    mv      a0, s1
    li      a7, 4
    ecall
    addi    s2, s2, -1
    bnez    s2, 4b
    # ---- C1 交替打印循环（不回归）----
5:
    li      a7, 1
    li      a0, '2'
    ecall
    li      a0, '2'
    ecall
    li      a0, '2'
    ecall
    li      a0, '2'
    ecall
    li      t0, 5000000         # 长 spin：跨时间片的空转段
6:
    addi    t0, t0, -1
    bnez    t0, 6b
    j       5b

p2_msg1:
    .space  8                   # sender/recver（内核填写；Message 布局 offset 0/4）
    .word   0xC1C1C1C1          # payload[0..4]（offset 8；P1 校验的回发魔数）
    .space  28                  # payload[4..32]
p2_msg2:
    .space  40                  # recv 缓冲（第一条）
p2_msg3:
    .space  40                  # recv 缓冲（清队 ×3 复用）
p2_end:
