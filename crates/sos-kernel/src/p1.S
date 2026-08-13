# ScriptOS sos-kernel 进程 P1（Task C2）：IPC 前导 + C1 交替打印保留。
#
# 约束：PIC（无绝对重定位）、不用栈、纯寄存器 + ecall；内核复制到用户 HPA
# （0x86800000），在 VU 模式经 VS 级页表（VA 0x40000000，U=1）执行。
#
# syscall 编号与 Message 布局按 shared/ 契约硬编码（D31，编号固化不可变）：
#   a7=1 print（a0=字符）
#   a7=3 ipc_send（a0=recver pid、a1=消息指针；a0 返回 Error）
#   a7=4 ipc_recv（a0=消息指针；空队列 → Blocked，唤醒后 a0=Success 且
#       缓冲区已回填）
#   Message：sender@0、recver@4、payload@8（共 40 字节；见 shared::Message）
#
# P1 前导：send×4（载荷魔数 0xC0DEC0DE）→ 第 5 条 QueueFull → send 到
# pid 999 InvalidPid → recv（空 → Blocked）→ 被 P2 回发唤醒 → 校验
# 0xC1C1C1C1 → 'K'（OK）/'X'（FAIL）→ C1 交替打印循环。

    .section .text.p1, "ax"
    .globl p1_start
    .globl p1_end
    .option norvc            # 保证 4 字节指令、sepc+4 语义正确
p1_start:
    # ---- send ×4 到 P2（pid 1）----
    li      s0, 0
1:
    li      a0, 1               # recver pid = P2
    la      a1, p1_msg1         # 消息指针（pc-relative）
    li      a7, 3               # SYSCALL_IPC_SEND
    ecall
    addi    s0, s0, 1
    li      t0, 4
    blt     s0, t0, 1b
    # ---- 第 5 条 send → QueueFull（内核证据行）----
    li      a0, 1
    la      a1, p1_msg1
    li      a7, 3
    ecall
    # ---- send 到不存在 pid → InvalidPid（内核证据行）----
    li      a0, 999
    la      a1, p1_msg1
    li      a7, 3
    ecall
    # ---- recv（队列空 → Blocked；P2 回发投递时唤醒并回填 p1_msg2）----
    la      s1, p1_msg2            # 保存缓冲指针（a0 将被内核写为返回值）
    mv      a0, s1
    li      a7, 4               # SYSCALL_IPC_RECV
    ecall
    # ---- 校验回发魔数（payload @ offset 8）----
    # 注意 lwu（零扩展）：li 0xC1C1C1C1 汇编为零扩展 64 位常量，lw 符号
    # 扩展会导致高位全 1 恒不相等（C2 review 实测往返校验恒 FAIL → 'X'）。
    lwu     t0, 8(s1)
    li      t1, 0xC1C1C1C1
    bne     t0, t1, 2f
    li      a0, 'K'             # IPC roundtrip OK（P1 侧）
    li      a7, 1
    ecall
    j       3f
2:
    li      a0, 'X'             # 魔数不匹配（失败可见）
    li      a7, 1
    ecall
3:
    # ---- C1 交替打印循环（不回归）----
    li      a7, 1
    li      a0, '1'
    ecall
    li      a0, '1'
    ecall
    li      a0, '1'
    ecall
    li      a0, '1'
    ecall
    li      t0, 5000000         # 长 spin：跨时间片的空转段
4:
    addi    t0, t0, -1
    bnez    t0, 4b
    j       3b

p1_msg1:
    .space  8                   # sender/recver（内核填写；Message 布局 offset 0/4）
    .word   0xC0DEC0DE          # payload[0..4]（offset 8；P2 校验魔数）
    .space  28                  # payload[4..32]
p1_msg2:
    .space  40                  # recv 回填缓冲
p1_end:
